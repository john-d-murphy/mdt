mod app;
mod file_ops;
mod file_tree;
mod images;
mod input;
#[cfg(test)]
mod integration_tests;
mod lock;
mod markdown;
mod palette;
mod svg;
#[cfg(test)]
mod test_util;
mod ui;
mod watcher;

use std::io::{self, IsTerminal, Read as _};
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

use clap::Parser;
use crossterm::event::{self, DisableMouseCapture, EnableMouseCapture, Event, KeyEventKind};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use notify::RecursiveMode;
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;

use app::{App, SessionMode};
use images::ImageState;
use lock::DirLock;
use ratatui_image::picker::Picker;

const EVENT_POLL_MS: u64 = 50;

#[derive(Parser)]
#[command(name = "mdt", about = "Terminal Markdown Viewer")]
struct Cli {
    /// Directory or file to open (defaults to current directory)
    #[arg(default_value = ".")]
    path: PathBuf,

    /// Maximum file size in bytes (default: 5000000 = 5MB)
    #[arg(long, default_value_t = App::DEFAULT_MAX_FILE_SIZE)]
    max_file_size: u64,

    /// Maximum render width in columns (default: no limit, wrap to terminal width)
    #[arg(long, env = "MDT_MAX_WIDTH", value_parser = clap::value_parser!(u16).range(1..))]
    max_width: Option<u16>,

    /// Don't draw images; `![alt](src)` shows as text (also `MDT_NO_IMAGES=1`)
    #[arg(long, env = "MDT_NO_IMAGES")]
    no_images: bool,

    /// Centre the text in the pane, where --max-width leaves room (also `MDT_CENTER=1`)
    #[arg(long, env = "MDT_CENTER")]
    center: bool,

    /// Shell command a right-click makes a note with; it is given MDT_NOTE_COMMENT,
    /// MDT_NOTE_SELECTION, MDT_NOTE_REF, MDT_NOTE_FILE and MDT_NOTE_LINE in its environment
    /// (also `MDT_NOTE_COMMAND`)
    #[arg(long, env = "MDT_NOTE_COMMAND")]
    note_command: Option<String>,
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let path = cli.path;

    // Detect piped stdin: either stdin is not a terminal, or the user passed "-".
    let is_stdin = !io::stdin().is_terminal() || path.as_os_str() == "-";

    // Read stdin eagerly before any terminal setup (must happen while stdin is still a pipe).
    let stdin_content = if is_stdin {
        let mut buf = String::new();
        io::stdin().read_to_string(&mut buf)?;
        if buf.len() as u64 > cli.max_file_size {
            let mb = cli.max_file_size / 1_000_000;
            anyhow::bail!("stdin too large (>{mb}MB)");
        }
        Some(buf)
    } else {
        None
    };
    // The markdown has been read; give the terminal back fd 0 so the queries that follow
    // (image protocol, font size) hear their replies and key events keep flowing.
    #[cfg(unix)]
    if is_stdin {
        reattach_stdin_to_tty();
    }

    // Pre-warm syntax highlighting on a background thread: loads the SyntaxSet,
    // ScopeMatchers, and pre-compiles regex patterns for common languages so the
    // first file open doesn't stall the UI.
    let syntax_warmup = std::thread::spawn(crate::markdown::syntax::prewarm_syntaxes);

    // Detect terminal background color for solid fill (prevents transparency).
    // Must be called before enable_raw_mode() since the crate manages its own raw mode.
    // Skip when stdin is piped — terminal_colorsaurus sends/reads escape sequences
    // that conflict with piped stdin.
    let bg_color = if is_stdin {
        ratatui::style::Color::Reset
    } else {
        use terminal_colorsaurus::{background_color, QueryOptions};
        let mut opts = QueryOptions::default();
        opts.timeout = Duration::from_millis(150);
        match background_color(opts) {
            Ok(bg) => {
                ratatui::style::Color::Rgb((bg.r >> 8) as u8, (bg.g >> 8) as u8, (bg.b >> 8) as u8)
            }
            Err(_) => ratatui::style::Color::Reset,
        }
    };

    // Branch: stdin mode vs file mode.
    let (mut app, fs_rx, watcher_handle) = if let Some(content) = stdin_content {
        let mut app = App::from_stdin(content, bg_color);
        app.max_file_size = cli.max_file_size;
        app.max_width = cli.max_width.map(usize::from);
        app.center = cli.center;
        app.note_command.clone_from(&cli.note_command);
        (app, None, None)
    } else {
        let mut app = App::new(&path, bg_color)?;
        app.max_file_size = cli.max_file_size;
        app.max_width = cli.max_width.map(usize::from);
        app.center = cli.center;
        app.note_command.clone_from(&cli.note_command);

        // Directory mode allows one instance per directory; single-file mode takes no lock.
        let recursive_mode = match app.session_mode {
            SessionMode::Directory => {
                app.dir_lock = Some(DirLock::acquire(&app.root_path)?);
                RecursiveMode::Recursive
            }
            SessionMode::SingleFile => RecursiveMode::NonRecursive,
        };

        // Spawn filesystem watcher for auto-reload.
        let (rx, handle) = watcher::spawn_watcher(&app.root_path, recursive_mode)?;

        // Opened after `max_file_size` is set so the limit applies to it.
        app.open_launch_file();
        (app, Some(rx), Some(handle))
    };

    // --- Terminal setup ---
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
    // Ask the terminal what graphics it speaks and how big a cell is. Must come before the
    // first event read, since the reply arrives on stdin.
    app.images = if cli.no_images {
        ImageState::disabled()
    } else {
        ImageState::with_picker(Picker::from_query_stdio().unwrap_or_else(|_| Picker::halfblocks()))
    };
    app.rewrap_views();
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    // Install panic hook to restore terminal on panic (the lock file is removed by `Drop`)
    let original_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic_info| {
        let _ = disable_raw_mode();
        let _ = execute!(
            io::stdout(),
            LeaveAlternateScreen,
            DisableMouseCapture,
            crossterm::cursor::Show
        );
        original_hook(panic_info);
    }));

    // Let syntax pre-warming finish in the background; the OnceLock statics
    // guarantee thread-safe access and the warmup completes well before a user
    // can open a file.  Dropping the handle detaches the thread.
    drop(syntax_warmup);

    // Run event loop; capture result so we always tear down.
    let result = run_loop(&mut terminal, &mut app, fs_rx.as_ref(), watcher_handle.as_ref());

    // Stop the watcher thread (if any).
    if let Some(handle) = watcher_handle {
        handle.shutdown();
    }

    // --- Terminal teardown (always runs) ---
    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen, DisableMouseCapture)?;
    terminal.show_cursor()?;

    result
}

/// Dirty-flag event loop.
fn run_loop(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    app: &mut App,
    fs_rx: Option<&mpsc::Receiver<watcher::FsEvent>>,
    watcher_handle: Option<&watcher::WatcherHandle>,
) -> anyhow::Result<()> {
    let mut needs_redraw = true;
    let mut watch_is_shallow = app.session_mode == SessionMode::SingleFile;

    loop {
        if needs_redraw {
            terminal.draw(|f| ui::draw(f, app))?;
            needs_redraw = false;
        }

        if event::poll(Duration::from_millis(EVENT_POLL_MS))? {
            let event = event::read()?;
            match event {
                Event::Key(key) if key.kind == KeyEventKind::Press => {
                    app.handle_event(key);
                    needs_redraw = true;
                }
                Event::Mouse(mouse) => {
                    app.handle_mouse(mouse);
                    needs_redraw = true;
                }
                Event::Resize(_, _) => {
                    terminal.autoresize()?;
                    needs_redraw = true;
                }
                _ => {}
            }
        }

        // The note box asked for an editor: hand the terminal to the note command, which
        // opens one of its own, then take it back.
        if std::mem::take(&mut app.note_in_editor) {
            release_terminal(terminal)?;
            app.run_note_in_editor();
            reclaim_terminal(terminal)?;
            // The alternate screen is new, so the terminal is holding no pictures now.
            app.images.forget_encodings();
            needs_redraw = true;
        }

        // A picture finished being read in the background — show it.
        if app.images.take_decoded() {
            needs_redraw = true;
        }

        // Widen the watch once a single-file session switches to directory mode.
        if watch_is_shallow && app.session_mode == SessionMode::Directory {
            if let Some(handle) = watcher_handle {
                handle.watch_recursive();
            }
            watch_is_shallow = false;
        }

        // Drain filesystem watcher events.
        if let Some(rx) = fs_rx {
            while let Ok(fs_event) = rx.try_recv() {
                app.handle_fs_event(fs_event);
                needs_redraw = true;
            }
        }

        // Check live preview debounce timer.
        if let Some(debounce_time) = app.live_preview.debounce {
            if debounce_time.elapsed() >= Duration::from_millis(150) {
                app.update_live_preview();
                needs_redraw = true;
            }
        }

        // Force redraw when cursor-bearing overlays are active (for blink animation).
        let had_cursor = app.cursor.visible;
        app.tick_cursor();
        if app.cursor.visible != had_cursor
            && matches!(
                app.overlay,
                crate::app::Overlay::FileOp(_) | crate::app::Overlay::LinkPicker
            )
        {
            needs_redraw = true;
        }

        if app.should_quit {
            break;
        }
    }

    Ok(())
}

/// With the markdown read from a pipe, make fd 0 the terminal again: `ratatui-image` reads
/// the terminal's replies from stdin, and so does crossterm once stdin is a tty.
#[cfg(unix)]
fn reattach_stdin_to_tty() {
    use std::os::fd::AsRawFd;
    if let Ok(tty) = std::fs::File::open("/dev/tty") {
        // SAFETY: both descriptors are open and valid; dup2 replaces fd 0 atomically and
        // `tty` may be dropped afterwards since fd 0 now holds its own reference.
        unsafe {
            libc::dup2(tty.as_raw_fd(), libc::STDIN_FILENO);
        }
    }
}

/// Give the terminal back to whatever is run next: out of the alternate screen, out of raw
/// mode, mouse reporting off. A note command run from here may want to open an editor, and
/// an editor needs the terminal to itself.
fn release_terminal(terminal: &mut Terminal<CrosstermBackend<io::Stdout>>) -> anyhow::Result<()> {
    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen, DisableMouseCapture)?;
    Ok(())
}

/// Take it back and redraw from nothing: the screen that comes back is a new one.
fn reclaim_terminal(terminal: &mut Terminal<CrosstermBackend<io::Stdout>>) -> anyhow::Result<()> {
    enable_raw_mode()?;
    execute!(terminal.backend_mut(), EnterAlternateScreen, EnableMouseCapture)?;
    terminal.clear()?;
    Ok(())
}
