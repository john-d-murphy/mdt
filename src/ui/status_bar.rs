//! Status bar widget.

use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;
use unicode_width::UnicodeWidthStr;

use crate::app::{App, AppMode, SessionMode, SplitOrientation};

/// Draw the status bar at the bottom of the screen.
pub fn draw_status_bar(frame: &mut Frame, app: &App, area: Rect) {
    // In Command mode, show ":" + command_buffer as the full status bar.
    if app.mode == AppMode::Command {
        let line = Line::from(vec![Span::raw(format!(":{}█", app.command_buffer))]);
        let bar = Paragraph::new(line);
        frame.render_widget(bar, area);
        return;
    }

    // In Search mode, show "/" + search_query as the full status bar.
    if app.mode == AppMode::Search {
        let line = Line::from(vec![Span::raw(format!("/{}█", app.search.query))]);
        let bar = Paragraph::new(line);
        frame.render_widget(bar, area);
        return;
    }

    // Left: mode indicator (reversed style).
    let mode = format!(" {} ", app.mode);

    // Session tag, unreversed so it does not read as an input mode. Stdin has none.
    let tag = match app.session_mode {
        _ if app.stdin_mode => "",
        SessionMode::SingleFile => "[FILE] ",
        SessionMode::Directory => "[DIR] ",
    };

    // Center: file path + dirty indicator + status message.
    let file_info = app.display_file_path();

    let dirty_indicator = if app.editor.is_dirty { " [+]" } else { "" };

    let preview_indicator = if app.live_preview.enabled && app.editor.textarea.is_some() {
        match app.live_preview.orientation {
            SplitOrientation::Horizontal => "[Preview H]",
            SplitOrientation::Vertical => "[Preview V]",
        }
    } else {
        ""
    };
    let preview_sep = if preview_indicator.is_empty() { "" } else { " " };

    let center = if !app.status_message.is_empty() {
        if file_info.is_empty() {
            app.status_message.clone()
        } else {
            format!(
                "{}{}{}{} {}",
                file_info, dirty_indicator, preview_sep, preview_indicator, app.status_message
            )
        }
    } else if !file_info.is_empty() {
        format!("{}{}{}{}", file_info, dirty_indicator, preview_sep, preview_indicator)
    } else {
        String::new()
    };

    // Right: line position when a file is open.
    let right = if (app.document.current_file.is_some() || app.stdin_mode)
        && !app.document.rendered_lines.is_empty()
    {
        format!(
            "Ln {}/{} ",
            app.document.scroll_offset.saturating_add(1),
            app.document.rendered_lines.len()
        )
    } else {
        String::new()
    };

    // Calculate padding to right-align the line position.
    let mode_len = mode.width();
    let center_len = center.width() + 1; // +1 for space after mode
    let right_len = right.width();
    let used = mode_len + tag.width() + center_len + right_len;
    let padding = if area.width as usize > used { area.width as usize - used } else { 1 };

    let line = Line::from(vec![
        Span::styled(mode, Style::default().add_modifier(Modifier::REVERSED)),
        Span::raw(" "),
        Span::raw(tag),
        Span::raw(center),
        Span::raw(" ".repeat(padding)),
        Span::raw(right),
    ]);

    let bar = Paragraph::new(line);
    frame.render_widget(bar, area);
}

#[cfg(test)]
mod tests {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use ratatui::backend::TestBackend;
    use ratatui::style::Color;
    use ratatui::Terminal;

    use super::*;
    use crate::test_util::TempTestDir;

    /// Render the status bar on an 80-column row and return its text.
    fn render(app: &App) -> String {
        let mut terminal = Terminal::new(TestBackend::new(80, 1)).unwrap();
        terminal.draw(|f| draw_status_bar(f, app, f.area())).unwrap();
        terminal.backend().buffer().content().iter().map(ratatui::buffer::Cell::symbol).collect()
    }

    fn file_app(dir: &TempTestDir) -> App {
        dir.create_file("test.md", "# Test");
        let mut app = App::new(&dir.path().join("test.md"), Color::Reset).unwrap();
        app.open_launch_file();
        app
    }

    #[test]
    fn file_launch_shows_file_tag() {
        let dir = TempTestDir::new("mdt-test-status-file");
        let text = render(&file_app(&dir));
        assert!(text.starts_with(" NORMAL  [FILE] test.md"), "{text:?}");
    }

    #[test]
    fn directory_launch_shows_dir_tag() {
        let dir = TempTestDir::new("mdt-test-status-dir");
        let app = App::new(dir.path(), Color::Reset).unwrap();
        let text = render(&app);
        assert!(text.starts_with(" NORMAL  [DIR] "), "{text:?}");
    }

    #[test]
    fn ctrl_e_switches_tag_to_dir() {
        let dir = TempTestDir::new("mdt-test-status-switch");
        let mut app = file_app(&dir);

        app.handle_event(KeyEvent::new(KeyCode::Char('e'), KeyModifiers::CONTROL));

        let text = render(&app);
        assert!(text.contains("[DIR] test.md"), "{text:?}");
        assert!(!text.contains("[FILE]"), "{text:?}");
    }

    #[test]
    fn stdin_shows_no_tag() {
        let app = App::from_stdin("# Hello".to_string(), Color::Reset);
        let text = render(&app);
        assert!(text.starts_with(" NORMAL  <stdin>"), "{text:?}");
        assert!(!text.contains('['), "{text:?}");
    }

    #[test]
    fn line_position_stays_right_aligned_with_tag() {
        let dir = TempTestDir::new("mdt-test-status-align");
        let app = file_app(&dir);
        let right = format!("Ln 1/{} ", app.document.rendered_lines.len());
        let text = render(&app);
        assert!(text.ends_with(&right), "{text:?}");
    }
}
