# Kitty Reference Repository Analysis

This document records the Stage 0 architectural audit of the supplied Kitty reference codebase (`kitty-master.zip`, GPL-3.0) and defines how its engineering ideas inform **BANYUX Terminal** (`org.banyux.Terminal`).

Kitty is not copied or translated line-by-line into Rust. Instead, we study its process lifecycle, terminal state model, ring-buffer scrollback, input/output decoupling, and remote-control security model, then build a clean native Rust + GTK4 implementation tailored for Linux and low-end hardware (Intel Celeron N4020, 8 GB RAM, Intel UHD Graphics 600).

---

## 1. Useful Architectural Ideas in Kitty

### 1.1 Dedicated I/O Thread and Input Batching (`kitty/child-monitor.c`, `kitty/vt-parser.h`)
- Kitty decouples PTY `read()` operations from UI rendering frames using an I/O thread (`io_loop_data` in `child-monitor.c`) and an atomic wakeup latch (`input_wakeup_pending`).
- When a child process emits a burst of output (such as `cat` or `find /`), the I/O loop reads chunks into a bounded write buffer and wakes the main loop at most once per pending parse pass rather than triggering one UI redraw per `read()` call.
- **Adoption in BANYUX Terminal:** `terminal-pty` runs a dedicated non-blocking reader thread per PTY master FD that coalesces available bytes (up to 64 KiB per batch) before notifying the UI loop via an atomic wakeup flag, ensuring `100,000+` lines of output never freeze the GTK4 event loop and coalesce into frame-paced redraws.

### 1.2 Async-Signal-Safe Child Spawning (`kitty/child.c`)
- Between `fork()` and `execvp()`, Kitty executes strictly async-signal-safe POSIX calls: resets signal handlers (`SIGPIPE`, `SIGXFSZ`) and `sigprocmask`, calls `setsid()`, opens the slave TTY and assigns it as the controlling terminal via `ioctl(tfd, TIOCSCTTY, 0)`, duplicates `STDIN`/`STDOUT`/`STDERR`, marks extra inherited file descriptors `FD_CLOEXEC`, and invokes `execvp(exe, argv)` directly without passing commands through `/bin/sh -c`.
- **Adoption in BANYUX Terminal:** `terminal-pty` implements this exact POSIX lifecycle (`posix_openpt` + `grantpt` + `unlockpt` + `ptsname_r`, `fork`, signal reset, `setsid`, `TIOCSCTTY`, `TIOCSWINSZ`, `FD_CLOEXEC` sweep above FD 2, direct `execvp`) so `Ctrl+C` (`SIGINT`), job control, Tmux, and Neovim work reliably with zero shell-injection surface and zero leaked GTK file descriptors.

### 1.3 Compact Cell Attributes and Dual Screen Buffers (`kitty/data-types.h`, `kitty/screen.h`, `kitty/line-buf.h`)
- Kitty packs SGR cell flags (`bold`, `italic`, `reverse`, `strike`, `dim`, `blink`, `decoration`) into a 32-bit bitfield (`CellAttrs`) alongside foreground, background, and decoration colors (`CellStyle`), and maintains separate primary and alternate `LineBuf` instances so full-screen TUI applications (`nvim`, `htop`, `tmux`) never overwrite primary shell scrollback.
- **Adoption in BANYUX Terminal:** `terminal-core` uses bitflag-packed `CellAttrs`, compact `Color` representations (`Default`, `Indexed(u8)`, `Rgb(u8, u8, u8)`), wide-character spacer flags (`WideLead` / `WideSpacer`), optional hyperlink IDs (`OSC 8`), and distinct primary vs alternate screen grids with full cursor/mode savepoints (`DECSC` / `DECRC` and `?1049h` / `?1049l`).

### 1.4 Bounded Ring-Buffer Scrollback (`kitty/history.h`)
- Kitty's `HistoryBuf` stores evicted top lines from the primary screen (never the alternate screen) in a bounded ring buffer (`start_of_data`, `count`, `num_pushed`), giving each retained line a monotonic absolute index so selection and viewport offsets remain stable until eviction.
- **Adoption in BANYUX Terminal:** `ScrollbackBuffer` uses a bounded `VecDeque<Row>` ring buffer keyed by monotonic `total_pushed` line numbers, configurable capacity (default `10,000` lines, hard-capped to prevent OOM), O(1) push/eviction, and zero history pushes while in alternate-screen mode.

### 1.5 Row/Run Dirty Tracking and Glyph Caching (`kitty/line-buf.h`, `kitty/text-cache.h`)
- Kitty avoids reshaping and re-uploading unchanged cells every frame by tracking dirty lines and caching shaped runs.
- **Adoption in BANYUX Terminal:** Every `Row` in `terminal-core` carries a monotonic `dirty_gen: u64` bumped on mutation. Our custom GTK4 `TerminalCanvas` (`WidgetImpl::snapshot`) batches contiguous cells with matching style into single background rectangles and Pango glyph runs, and caches the compiled `gsk4::RenderNode` per visible row. Unchanged rows reuse their `gsk4::RenderNode` in O(1), hidden tabs perform zero snapshots, and idle terminals consume 0% CPU.

---

## 2. Features Implemented in BANYUX Terminal

From Kitty's feature set and the BANYUX Terminal specification, we implement:
1. **Complete VT/ANSI Emulation Core:** C0 controls, UTF-8 streaming decode, `unicode-width` CJK/Emoji wide characters and combining marks, CSI cursor movement, erase/insert/delete lines & chars, `DECSTBM` scroll regions, 16-color ANSI, 256-color indexed, 24-bit TrueColor, SGR styles, `DSR` (`5n`/`6n`) & `DA1` responses, `DECSET` modes (`?1` app cursor, `?6` origin, `?7` autowrap, `?12`/`?25` cursor blink/visibility, `?47`/`?1047`/`?1048`/`?1049` alternate screen, `?1000`/`?1002`/`?1003`/`?1006` SGR mouse reporting, `?1004` focus reporting, `?2004` bracketed paste), `OSC 0/1/2` window title, `OSC 7` working directory, `OSC 8` hyperlinks, and guarded `OSC 52` clipboard write.
2. **Tabs & Recursive Split Panes:** Multi-tab bar with live CWD/title/exit badges, rename, reorder, duplicate session, active-foreground-process close confirmation (`tcgetpgrp`), plus horizontal and vertical split panes (`PaneTree`) inside every tab with focus indicators and keyboard focus switching.
3. **Productivity Workflow:** Non-blocking scrollback search (`Ctrl+Shift+F`, substring + bounded regex + case toggle), mouse drag/word/line selection across scrollback + screen, `Ctrl+Click` URL and `OSC 8` hyperlink opening, multiline paste safety confirmation dialog, fuzzy Command Palette (`Ctrl+Shift+P`), font zoom (`Ctrl++` / `Ctrl+-` / `Ctrl+0`), 5 built-in BANYUX color themes + custom TOML theme, named session profiles, and native GTK4 Settings UI.
4. **Kitty-Inspired Advanced Capabilities:**
   - Bounded inline **Kitty Graphics Protocol (`APC G`)** subset (`a=T`, `a=q`, `a=d`, direct `t=d` base64 PNG/RGBA/RGB transmission with chunking `m=1`/`m=0`) rendered via `gdk::Texture` + `gtk4::Snapshot::append_texture`, documented explicitly as a tested direct-transmission subset rather than full shared-memory or animation parity.
   - Opt-in **Authenticated Unix Socket IPC** (`banyux-terminal msg ...`) restricted to `0600` `$XDG_RUNTIME_DIR/banyux-terminal/control.sock` with Linux `SO_PEERCRED` UID verification.

---

## 3. Kitty Implementation Details Avoided or Replaced

| Kitty Implementation Detail | Why Avoided in BANYUX Terminal | BANYUX Terminal Replacement |
|---|---|---|
| **Hybrid Python 3 + CPython C-extension runtime (`PyObject_HEAD` on `Screen`, `LineBuf`, `HistoryBuf`, `Parser`)** | Embeds the entire Python interpreter (~25-35 MB baseline overhead), global interpreter lock (GIL) marshaling, and custom refcount macros. | 100% safe, native Rust structs (`Terminal`, `ScreenGrid`, `ScrollbackBuffer`, `VtParser`) with zero interpreter overhead and compile-time ownership safety. |
| **Custom forked GLFW windowing + raw OpenGL 3.3 shader pipeline (`glfw-wrapper.h`, `shaders.c`, `decorations.c`)** | Conflicts with native GTK4 widgets, requires maintaining custom Wayland/X11/IME/clipboard windowing code, and fails on environments without OpenGL 3.3 drivers. | Native **GTK4 `WidgetImpl::snapshot` (`gtk4::Snapshot` + `gsk4::RenderNode` row cache)**: uses GTK4 GSK GPU glyph texture atlases on OpenGL/Vulkan and falls back automatically to CPU Cairo rendering on older drivers or headless X11/Xvfb. |
| **Custom `.conf` DSL & Python `runpy` dynamic checker hooks (`is_cmd_allowed_loader` executing Python files)** | Arbitrary script loading inside config/RC checks increases attack surface and complexity. | Structured **TOML** (`~/.config/banyux-terminal/config.toml`) parsed via `serde` + `toml` with strict validation, safe defaults on malformed values, and zero code execution from config files. |
| **Go-based external `kitten` binary (`execlp(kitten_exe, ...)` in `child.c`)** | Requires shipping a second language toolchain (Go) and helper binary for basic features. | Single self-contained Rust binary (`banyux-terminal`) handling terminal UI and `banyux-terminal msg` CLI IPC subcommands. |

---

## 4. Kitty Features Dependent on Kitty's Specific Architecture

- **Custom GLSL Background/Cell/Cursor Trail Shaders (`cursor_trail.c`, `shaders.c`):** Directly tied to Kitty's raw OpenGL uniform buffers. Not ported; BANYUX Terminal prioritizes crisp, low-overhead native desktop rendering without GPU-draining shader effects on Celeron N4020 hardware.
- **Python Kittens Ecosystem (`kittens/`):** Built around Kitty's internal Python `Boss` API (`boss.py`). Replaced in BANYUX Terminal by built-in native GTK4 features (scrollback search bar, Command Palette, Settings dialog) and JSON-over-Unix-socket IPC (`banyux-terminal msg`).
- **Sub-pixel Smooth Scroll Regions (`SmoothScrollRegion` in `screen.h`, mode `5522`/`5523`):** Experimental Kitty-private protocols requiring off-grid cell strips in custom shaders; omitted in favor of standard VT scroll regions (`DECSTBM`) and smooth GTK4 scrollback viewport navigation.

---

## 5. Features Implemented Independently in Rust

- Streaming UTF-8 + VT/CSI/OSC/DCS/APC state machine (`crates/terminal-core/src/parser.rs`) with zero `unsafe` code.
- Screen grid, wide-character continuation cells, scroll regions, alternate screen, selection extraction, and scrollback search (`crates/terminal-core/src/screen.rs`, `scrollback.rs`, `search.rs`).
- Keyboard keysym/modifier VT encoder (`crates/terminal-core/src/keyboard.rs`) and SGR 1006 mouse encoder (`crates/terminal-core/src/mouse.rs`).
- TOML config loader/saver with fault-tolerant key fallback, 5 BANYUX themes, and session profile manager (`crates/terminal-core/src/config.rs`, `theme.rs`).
- Linux PTY manager, foreground process group inspector, `/proc` CWD reader, and `SO_PEERCRED` Unix socket IPC (`crates/terminal-pty`).
- Batched GSK/Cairo row-cached `TerminalCanvas`, recursive `PaneTree` splits, multi-tab session controller, multiline paste guard, Command Palette, and GTK4 Settings UI (`crates/terminal-ui`).

---

## 6. Areas Requiring Careful Compatibility Testing

1. **Signal & Controlling TTY Semantics:** Ensuring `Ctrl+C` delivers `SIGINT` to the foreground process group (not the shell or emulator), `Ctrl+D` delivers `EOF`, and closing a tab/pane sends `SIGHUP` and reaps the child PID cleanly without zombie processes.
2. **Alternate Screen & `TIOCSWINSZ` Resize Propagation:** Full-screen apps (`nvim`, `nano`, `tmux`, `htop`) rely on immediate `SIGWINCH` via `ioctl(master_fd, TIOCSWINSZ, ...)` plus `?1049h`/`?1049l` cursor restoration and `DECCKM` (`?1`) application cursor keys.
3. **Unicode Display Widths:** CJK ideographs, Nerd Font private-use glyphs, Emoji, and zero-width combining accents must align cleanly to the monospace cell grid without shifting subsequent columns.
4. **Shortcut Pass-Through:** Terminal shortcuts must use `Ctrl+Shift+*` (plus `Ctrl+Tab` / `Ctrl+Plus` / `Ctrl+Minus` / `Ctrl+0`) so `Ctrl+C`, `Ctrl+V` (visual block in Neovim), `Ctrl+R` (reverse-i-search in Bash/Zsh), `Ctrl+W`, `Ctrl+A`, `Ctrl+E`, and `Ctrl+B` (Tmux prefix) always reach the running terminal program directly.
5. **Untrusted Escape Sequences:** Malformed CSI parameters, oversized OSC/APC payloads, and embedded `\x1b[201~` inside bracketed pastes must be bounded and sanitized so terminal output cannot crash the parser, exhaust RAM, or smuggle commands.

---

## 7. Relevant vs Unrelated Parts of the Kitty Repository

- **Relevant to Core Terminal Emulation (Studied):**
  - `kitty/vt-parser.h`, `kitty/vt-parser.c`, `kitty/control-codes.h` (escape sequence parsing & C0 handling)
  - `kitty/data-types.h`, `kitty/screen.h`, `kitty/screen.c`, `kitty/line.h`, `kitty/line-buf.h`, `kitty/history.h`, `kitty/history.c` (cell representation, modes, selection, scrollback ring buffer)
  - `kitty/child.c`, `kitty/child-monitor.c`, `kitty/resize.c` (POSIX PTY spawn, `TIOCSCTTY`, `TIOCSWINSZ`, batched I/O monitoring)
  - `kitty/tabs.py`, `kitty/session.py`, `kitty/remote_control.py`, `kitty/graphics.h` (tab/pane lifecycle, sessions, IPC security, inline graphics header)
- **Unrelated / Excluded from BANYUX Terminal:**
  - `kitty/cocoa_window.m`, `kitty/core_text.m` (macOS Cocoa / CoreText backends)
  - `glfw/` (bundled custom GLFW windowing fork)
  - `kittens/` & Go CLI subcommands (cloud/SSH transfer kittens, diff viewer, desktop notifications daemon)
  - `kitty/cursor_trail.c`, `kitty/animation.c` (decorative shader animations)
