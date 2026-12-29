//! Handlers for filesystem watcher events.

use std::path::Path;

use crate::markdown::{deduplicate_links, render_markdown_blocks, rewrap_blocks};
use crate::watcher::FsEvent;
use crate::{file_ops, file_tree};

use super::{App, SessionMode};

impl App {
    /// Dispatch a filesystem event to the appropriate handler.
    pub(crate) fn handle_fs_event(&mut self, event: FsEvent) {
        match event {
            FsEvent::FileModified(path) => self.handle_file_modified(&path),
            FsEvent::EntryCreated { path, is_dir } => self.handle_entry_created(&path, is_dir),
            FsEvent::EntryRemoved(path) => self.handle_entry_removed(&path),
            FsEvent::EntryRenamed { from, to } => self.handle_entry_renamed(&from, &to),
        }
    }

    fn handle_file_modified(&mut self, path: &Path) {
        let Some(ref current) = self.document.current_file else {
            return;
        };
        if current != path {
            return;
        }

        let new_content = match file_ops::read_text_file(path, self.max_file_size) {
            Ok(content) => content,
            Err(e)
                if self.session_mode == SessionMode::SingleFile
                    && e.downcast_ref::<std::io::Error>()
                        .is_some_and(|error| error.kind() == std::io::ErrorKind::NotFound) =>
            {
                self.document.file_missing = true;
                self.status_message = "File deleted".to_string();
                return;
            }
            Err(e) => {
                self.status_message = format!("Error reloading: {e}");
                return;
            }
        };

        let was_missing = std::mem::take(&mut self.document.file_missing);
        // Content equality check: skip if nothing actually changed (e.g. our own save triggered this).
        if new_content == self.document.file_content {
            if was_missing {
                self.status_message = "File restored".to_string();
            }
            return;
        }

        if self.editor.textarea.is_some() {
            // Editor is active — warn the user instead of reloading.
            self.editor.external_change_detected = true;
            self.status_message = "File changed on disk! :e to reload, :w to overwrite".to_string();
        } else {
            // Auto-reload in preview mode.
            self.reload_preview_content(&new_content);
            self.status_message = "reloaded".to_string();
        }
    }

    fn handle_entry_created(&mut self, path: &Path, is_dir: bool) {
        // Vim save pattern: delete + rename → Create event for the file we already have open.
        // Checked before the markdown filter because any text file can be opened by name.
        if self.document.current_file.as_deref() == Some(path) {
            self.handle_file_modified(path);
            if self.tree.path_map.contains_key(&self.relative_path_str(path)) {
                return;
            }
        }

        if self.is_watched_tree_entry(path, is_dir) {
            self.refresh_tree_add(path, is_dir, None);
        }
    }

    fn handle_entry_removed(&mut self, path: &Path) {
        if self.is_watched_tree_entry(path, true) {
            self.refresh_tree_remove(path, None);
        }

        if self.document.current_file.as_deref() == Some(path) {
            if self.session_mode == SessionMode::SingleFile {
                // Keep the explicit target and last good content while it is absent.
                self.document.file_missing = true;
            } else {
                self.document.clear();
            }
            self.status_message = "File deleted".to_string();
        }
    }

    fn handle_entry_renamed(&mut self, from: &Path, to: &Path) {
        let is_dir = to.is_dir();

        match (self.is_watched_tree_entry(from, is_dir), self.is_watched_tree_entry(to, is_dir)) {
            (true, true) => self.refresh_tree_move(from, to, is_dir, None),
            (true, false) => self.refresh_tree_remove(from, None),
            (false, true) => self.refresh_tree_add(to, is_dir, None),
            (false, false) => {}
        }

        if self.document.current_file.as_deref() == Some(from) {
            if self.session_mode == SessionMode::SingleFile && from.is_file() {
                // Some editors move the original aside and then install its replacement.
                self.handle_file_modified(from);
                return;
            }
            self.document.current_file = Some(to.to_path_buf());
            self.status_message = format!(
                "File renamed → {}",
                to.file_name().and_then(|n| n.to_str()).unwrap_or("?")
            );
        } else if self.document.current_file.as_deref() == Some(to) {
            self.handle_file_modified(to);
        }
    }

    /// Tree discovery excludes dot paths and non-Markdown files. Document events
    /// are handled independently because an explicit path can open either.
    fn is_watched_tree_entry(&self, path: &Path, is_dir: bool) -> bool {
        if self.session_mode != SessionMode::Directory {
            return false;
        }
        let Ok(relative) = path.strip_prefix(&self.root_path) else {
            return false;
        };
        let Some(name) = relative.file_name().and_then(|name| name.to_str()) else {
            return false;
        };
        (is_dir || file_tree::has_md_extension(name))
            && relative.iter().all(|part| part.to_str().is_some_and(|part| !part.starts_with('.')))
    }

    /// Re-render preview from new file content, preserving scroll position.
    fn reload_preview_content(&mut self, new_content: &str) {
        let base_dir = self.document.current_file.as_deref().and_then(std::path::Path::parent);
        let (blocks, links) = render_markdown_blocks(new_content, base_dir);
        let links = deduplicate_links(links);
        let width = if self.document.viewport_width > 0 {
            Some(self.document.viewport_width)
        } else {
            None
        };
        self.images.clear_cache();
        let (rendered, block_line_starts) = rewrap_blocks(&blocks, width, self.images.layout());

        self.document.rendered_lines = rendered;
        self.document.rebuild_lower_cache();
        self.document.block_line_starts = block_line_starts;
        self.document.rendered_blocks = blocks;
        self.document.links = links;
        self.document.file_content = new_content.to_string();
        self.document.rebuild_heading_index();

        // Preserve scroll position, clamped to new content length.
        self.document.clamp_scroll();
    }
}

#[cfg(test)]
mod tests {
    use crate::app::App;
    use crate::test_util::TempTestDir;
    use crate::watcher::FsEvent;
    use ratatui::style::Color;

    // ── handle_file_modified ─────────────────────────────────────

    #[test]
    fn modified_auto_reloads_preview() {
        let dir = TempTestDir::new("mdt-wh-reload");
        dir.create_file("test.md", "# Old");
        let file = dir.path().join("test.md");

        let mut app = App::new(dir.path(), Color::Reset).unwrap();
        app.open_file(&file);
        assert_eq!(app.document.file_content, "# Old");

        // Overwrite on disk.
        std::fs::write(&file, "# New").unwrap();
        app.handle_fs_event(FsEvent::FileModified(file));

        assert_eq!(app.document.file_content, "# New");
        assert_eq!(app.status_message, "reloaded");
    }

    #[test]
    fn modified_warns_in_editor() {
        let dir = TempTestDir::new("mdt-wh-editor-warn");
        dir.create_file("test.md", "# Old");
        let file = dir.path().join("test.md");

        let mut app = App::new(dir.path(), Color::Reset).unwrap();
        app.open_file(&file);
        app.enter_editor();

        // Overwrite on disk while editor is open.
        std::fs::write(&file, "# New").unwrap();
        app.handle_fs_event(FsEvent::FileModified(file));

        assert!(app.editor.external_change_detected);
        assert!(app.status_message.contains("changed on disk"));
        // Content should NOT be updated — editor is active.
        assert_eq!(app.document.file_content, "# Old");
    }

    #[test]
    fn modified_skips_different_file() {
        let dir = TempTestDir::new("mdt-wh-skip-diff");
        dir.create_file("a.md", "# A");
        dir.create_file("b.md", "# B");

        let mut app = App::new(dir.path(), Color::Reset).unwrap();
        app.open_file(&dir.path().join("a.md"));
        app.status_message.clear();

        app.handle_fs_event(FsEvent::FileModified(dir.path().join("b.md")));
        assert!(app.status_message.is_empty());
    }

    #[test]
    fn modified_skips_unchanged() {
        let dir = TempTestDir::new("mdt-wh-skip-same");
        dir.create_file("test.md", "# Same");
        let file = dir.path().join("test.md");

        let mut app = App::new(dir.path(), Color::Reset).unwrap();
        app.open_file(&file);
        app.status_message.clear();

        // File content on disk is identical — should be a no-op.
        app.handle_fs_event(FsEvent::FileModified(file));
        assert!(app.status_message.is_empty());
    }

    // ── handle_entry_created ─────────────────────────────────────

    #[test]
    fn created_md_refreshes_tree() {
        let dir = TempTestDir::new("mdt-wh-create-md");
        dir.create_file("test.md", "# Test");

        let mut app = App::new(dir.path(), Color::Reset).unwrap();

        // Create a new file on disk, then send the event.
        let new_file = dir.path().join("new.md");
        std::fs::write(&new_file, "# New").unwrap();
        app.handle_fs_event(FsEvent::EntryCreated { path: new_file, is_dir: false });

        assert!(app.tree.path_map.contains_key("new.md"));
    }

    #[test]
    fn created_non_md_ignored() {
        let dir = TempTestDir::new("mdt-wh-create-txt");
        dir.create_file("test.md", "# Test");

        let mut app = App::new(dir.path(), Color::Reset).unwrap();

        let txt_file = dir.path().join("file.txt");
        std::fs::write(&txt_file, "hello").unwrap();
        app.handle_fs_event(FsEvent::EntryCreated { path: txt_file, is_dir: false });

        assert!(!app.tree.path_map.contains_key("file.txt"));
    }

    #[test]
    fn created_current_file_triggers_reload() {
        let dir = TempTestDir::new("mdt-wh-create-vim");
        dir.create_file("test.md", "# Original");
        let file = dir.path().join("test.md");

        let mut app = App::new(dir.path(), Color::Reset).unwrap();
        app.open_file(&file);

        // Overwrite to simulate vim's delete+rename pattern.
        std::fs::write(&file, "# Updated").unwrap();
        app.handle_fs_event(FsEvent::EntryCreated { path: file, is_dir: false });

        assert_eq!(app.document.file_content, "# Updated");
        assert_eq!(app.status_message, "reloaded");
    }

    // ── handle_entry_removed ─────────────────────────────────────

    #[test]
    fn removed_current_clears_document() {
        let dir = TempTestDir::new("mdt-wh-remove");
        dir.create_file("test.md", "# Test");
        let file = dir.path().join("test.md");

        let mut app = App::new(dir.path(), Color::Reset).unwrap();
        app.open_file(&file);

        app.handle_fs_event(FsEvent::EntryRemoved(file));

        assert!(app.document.current_file.is_none());
        assert!(app.document.file_content.is_empty());
        assert_eq!(app.status_message, "File deleted");
    }

    // ── handle_entry_renamed ─────────────────────────────────────

    #[test]
    fn renamed_current_updates_path() {
        let dir = TempTestDir::new("mdt-wh-rename");
        dir.create_file("old.md", "# Old");

        let old_path = dir.path().join("old.md");
        let new_path = dir.path().join("new.md");

        let mut app = App::new(dir.path(), Color::Reset).unwrap();
        app.open_file(&old_path);

        // Create new file on disk (the rename target).
        std::fs::rename(&old_path, &new_path).unwrap();
        app.handle_fs_event(FsEvent::EntryRenamed { from: old_path, to: new_path.clone() });

        assert_eq!(app.document.current_file, Some(new_path));
        assert!(app.status_message.contains("renamed"));
    }

    // ── single-file mode ─────────────────────────────────────────

    /// Launch `name` as `mdt <file>` would, returning the app and canonical path.
    fn launch_file(dir: &TempTestDir, name: &str) -> (App, std::path::PathBuf) {
        dir.create_file(name, "# Old");
        let file = std::fs::canonicalize(dir.path().join(name)).unwrap();
        let mut app = App::new(&file, Color::Reset).unwrap();
        app.open_launch_file();
        (app, file)
    }

    #[test]
    fn single_file_create_event_leaves_tree_empty() {
        let dir = TempTestDir::new("mdt-wh-single-create");
        let (mut app, file) = launch_file(&dir, "test.md");

        let other = file.with_file_name("other.md");
        std::fs::write(&other, "# Other").unwrap();
        app.handle_fs_event(FsEvent::EntryCreated { path: other, is_dir: false });

        assert!(app.tree.path_map.is_empty());
        assert!(app.tree.tree_items.is_empty());
    }

    #[test]
    fn single_file_modify_event_reloads() {
        let dir = TempTestDir::new("mdt-wh-single-modify");
        let (mut app, file) = launch_file(&dir, "test.md");

        std::fs::write(&file, "# New").unwrap();
        app.handle_fs_event(FsEvent::FileModified(file));

        assert_eq!(app.document.file_content, "# New");
        assert_eq!(app.status_message, "reloaded");
    }

    #[test]
    fn non_md_delete_and_recreate_reloads() {
        let dir = TempTestDir::new("mdt-wh-single-recreate");
        let (mut app, file) = launch_file(&dir, "notes.txt");

        std::fs::remove_file(&file).unwrap();
        app.handle_fs_event(FsEvent::EntryRemoved(file.clone()));
        assert_eq!(app.document.current_file.as_deref(), Some(file.as_path()));
        assert_eq!(app.status_message, "File deleted");

        std::fs::write(&file, "# New").unwrap();
        app.handle_fs_event(FsEvent::EntryCreated { path: file, is_dir: false });

        assert_eq!(app.document.file_content, "# New");
        assert_eq!(app.status_message, "reloaded");
    }

    #[test]
    fn path_only_event_marks_missing_file_and_recovers_identical_content() {
        let dir = TempTestDir::new("mdt-wh-path-only");
        let (mut app, path) = launch_file(&dir, "notes.txt");
        std::fs::remove_file(&path).unwrap();
        app.handle_fs_event(FsEvent::FileModified(path.clone()));
        assert_eq!(app.status_message, "File deleted");

        std::fs::write(&path, "# Old").unwrap();
        app.handle_fs_event(FsEvent::FileModified(path));
        assert_eq!(app.status_message, "File restored");
    }

    #[test]
    fn paired_rename_to_open_file_reloads() {
        let dir = TempTestDir::new("mdt-wh-single-rename");
        let (mut app, to) = launch_file(&dir, "notes.txt");
        let from = to.with_file_name(".replacement");
        std::fs::write(&from, "# New").unwrap();
        std::fs::rename(&from, &to).unwrap();

        app.handle_fs_event(FsEvent::EntryRenamed { from, to });

        assert_eq!(app.document.file_content, "# New");
    }

    #[test]
    fn external_reload_respects_size_limit() {
        let dir = TempTestDir::new("mdt-wh-single-size");
        let (mut app, path) = launch_file(&dir, "notes.txt");
        app.max_file_size = 5;
        std::fs::write(&path, "# Now oversized").unwrap();

        app.handle_fs_event(FsEvent::FileModified(path));

        assert_eq!(app.document.file_content, "# Old");
        assert!(app.status_message.contains("File too large"));
    }

    #[test]
    fn open_dotfile_reloads_without_becoming_a_tree_entry() {
        let dir = TempTestDir::new("mdt-wh-dotfile");
        let (mut app, path) = launch_file(&dir, ".notes.md");
        assert!(app.enter_directory_mode());
        std::fs::write(&path, "# Updated").unwrap();
        app.handle_fs_event(FsEvent::FileModified(path.clone()));

        assert_eq!(app.document.file_content, "# Updated");
        app.handle_fs_event(FsEvent::EntryCreated { path, is_dir: false });
        assert!(!app.tree.path_map.contains_key(".notes.md"));
    }
}
