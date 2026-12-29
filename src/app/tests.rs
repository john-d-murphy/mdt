use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::*;
use crate::test_util::TempTestDir;
use ratatui::style::Color;

// ── App::new ─────────────────────────────────────────────────────

#[test]
fn app_new_with_temp_dir() {
    let dir = TempTestDir::new("mdt-test-app-new");
    dir.create_file("test.md", "# Test");

    let app = App::new(dir.path(), Color::Reset).unwrap();
    assert!(!app.tree.tree_items.is_empty());
    assert!(!app.tree.path_map.is_empty());
    assert_eq!(app.mode, AppMode::Normal);
    assert_eq!(app.focus, Focus::FileList);
    assert!(!app.should_quit);
    assert!(matches!(app.overlay, Overlay::None));
}

#[test]
fn app_new_empty_dir() {
    let dir = TempTestDir::new("mdt-test-empty-dir");

    let app = App::new(dir.path(), Color::Reset).unwrap();
    assert!(app.tree.tree_items.is_empty());
    assert!(app.tree.path_map.is_empty());
}

// ── Search state ─────────────────────────────────────────────────

#[test]
fn clear_search_resets_all_fields() {
    let dir = TempTestDir::new("mdt-test-clear-search");

    let mut app = App::new(dir.path(), Color::Reset).unwrap();
    app.search.active = true;
    app.search.query = "test".to_string();
    app.search.matches = vec![1, 5, 10];
    app.search.current = 2;
    app.status_message = "something".to_string();

    app.clear_search();

    assert!(!app.search.active);
    assert!(app.search.query.is_empty());
    assert!(app.search.matches.is_empty());
    assert_eq!(app.search.current, 0);
    assert!(app.tree.filtered_tree_items.is_none());
    assert!(app.tree.filtered_path_map.is_none());
    assert!(app.status_message.is_empty());
}

// ── State machine transitions ──────────────────────────────────

/// Helper: create a key press `KeyEvent` for use with `handle_event`.
fn key_event(code: KeyCode) -> KeyEvent {
    use crossterm::event::{KeyEventKind, KeyEventState, KeyModifiers};
    KeyEvent {
        code,
        modifiers: KeyModifiers::NONE,
        kind: KeyEventKind::Press,
        state: KeyEventState::NONE,
    }
}

/// Helper: create a Ctrl+<char> key press `KeyEvent`.
fn ctrl_event(c: char) -> KeyEvent {
    use crossterm::event::{KeyEventKind, KeyEventState, KeyModifiers};
    KeyEvent {
        code: KeyCode::Char(c),
        modifiers: KeyModifiers::CONTROL,
        kind: KeyEventKind::Press,
        state: KeyEventState::NONE,
    }
}

#[test]
fn transition_normal_to_command_and_back() {
    let dir = TempTestDir::new("mdt-test-cmd-transition");

    let mut app = App::new(dir.path(), Color::Reset).unwrap();
    assert_eq!(app.mode, AppMode::Normal);

    // ':' enters Command mode.
    app.handle_event(key_event(KeyCode::Char(':')));
    assert_eq!(app.mode, AppMode::Command);

    // Esc returns to Normal.
    app.handle_event(key_event(KeyCode::Esc));
    assert_eq!(app.mode, AppMode::Normal);
}

#[test]
fn transition_normal_to_search_and_back() {
    let dir = TempTestDir::new("mdt-test-search-transition");

    let mut app = App::new(dir.path(), Color::Reset).unwrap();
    assert_eq!(app.mode, AppMode::Normal);

    // '/' enters Search mode and activates search.
    app.handle_event(key_event(KeyCode::Char('/')));
    assert_eq!(app.mode, AppMode::Search);
    assert!(app.search.active);

    // Esc returns to Normal and deactivates search.
    app.handle_event(key_event(KeyCode::Esc));
    assert_eq!(app.mode, AppMode::Normal);
    assert!(!app.search.active);
}

#[test]
fn help_toggle_on_and_off() {
    let dir = TempTestDir::new("mdt-test-help-toggle");

    let mut app = App::new(dir.path(), Color::Reset).unwrap();
    assert!(matches!(app.overlay, Overlay::None));

    // '?' toggles help on.
    app.handle_event(key_event(KeyCode::Char('?')));
    assert!(matches!(app.overlay, Overlay::Help));

    // '?' again toggles help off (while help is showing, '?' dismisses it).
    app.handle_event(key_event(KeyCode::Char('?')));
    assert!(matches!(app.overlay, Overlay::None));
}

#[test]
fn focus_toggle_cycles_between_panels() {
    let dir = TempTestDir::new("mdt-test-focus-toggle");

    let mut app = App::new(dir.path(), Color::Reset).unwrap();
    app.show_file_tree = true;
    assert_eq!(app.focus, Focus::FileList);

    // Tab switches to Preview.
    app.handle_event(key_event(KeyCode::Tab));
    assert_eq!(app.focus, Focus::Preview);

    // Tab switches back to FileList when file tree is visible.
    app.handle_event(key_event(KeyCode::Tab));
    assert_eq!(app.focus, Focus::FileList);

    // Tab stays on Preview when file tree is collapsed.
    app.handle_event(key_event(KeyCode::Tab)); // go to Preview
    app.show_file_tree = false;
    app.handle_event(key_event(KeyCode::Tab));
    assert_eq!(app.focus, Focus::Preview);
}

#[test]
fn ctrl_c_quits_from_any_mode() {
    use crossterm::event::{KeyEventKind, KeyEventState, KeyModifiers};

    let dir = TempTestDir::new("mdt-test-ctrl-c-quit");

    let mut app = App::new(dir.path(), Color::Reset).unwrap();

    // Enter Command mode first.
    app.handle_event(key_event(KeyCode::Char(':')));
    assert_eq!(app.mode, AppMode::Command);

    // Ctrl+C quits even from Command mode.
    let ctrl_c = KeyEvent {
        code: KeyCode::Char('c'),
        modifiers: KeyModifiers::CONTROL,
        kind: KeyEventKind::Press,
        state: KeyEventState::NONE,
    };
    app.handle_event(ctrl_c);
    assert!(app.should_quit);
}

// ── Scroll (DocumentState) ──────────────────────────────────

#[test]
fn scroll_down_increments_offset() {
    let dir = TempTestDir::new("mdt-test-scroll-down");
    let content = (0..30).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n\n");
    dir.create_file("long.md", &content);

    let mut app = App::new(dir.path(), Color::Reset).unwrap();
    app.open_file(&dir.path().join("long.md"));
    app.document.viewport_height = 10;
    assert_eq!(app.document.scroll_offset, 0);

    app.document.scroll_down();

    assert_eq!(app.document.scroll_offset, 1);
}

#[test]
fn scroll_half_page_down_moves_half_viewport() {
    let dir = TempTestDir::new("mdt-test-scroll-half-down");
    let content = (0..50).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n\n");
    dir.create_file("long.md", &content);

    let mut app = App::new(dir.path(), Color::Reset).unwrap();
    app.open_file(&dir.path().join("long.md"));
    app.document.viewport_height = 20;

    app.document.scroll_half_page_down();

    assert_eq!(app.document.scroll_offset, 10);
}

#[test]
fn scroll_to_top_resets_to_zero() {
    let dir = TempTestDir::new("mdt-test-scroll-top");
    let content = (0..30).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n\n");
    dir.create_file("long.md", &content);

    let mut app = App::new(dir.path(), Color::Reset).unwrap();
    app.open_file(&dir.path().join("long.md"));
    app.document.viewport_height = 10;
    app.document.scroll_offset = 15;

    app.document.scroll_to_top();

    assert_eq!(app.document.scroll_offset, 0);
}

#[test]
fn scroll_to_bottom_sets_max_scroll() {
    let dir = TempTestDir::new("mdt-test-scroll-bottom");
    let content = (0..50).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n\n");
    dir.create_file("long.md", &content);

    let mut app = App::new(dir.path(), Color::Reset).unwrap();
    app.open_file(&dir.path().join("long.md"));
    app.document.viewport_height = 10;

    app.document.scroll_to_bottom();

    let expected = app.document.rendered_lines.len().saturating_sub(10);
    assert_eq!(app.document.scroll_offset, expected);
    assert!(app.document.scroll_offset > 0);
}

// ── open_file ──────────────────────────────────────────────────

#[test]
fn open_file_rejects_large_files() {
    let dir = TempTestDir::new("mdt-test-open-file-large");
    // Create a file just over 5MB
    let big_path = dir.path().join("big.md");
    let data = vec![b'x'; 5_000_001];
    std::fs::write(&big_path, &data).unwrap();

    let mut app = App::new(dir.path(), Color::Reset).unwrap();
    app.open_file(&big_path);

    assert!(app.status_message.contains("File too large"));
    assert!(app.document.current_file.is_none());
}

#[test]
fn open_file_succeeds_for_small_file() {
    let dir = TempTestDir::new("mdt-test-open-file-small");
    dir.create_file("hello.md", "# Hello");
    let md_path = dir.path().join("hello.md");

    let mut app = App::new(dir.path(), Color::Reset).unwrap();
    app.open_file(&md_path);

    assert!(app.status_message.is_empty());
    assert_eq!(app.document.current_file, Some(md_path));
}

// ── Live preview ──────────────────────────────────────────────────

#[test]
fn toggle_live_preview_flips_enabled() {
    let dir = TempTestDir::new("mdt-test-lp-toggle");
    dir.create_file("test.md", "# Test");
    let mut app = App::new(dir.path(), Color::Reset).unwrap();

    assert!(!app.live_preview.enabled);
    app.toggle_live_preview();
    assert!(app.live_preview.enabled);
    app.toggle_live_preview();
    assert!(!app.live_preview.enabled);
}

#[test]
fn toggle_split_orientation_swaps() {
    let dir = TempTestDir::new("mdt-test-lp-orientation");
    dir.create_file("test.md", "# Test");
    let mut app = App::new(dir.path(), Color::Reset).unwrap();

    assert_eq!(app.live_preview.orientation, SplitOrientation::Horizontal);
    app.toggle_split_orientation();
    assert_eq!(app.live_preview.orientation, SplitOrientation::Vertical);
    app.toggle_split_orientation();
    assert_eq!(app.live_preview.orientation, SplitOrientation::Horizontal);
}

#[test]
fn update_live_preview_renders_editor_content() {
    let dir = TempTestDir::new("mdt-test-lp-update");
    dir.create_file("test.md", "# Hello");
    let file = dir.path().join("test.md");
    let mut app = App::new(dir.path(), Color::Reset).unwrap();
    app.open_file(&file);
    app.enter_editor();
    app.live_preview.enabled = true;

    app.update_live_preview();

    assert!(!app.live_preview.rendered_lines.is_empty());
}

/// End-to-end test: full user flow through handle_event() for Ctrl+p in editor.
#[test]
fn e2e_ctrl_p_toggles_preview_in_editor_via_handle_event() {
    let dir = TempTestDir::new("mdt-test-e2e-ctrl-p");
    dir.create_file("test.md", "# Hello\nWorld");
    let file = dir.path().join("test.md");

    let mut app = App::new(dir.path(), Color::Reset).unwrap();
    app.open_file(&file);
    app.focus = Focus::Preview;

    // Step 1: Press 'i' to enter editor (sets Insert mode).
    app.handle_event(key_event(KeyCode::Char('i')));
    assert_eq!(app.mode, AppMode::Insert);
    assert!(app.editor.textarea.is_some());

    // Step 2: Press Esc to go to Normal mode (still in editor).
    app.handle_event(key_event(KeyCode::Esc));
    assert_eq!(app.mode, AppMode::Normal);
    assert!(app.editor.textarea.is_some()); // still in editor

    // Step 3: Press Ctrl+p to toggle live preview.
    assert!(!app.live_preview.enabled);
    app.handle_event(ctrl_event('p'));
    assert!(app.live_preview.enabled);
    assert_eq!(app.status_message, "Live preview ON");

    // Step 4: Toggle off.
    app.handle_event(ctrl_event('p'));
    assert!(!app.live_preview.enabled);
    assert_eq!(app.status_message, "Live preview OFF");
}

/// Verify Ctrl+p in Insert mode does NOT toggle preview (goes to the textarea instead).
#[test]
fn ctrl_p_in_insert_mode_does_not_toggle_preview() {
    let dir = TempTestDir::new("mdt-test-insert-ctrl-p");
    dir.create_file("test.md", "# Test");
    let file = dir.path().join("test.md");

    let mut app = App::new(dir.path(), Color::Reset).unwrap();
    app.open_file(&file);
    app.focus = Focus::Preview;

    // Enter editor (Insert mode).
    app.handle_event(key_event(KeyCode::Char('i')));
    assert_eq!(app.mode, AppMode::Insert);

    // Ctrl+p in Insert mode should NOT toggle preview.
    app.handle_event(ctrl_event('p'));
    assert!(!app.live_preview.enabled);
}

// ── Width and centring ──────────────────────────────────────────

#[test]
fn center_offset_is_half_the_spare_width_and_only_when_asked() {
    let dir = TempTestDir::new("mdt-test-center-offset");
    dir.create_file("t.md", "# T");
    let mut app = App::new(dir.path(), Color::Reset).unwrap();

    app.max_width = Some(100);
    assert_eq!(app.center_offset(200), 0, "off by default, however wide the pane");

    app.center = true;
    assert_eq!(app.center_offset(200), 50, "half of the hundred columns to spare");
    assert_eq!(app.center_offset(100), 0, "nothing spare at exactly the limit");
    assert_eq!(app.center_offset(60), 0, "nor in a pane narrower than the limit");
    assert_eq!(app.center_offset(201), 50, "odd leftovers round down");

    app.max_width = None;
    assert_eq!(app.center_offset(200), 0, "with no limit there is nothing to centre in");
}

// ── Stdin mode ──────────────────────────────────────────────────

#[test]
fn from_stdin_creates_app_in_stdin_mode() {
    let app = App::from_stdin("# Hello\n\nWorld".to_string(), Color::Reset);
    assert!(app.stdin_mode);
    assert_eq!(app.focus, Focus::Preview);
    assert!(!app.show_file_tree);
    assert!(app.document.current_file.is_none());
    assert!(!app.document.rendered_lines.is_empty());
    assert!(!app.document.rendered_blocks.is_empty());
}

#[test]
fn from_stdin_blocks_editor() {
    let mut app = App::from_stdin("# Hello".to_string(), Color::Reset);
    app.enter_editor();
    assert!(app.editor.textarea.is_none());
    assert_eq!(app.status_message, "Read-only (stdin)");
}

#[test]
fn from_stdin_blocks_file_tree_toggle() {
    let mut app = App::from_stdin("# Hello".to_string(), Color::Reset);
    assert!(!app.show_file_tree);
    app.toggle_file_tree();
    assert!(!app.show_file_tree);
}

#[test]
fn from_stdin_blocks_file_finder() {
    let mut app = App::from_stdin("# Hello".to_string(), Color::Reset);
    app.open_file_finder();
    assert!(matches!(app.overlay, Overlay::None));
    assert_eq!(app.status_message, "Not available (stdin)");
}

#[test]
fn from_stdin_display_path_shows_stdin() {
    let app = App::from_stdin("# Hello".to_string(), Color::Reset);
    assert_eq!(app.display_file_path(), "<stdin>");
}

#[test]
fn from_stdin_navigation_works() {
    let content = (0..50).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n\n");
    let mut app = App::from_stdin(content, Color::Reset);
    app.document.viewport_height = 10;

    // Scroll down
    app.document.scroll_down();
    assert_eq!(app.document.scroll_offset, 1);

    // Scroll to top
    app.document.scroll_to_top();
    assert_eq!(app.document.scroll_offset, 0);

    // Search mode entry
    app.handle_event(key_event(KeyCode::Char('/')));
    assert_eq!(app.mode, AppMode::Search);
    assert!(app.search.active);
}

#[test]
fn from_stdin_help_overlay_works() {
    let mut app = App::from_stdin("# Hello".to_string(), Color::Reset);
    app.handle_event(key_event(KeyCode::Char('?')));
    assert!(matches!(app.overlay, Overlay::Help));
    app.handle_event(key_event(KeyCode::Char('?')));
    assert!(matches!(app.overlay, Overlay::None));
}

#[test]
fn from_stdin_quit_works() {
    let mut app = App::from_stdin("# Hello".to_string(), Color::Reset);
    app.handle_event(key_event(KeyCode::Char('q')));
    assert!(app.should_quit);
}

#[test]
fn render_width_uncapped_by_default() {
    let app = App::from_stdin("# Hello".to_string(), Color::Reset);
    assert_eq!(app.max_width, None);
    assert_eq!(app.render_width(200), 200);
}

#[test]
fn render_width_caps_at_max_width() {
    let mut app = App::from_stdin("# Hello".to_string(), Color::Reset);
    app.max_width = Some(100);
    assert_eq!(app.render_width(200), 100);
    assert_eq!(app.render_width(100), 100);
    // Narrower terminals still wrap to the actual available width.
    assert_eq!(app.render_width(60), 60);
}

// ── Single-file mode ────────────────────────────────────────────

/// Launch `path` as `mdt <file>` would.
fn launch(path: &std::path::Path) -> App {
    let mut app = App::new(path, Color::Reset).unwrap();
    app.open_launch_file();
    app
}

fn canonical(path: &std::path::Path) -> std::path::PathBuf {
    std::fs::canonicalize(path).unwrap()
}

fn press_ctrl_e(app: &mut App) {
    app.handle_event(KeyEvent::new(KeyCode::Char('e'), KeyModifiers::CONTROL));
}

#[test]
fn file_launch_starts_in_single_file_mode() {
    let dir = TempTestDir::new("mdt-test-single-launch");
    dir.create_file("test.md", "# Test");
    dir.create_file("other.md", "# Other");

    let app = launch(&dir.path().join("test.md"));

    assert_eq!(app.session_mode, SessionMode::SingleFile);
    assert_eq!(app.root_path, canonical(dir.path()));
    assert_eq!(app.document.file_content, "# Test");
    assert!(app.tree.tree_items.is_empty());
    assert!(app.tree.path_map.is_empty());
    assert!(app.tree.tree_state.selected().is_empty());
    assert!(!app.show_file_tree);
    assert_eq!(app.focus, Focus::Preview);
    assert!(app.dir_lock.is_none());
    assert!(!crate::lock::lock_path_for(&canonical(dir.path())).exists());
}

#[test]
fn file_launch_opens_non_markdown_file() {
    let dir = TempTestDir::new("mdt-test-single-txt");
    dir.create_file("notes.txt", "plain text");

    let app = launch(&dir.path().join("notes.txt"));

    assert_eq!(app.document.file_content, "plain text");
    assert!(app.status_message.is_empty());
}

#[test]
fn failed_watch_upgrade_leaves_single_file_mode_and_releases_lock() {
    use notify::RecursiveMode;

    let dir = TempTestDir::new("mdt-test-single-watch-failure");
    dir.create_file("test.md", "# Test");
    let mut app = launch(&dir.path().join("test.md"));
    let (_events, watcher) =
        crate::watcher::spawn_watcher(&app.root_path, RecursiveMode::NonRecursive).unwrap();
    app.watcher = Some(watcher);
    // A root disappearing before registration must fail the transition.
    app.root_path = app.root_path.join("missing");

    press_ctrl_e(&mut app);

    assert_eq!(app.session_mode, SessionMode::SingleFile);
    assert!(!app.show_file_tree);
    assert!(app.dir_lock.is_none());
    assert!(app.status_message.contains("failed to watch"));
    assert!(DirLock::acquire(&app.root_path).is_ok());
}

#[cfg(unix)]
#[test]
fn file_launch_resolves_symlink_to_target_parent() {
    let dir = TempTestDir::new("mdt-test-single-symlink");
    let target_dir = dir.path().join("target");
    std::fs::create_dir(&target_dir).unwrap();
    dir.create_file("target/real.md", "# Real");
    let link = dir.path().join("link.md");
    std::os::unix::fs::symlink(target_dir.join("real.md"), &link).unwrap();

    let app = launch(&link);

    assert_eq!(app.root_path, canonical(&target_dir));
    assert_eq!(app.document.current_file, Some(canonical(&target_dir).join("real.md")));
}

#[test]
fn file_launch_opens_dotfile_without_tree_selection() {
    let dir = TempTestDir::new("mdt-test-single-dotfile");
    dir.create_file(".hidden.md", "# Hidden");
    dir.create_file("visible.md", "# Visible");

    let mut app = launch(&dir.path().join(".hidden.md"));
    assert_eq!(app.document.file_content, "# Hidden");

    press_ctrl_e(&mut app);

    assert_eq!(app.session_mode, SessionMode::Directory);
    assert!(app.tree.tree_state.selected().is_empty());
}

#[cfg(unix)]
#[test]
fn app_new_rejects_fifo() {
    let dir = TempTestDir::new("mdt-test-fifo");
    let fifo = dir.path().join("pipe.md");
    let status = std::process::Command::new("mkfifo").arg(&fifo).status().unwrap();
    assert!(status.success());

    let err = App::new(&fifo, Color::Reset).err().unwrap();

    assert!(err.to_string().contains("not a regular file or directory"));
}

#[test]
fn launch_file_honors_max_file_size() {
    let dir = TempTestDir::new("mdt-test-single-max-size");
    dir.create_file("test.md", "# A heading longer than the limit");

    let mut app = App::new(&dir.path().join("test.md"), Color::Reset).unwrap();
    app.max_file_size = 10;
    app.open_launch_file();

    assert!(app.status_message.contains("File too large"));
    assert!(app.document.current_file.is_none());
}

#[test]
fn ctrl_e_enters_directory_mode_and_selects_open_file() {
    let dir = TempTestDir::new("mdt-test-single-space-e");
    dir.create_file("a.md", "# A");
    dir.create_file("b.md", "# B");
    let mut app = launch(&dir.path().join("b.md"));

    press_ctrl_e(&mut app);

    assert_eq!(app.session_mode, SessionMode::Directory);
    assert!(app.dir_lock.is_some());
    assert!(crate::lock::lock_path_for(&canonical(dir.path())).exists());
    assert_eq!(app.tree.tree_items.len(), 2);
    assert_eq!(app.tree.path_map.len(), 2);
    assert_eq!(app.tree.tree_state.selected(), ["b.md".to_string()]);
    assert!(app.show_file_tree);
    assert_eq!(app.focus, Focus::FileList);
}

#[test]
fn ctrl_e_with_locked_directory_stays_in_single_file_mode() {
    let dir = TempTestDir::new("mdt-test-single-locked");
    dir.create_file("test.md", "# Test");
    let _other = crate::lock::DirLock::acquire(&canonical(dir.path())).unwrap();
    let mut app = launch(&dir.path().join("test.md"));

    press_ctrl_e(&mut app);

    assert!(app.status_message.contains("another mdt instance is already running on"));
    assert_eq!(app.session_mode, SessionMode::SingleFile);
    assert!(app.dir_lock.is_none());
    assert!(app.tree.tree_items.is_empty());
    assert!(app.tree.path_map.is_empty());
    assert!(!app.show_file_tree);
    assert_eq!(app.focus, Focus::Preview);
    assert!(crate::lock::lock_path_for(&canonical(dir.path())).exists());
}

#[test]
fn second_ctrl_e_only_hides_the_tree() {
    let dir = TempTestDir::new("mdt-test-single-space-e-twice");
    dir.create_file("test.md", "# Test");
    let mut app = launch(&dir.path().join("test.md"));

    press_ctrl_e(&mut app);
    press_ctrl_e(&mut app);

    assert!(!app.show_file_tree);
    assert_eq!(app.focus, Focus::Preview);
    assert_eq!(app.session_mode, SessionMode::Directory);
    assert!(app.dir_lock.is_some());
    assert!(!app.tree.path_map.is_empty());
}

#[test]
fn ff_is_refused_until_directory_mode() {
    let dir = TempTestDir::new("mdt-test-single-ff");
    dir.create_file("test.md", "# Test");
    let mut app = launch(&dir.path().join("test.md"));

    app.handle_event(key_event(KeyCode::Char('f')));
    app.handle_event(key_event(KeyCode::Char('f')));
    assert!(matches!(app.overlay, Overlay::None));
    assert!(app.status_message.contains("Ctrl+e"));

    press_ctrl_e(&mut app);
    app.handle_event(key_event(KeyCode::Char('f')));
    app.handle_event(key_event(KeyCode::Char('f')));

    assert!(matches!(app.overlay, Overlay::FileFinder));
    assert_eq!(app.file_finder.results.len(), 1);
}
