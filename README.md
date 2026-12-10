# BANYUX Terminal

**BANYUX Terminal** (`banyux-terminal`, Desktop ID `org.banyux.Terminal`) is a fast, native Linux terminal emulator built in **Rust** and **GTK4** for **BANYUX OS**, Ubuntu 24.04+, Arch Linux, and compatible Linux distributions.

Inspired by Kitty's keyboard-centric workflow, responsive PTY decoupling, tabs, split panes, and bounded ring-buffer scrollback, BANYUX Terminal features an original BANYUX Dark Slate + Cobalt/Cyan visual identity and a modular Rust architecture designed to stay fast even on low-end hardware (Intel Celeron N4020, 8 GB RAM, Intel UHD Graphics 600).

---

## Features

- **Real POSIX PTY & Shell Lifecycle (`terminal-pty`):**
  - Runs Bash, Zsh, POSIX `sh`, Fish, or direct executables (`-e <prog> [args...]`) with zero shell string concatenation.
  - Proper `setsid()`, `TIOCSCTTY`, `TIOCSWINSZ` dynamic resize, `IUTF8` line discipline, `Ctrl+C` (`SIGINT`) foreground signal delivery, `/proc` + `OSC 7` live working directory detection, and clean `SIGHUP`/`waitpid` reaping with zero zombie processes.
  - Dedicated background reader/writer threads coalescing high-throughput bursts with event-driven `glib::idle_add_once` wakeups (`0.0%` CPU when idle).
- **Modern VT / ANSI Emulation (`terminal-core`):**
  - 16-color ANSI, 256-color xterm cube/grayscale, and 24-bit TrueColor RGB.
  - Bold, dim, italic, single/double/curly underline, reverse video, strikethrough, hidden text, and cursor shapes (`block`, `beam`, `underline`).
  - Alternate screen buffer (`?1049h`/`?1049l`, `?47`, `?1047`), `DECSTBM` scroll regions, `DECCKM` application cursor keys, `?2004` sanitized bracketed paste, `?1000`/`?1002`/`?1003`/`?1006` SGR mouse reporting for Neovim/Tmux/Htop, `OSC 0/2` titles, `OSC 7` CWD, `OSC 8` hyperlinks, guarded `OSC 52` clipboard, and bounded direct (`t=d`) Kitty Graphics (`APC G`) inline PNG/RGB/RGBA images.
  - Unicode UTF-8 streaming decode with `unicode-width` wide CJK/Emoji continuation cells and zero-width combining marks.
- **Batched GPU/CPU Rendering (`terminal-ui`):**
  - Custom GTK4 `TerminalCanvas` widget (`WidgetImpl::snapshot`) batching contiguous style runs and caching compiled `gsk4::RenderNode` objects per row.
  - Uses GTK4 GSK GPU glyph texture atlases when available and falls back seamlessly to CPU Cairo rendering (`rendering_backend = "cpu"` or `GSK_RENDERER=cairo`).
- **Tabs, Recursive Split Panes & Productivity:**
  - Multi-tab bar with live CWD/process/exit indicators, tab rename, reorder left/right, session duplication, and foreground-process close confirmation.
  - Horizontal and vertical split panes inside any tab with independent PTYs, scrollback, and working directories.
  - Non-blocking scrollback search (`Ctrl+Shift+F`, substring + bounded regex + case toggle).
  - Fuzzy **Command Palette** (`Ctrl+Shift+P`), **Safe Multiline Paste Confirmation Dialog**, `Ctrl+Click` URL/hyperlink opening, 5 built-in BANYUX themes (`BANYUX Dark`, `BANYUX Graphite`, `BANYUX Blue`, `BANYUX Cyan`, `BANYUX Light`) + custom TOML palette, named session profiles, native GTK4 Settings dialog, and opt-in `0600` `SO_PEERCRED`-verified local Unix socket IPC (`banyux-terminal msg ...`).

---

## Build Requirements

- Rust `1.78+` (`cargo`, `rustc`)
- GTK4 `4.10+` development headers (`gtk4` on Arch Linux; `libgtk-4-dev` on Ubuntu 24.04+ / Debian)
- `pkg-config`, `gcc`/`clang`, standard POSIX `libc`

### Development & Release Build

```bash
# Check formatting and lints
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings

# Run automated unit, PTY, CLI compatibility, and headless GTK4 UI tests
cargo test --workspace

# Build optimized release binary
cargo build --release -p banyux-terminal
```

The compiled binary is generated at `target/release/banyux-terminal`.

---

## Installation & Uninstallation

### Local User Install (`~/.local`)

```bash
./scripts/install.sh
```

Installs:
- `~/.local/bin/banyux-terminal`
- `~/.local/share/applications/org.banyux.Terminal.desktop`
- `~/.local/share/icons/hicolor/scalable/apps/org.banyux.Terminal.svg`

To install system-wide (for example `/usr/local`), pass `PREFIX=/usr/local sudo -E ./scripts/install.sh`.

### Uninstall

```bash
./scripts/uninstall.sh
```

User configuration in `~/.config/banyux-terminal/` is preserved on uninstall.

### Linux Distribution Packages

- **Ubuntu 24.04+ / BANYUX OS (`.deb`):**
  ```bash
  ./scripts/build-deb.sh
  sudo apt install ./target/debian/banyux-terminal_0.1.1_amd64.deb
  ```
- **Arch Linux (`PKGBUILD`):**
  ```bash
  cd packaging/arch
  makepkg -si
  ```

---

## System Info (`banyux-fetch`)

New windows open with the BANYUX logo next to your OS, kernel, uptime, packages, shell, desktop,
CPU, GPU, memory and disk details. It is drawn by the terminal itself (never typed into your shell)
and uses no external tool such as `fastfetch`/`neofetch`.

```bash
banyux-fetch              # same as: banyux-terminal fetch
banyux-fetch --no-logo    # information only
banyux-fetch --plain      # no colors (automatic when piped or NO_COLOR is set)
```

Turn the startup banner off with `show_system_info = false` in `~/.config/banyux-terminal/config.toml`
or in Settings -> Tabs & Splits -> Startup Banner. The logo art is generated from
`resources/branding/banyux-logo.png` by `scripts/gen-logo-art.py`.

## Default Keyboard Shortcuts

All bindings can be customized in `~/.config/banyux-terminal/config.toml` under `[shortcuts]`. Single-Ctrl shortcuts (`Ctrl+C`, `Ctrl+D`, `Ctrl+Z`, `Ctrl+R`, `Ctrl+V`, `Ctrl+B`) pass straight through to terminal programs.

| Shortcut | Action |
|---|---|
| `Ctrl+Shift+T` | New Tab |
| `Ctrl+Shift+W` | Close Active Tab |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Next / Previous Tab |
| `Ctrl+Shift+Enter` | Split Terminal Vertically (Left / Right) |
| `Ctrl+Shift+O` | Split Terminal Horizontally (Top / Bottom) |
| `Ctrl+Shift+X` | Close Active Split Pane |
| `Ctrl+Shift+Right` | Focus Next Split Pane |
| `Ctrl+Shift+C` / `Ctrl+Shift+V` | Copy Selection / Paste Clipboard |
| `Ctrl+Shift+F` | Search Scrollback |
| `Ctrl+Shift+P` | Open Command Palette |
| `Ctrl+Plus` / `Ctrl+Minus` / `Ctrl+0` | Zoom In / Zoom Out / Reset Font Size |
| `Ctrl+Shift+N` | New Terminal Window |
| `Ctrl+Shift+B` | Toggle Profiles & Themes Sidebar |
| `Ctrl+Shift+K` | Clear Scrollback Buffer |
| `Ctrl+Shift+R` | Reload `config.toml` |
| `Shift+PageUp` / `Shift+PageDown` | Scroll Viewport Page Up / Down |
| `Shift+Home` / `Shift+End` | Scroll Viewport to Top / Bottom |
| `F11` | Toggle Fullscreen |

---

## Documentation

- [Kitty Reference Analysis](docs/KITTY_REFERENCE_ANALYSIS.md)
- [System Architecture](docs/ARCHITECTURE.md)
- [Configuration Guide](docs/CONFIGURATION.md)
- [Security Model](docs/SECURITY.md)
- [Performance Report](docs/PERFORMANCE.md)
- [CLI & TUI Compatibility Report](docs/COMPATIBILITY.md)
- [Release Checklist](docs/RELEASE_CHECKLIST.md)

---

## License

Original application code is licensed under `GPL-3.0-or-later`. See [LICENSE](LICENSE).
