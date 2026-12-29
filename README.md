# mdt

A fast, terminal-based markdown viewer and editor built with Rust.

**[Documentation](https://mdt.purbayan.me/)**

Point `mdt` at a directory and you get a file tree, a fully rendered markdown preview, a built-in editor with vim-style keybindings, and a live split-pane preview that updates as you type. It renders headings, code blocks with syntax highlighting, tables, task lists, blockquotes, and more, all inside your terminal.

![Demo](public/demo.gif)

## Features

**File browser**

- Collapsible file tree with directory navigation
- File search/filter that narrows the tree as you type
- Toggle the file tree on or off with `Ctrl+e`
- File management: create, delete, rename, and move files and directories
- Nested path creation (e.g. `abc/def/notes.md`)
- Fuzzy file finder to quickly jump to any file
- File watching with automatic reload when files change on disk

**Markdown preview**

- Headings (H1 through H6) with distinct color and weight
- Bold, italic, and strikethrough text
- Inline code with background highlighting
- Fenced code blocks with syntax highlighting (powered by syntect)
- Code blocks rendered with box-drawing borders
- Ordered and unordered lists with proper nesting
- Hanging indents on wrapped list continuation lines
- Task lists with checkbox rendering (unchecked/checked)
- Blockquotes with vertical bar indicators, including nested blockquotes
- Tables with box-drawing borders and bold headers
- Horizontal rules
- Links with a searchable link picker overlay
- Autolinks
- Scrollbar that appears when content exceeds the viewport
- Heading jump navigation (`[` / `]`)
- Inline images: PNG, JPEG, GIF, WebP, BMP and SVG, drawn with the terminal's graphics (kitty, sixel, iTerm2) or as unicode half-blocks elsewhere; `Ctrl+g` / `:images` turns them off, `--no-images` never asks; press `I` or click an image to open it large in a zoomable viewer, `n` / `N` to step through the document's images
- [quine](https://github.com/indeterminacy/homunculus) link lines (`—links-to→ Name [id kind]` items under `## Links out` / `## Links in`) painted like quine's triage: relationship bold yellow, name bold, id cyan, `[dangling]` red, what was said on the edge hung in italic

**Editor**

- Built-in text editor with vim-style keybindings
- Insert and Normal modes
- Dirty-file tracking with unsaved-changes warnings
- Save, save-and-quit, and force-quit commands
- Reload file from disk with `:e` / `:edit` command

**Live preview**

- Real-time split-pane preview that updates as you type
- Horizontal (editor left, preview right) and vertical (editor top, preview bottom) split modes
- Debounced rendering to keep editing responsive
- Parallel scrolling between editor and preview panes
- Toggle with `Ctrl+p` or the `:preview` command
- Swap split orientation with `Ctrl+s`

**Search**

- In-document search with match count and navigation
- File tree search that filters entries in real time
- Wrapping match navigation (n/N)

**Terminal integration**

- Mouse support: scroll wheel to scroll, click to switch panes, click a link to open it, click an image to zoom it, drag to select text, right-click to make a note about the page, drag to select text, right-click to make a note about the page
- Width-aware text wrapping for paragraphs, headings, blockquotes, and lists
- Code block and table truncation for narrow terminals
- Terminal background color detection (prevents transparency bleed)
- `NO_COLOR` environment variable support
- Dirty-flag rendering (only redraws when something changes)
- Pre-warmed syntax highlighting on a background thread
- Advisory file locking to prevent concurrent instance conflicts
- Welcome screen with ASCII art logo
- Help overlay and link picker modal
- Panic-safe terminal teardown

## Installation

Install from [crates.io](https://crates.io/crates/mdtui):

```
cargo install mdtui
```

Or build from source:

```
cargo build --release
```

The binary will be at `target/release/mdt`.

## Usage

```
mdt [path] [--max-file-size <bytes>] [--max-width <columns>] [--center] [--no-images]
    [--note-command <cmd>]
    [--note-command <cmd>]
```

Opens the given directory or file. Defaults to the current directory if no path is provided.

- `mdt <dir>` starts in directory mode (`[DIR]` in the status bar): the directory is scanned and locked to one instance.
- `mdt <file>` starts in single-file mode (`[FILE]`): the file opens with no directory scan and no lock. `Ctrl+e` switches to directory mode, rooted at the file's parent; `ff` is available only there.

| Flag | Description |
|------|-------------|
| `--max-file-size <bytes>` | Maximum file size to open (default: 5 MB) |
| `--max-width <columns>` | Maximum render width in columns; also `MDT_MAX_WIDTH` env var (default: terminal width) |
| `--no-images` | Don't draw images, show `[image: alt]` instead; also `MDT_NO_IMAGES=1` |
| `--center` | Centre the text in the pane, where `--max-width` leaves room; also `MDT_CENTER=1` |
| `--note-command <cmd>` | Shell command a right-click makes a note with; also `MDT_NOTE_COMMAND` |
| `--note-command <cmd>` | Shell command a right-click makes a note with; also `MDT_NOTE_COMMAND` |

When `mdt` starts on a directory, you'll see the welcome screen. Press `Ctrl+e` to open the file tree, navigate to a markdown file, and press `Enter` to preview it.

## Keybindings

### Navigation

| Key | Action |
|-----|--------|
| `j` / `k` / `Down` / `Up` | Scroll down / up (preview), navigate items (file tree) |
| `gg` / `<` / `Home` | Jump to top |
| `G` / `>` / `End` | Jump to bottom |
| `Ctrl+d` | Half page down |
| `Ctrl+u` | Half page up |
| `Space` / `PageDown` | Full page down (like `less`) |
| `b` / `PageUp` | Full page up |
| `Tab` | Switch focus between file tree and preview |

### File Tree

| Key | Action |
|-----|--------|
| `Enter` | Open file / toggle directory |
| `h` / `Left` | Collapse directory |
| `l` / `Right` | Expand directory |
| `Ctrl+e` | Toggle file tree visibility (from single-file mode, also switches to directory mode) |
| `a` | Create new file |
| `A` | Create new directory |
| `d` | Delete file or directory |
| `r` | Rename file or directory |
| `m` | Move file or directory |
| `Backspace` | Collapse directory |
| `ff` | Fuzzy file finder |

### Preview

| Key | Action |
|-----|--------|
| `[` | Jump to previous heading |
| `]` | Jump to next heading |

### Editor

| Key | Action |
|-----|--------|
| `i` / `e` | Enter edit mode (from preview) |
| `Esc` | Exit insert mode / exit editor |
| `:w` | Save |
| `:wq` / `:x` | Save and exit editor |
| `:q` | Quit editor (warns on unsaved changes) |
| `:q!` | Force quit editor (discards changes) |
| `:e` / `:edit` | Reload file from disk |

### Live Preview

| Key | Action |
|-----|--------|
| `Ctrl+p` | Toggle live preview split |
| `Ctrl+s` | Swap split orientation (horizontal / vertical) |
| `:preview` | Toggle live preview (command mode) |
| `Ctrl+g` / `:images` | Toggle inline images |
| `:width <n>` | Set the wrap width in columns (`:width 0` for the pane's own) |
| `:center` | Centre the text in the pane, or set it back to the left |
| `I` / click an image | Open the image viewer (`+`/`-` zoom, `hjkl` pan, `0` whole, `n`/`N` next/previous, `esc` close) |

### Search

| Key | Action |
|-----|--------|
| `/` | Start search |
| `Enter` | Confirm search |
| `n` | Next match |
| `N` | Previous match |
| `Esc` | Cancel search |

### Other

| Key | Action |
|-----|--------|
| `o` | Open link picker (in preview) |
| `?` | Toggle help overlay |
| `q` | Quit |
| `Ctrl+c` | Force quit from any mode |

## Taking notes about what you are reading

Drag over the text to select some of it, then right-click to open a box. A note can be the
passage you selected, something you typed, or both — so with a selection in hand, `Ctrl+d`
on an empty box notes the passage alone. The comment wraps and takes as many lines as it
needs; Enter starts another line.

| Key | Action |
|---|---|
| `Ctrl+d` | make the note |
| `Ctrl+e` | hand the terminal to the note command so it can open an editor — with `examples/quine-note.sh` that is `quine new -e`, which opens the note itself, front matter and all, exactly as `n -e` does |
| `esc` | abandon it |

mdt runs the command given by `--note-command` (or `MDT_NOTE_COMMAND`). A line the command
writes to `$MDT_NOTE_RESULT` goes in the status bar; printing it works too, but only for
`Ctrl+d` — with the terminal handed over, anything printed is about to be drawn over.

mdt itself knows nothing about where notes go. The command gets what mdt knows, in its
environment:

| Variable | What it is |
|---|---|
| `MDT_NOTE_COMMENT` | What you typed into the box |
| `MDT_NOTE_SELECTION` | The text you dragged over, if any |
| `MDT_NOTE_REF` | The page's own id, where the page says what it is (see below) |
| `MDT_NOTE_FILE` | The file being read; empty when it came down a pipe |
| `MDT_NOTE_LINE` | The line that was right-clicked |
| `MDT_NOTE_EDIT` | `1` when mdt has handed the terminal over (`Ctrl+e`), so the command may open an editor |
| `MDT_NOTE_RESULT` | A file to write one line into, for the status bar |

`MDT_NOTE_REF` is read from the metadata line a [quine](https://github.com/indeterminacy/homunculus)
page carries under its title — `` `essay` · 2025-09-21 · `room0` `` — so it works for a page
piped in from `quine read`, which has no file of its own. A page without that line leaves it
empty, and the note has nothing to attach to.

`examples/quine-note.sh` is a working command for quine: the selected passage opens the note
and the comment follows it, since `quine new` takes a note's title from the start of its body;
then the note is linked back to the page with `informed-by`. With
`MDT_NOTE_EDIT` set it opens the new note in `$VISUAL`/`$EDITOR` — the real file, front
matter and all, the same thing `n -e` gives.

## Built With

- [ratatui](https://github.com/ratatui/ratatui) -- terminal UI framework
- [crossterm](https://github.com/crossterm-rs/crossterm) -- cross-platform terminal manipulation
- [pulldown-cmark](https://github.com/pulldown-cmark/pulldown-cmark) -- CommonMark parser (with SIMD)
- [syntect](https://github.com/trishume/syntect) -- syntax highlighting
- [tui-tree-widget](https://github.com/EdJoPaTo/tui-rs-tree-widget) -- tree view widget for ratatui
- [ratatui-textarea](https://github.com/rhysd/tui-textarea) -- text editor widget with vim keybindings
- [terminal-colorsaurus](https://github.com/bash/terminal-colorsaurus) -- terminal background color detection
- [clap](https://github.com/clap-rs/clap) -- command-line argument parsing
- [fs2](https://github.com/danburkert/fs2-rs) -- advisory file locking
- [fuzzy-matcher](https://github.com/lotabout/fuzzy-matcher) -- fuzzy string matching for file finder
- [notify](https://github.com/notify-rs/notify) -- cross-platform file system notifications

## License

MIT. See [LICENSE](LICENSE).
