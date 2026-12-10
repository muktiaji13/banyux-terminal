# BANYUX Terminal Architecture

## 1. Design Goals

**BANYUX Terminal** (`banyux-terminal`, Desktop ID `org.banyux.Terminal`) is a native Linux terminal emulator written in Rust with GTK4. Its architecture enforces hard compile-time boundaries between:

1. **Terminal Emulation & Configuration (`crates/terminal-core`)** - pure Rust, zero GTK or PTY syscall coupling, deterministic and fast to unit-test.
2. **Linux PTY, Shell Lifecycle & Authenticated IPC (`crates/terminal-pty`)** - POSIX pseudo-terminal management, async non-blocking I/O threads, foreground process inspection, and `SO_PEERCRED`-verified local Unix socket control.
3. **Custom Batched Renderer & BANYUX GTK4 Desktop UI (`crates/terminal-ui`)** - custom `TerminalCanvas` widget with `gsk4::RenderNode` row caching (GPU GSK + seamless CPU Cairo fallback), tabs, recursive split panes, scrollback search, Command Palette, multiline paste guard, and native GTK4 Settings.
4. **CLI Entrypoint (`apps/banyux-terminal`)** - root execution guard, CLI launch flags, `msg` IPC client, and `gtk4::Application` bootstrap.

---

## 2. Workspace and Module Map

```text
banyux-terminal/
├── Cargo.toml
├── apps/
│   └── banyux-terminal/
│       └── src/main.rs           # CLI parser, root guard, IPC client, GTK4 startup
├── crates/
│   ├── terminal-core/            # Pure Rust terminal engine (zero UI dependency)
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── cell.rs           # Cell, CellAttrs bitflags, Color (Default/Indexed/Rgb), CellWidth
│   │       ├── scrollback.rs     # Bounded ring-buffer scrollback (VecDeque<Row>)
│   │       ├── screen.rs         # Primary/Alt grids, cursor, scroll regions, modes, selection, APC G images
│   │       ├── parser.rs         # Streaming UTF-8 + VT/CSI/OSC/DCS/APC state machine
│   │       ├── keyboard.rs       # Keysym + modifiers -> VT bytes & sanitized bracketed paste
│   │       ├── mouse.rs          # SGR 1006 / normal mouse reporting encoder
│   │       ├── search.rs         # Substring & bounded-regex scrollback search engine
│   │       ├── theme.rs          # BANYUX Dark, Graphite, Blue, Cyan, Light + custom palette resolver
│   │       ├── config.rs         # Fault-tolerant TOML config, shortcuts, and named session profiles
│   │       └── session.rs        # Safe tab/split layout serialization (CWD & layout only, no auto-exec)
│   ├── terminal-pty/             # Linux POSIX PTY, shell discovery, & Unix socket IPC
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── shell.rs          # User shell discovery ($SHELL, getpwuid, fallbacks) & direct argv builder
│   │       ├── pty.rs            # posix_openpt, fork/setsid/TIOCSCTTY, TIOCSWINSZ, I/O threads, PID reaping
│   │       └── ipc.rs            # 0600 Unix socket IPC with SO_PEERCRED UID check
│   └── terminal-ui/              # GTK4 UI, custom renderer, tabs, split panes, settings
│       └── src/
│           ├── lib.rs
│           ├── font.rs           # Monospace font metrics, zoom scaling, cell geometry
│           ├── renderer.rs       # Custom TerminalCanvas widget, style-run batching, GskRenderNode row cache
│           ├── clipboard.rs      # GTK4 clipboard integration, URL scanner, multiline paste safety analysis
│           ├── panes.rs          # Recursive horizontal/vertical split-pane tree (PaneTree)
│           ├── tabs.rs           # Multi-tab controller, CWD/exit badges, rename, reorder, close guard
│           ├── search_bar.rs     # Scrollback search overlay bar
│           ├── palette.rs        # Fuzzy Command Palette modal (Ctrl+Shift+P)
│           ├── settings.rs       # Native GTK4 Settings dialog with live TOML persistence
│           ├── style.rs          # BANYUX Dark Slate + Cobalt/Cyan CSS design tokens
│           └── window.rs         # Main ApplicationWindow with anchored Rc<WindowState> lifecycle
├── docs/
│   ├── KITTY_REFERENCE_ANALYSIS.md
│   ├── ARCHITECTURE.md
│   ├── CONFIGURATION.md
│   ├── SECURITY.md
│   ├── PERFORMANCE.md
│   ├── COMPATIBILITY.md
│   └── RELEASE_CHECKLIST.md
├── resources/
│   ├── org.banyux.Terminal.desktop
│   └── icons/hicolor/...
├── scripts/
│   ├── install.sh
│   ├── uninstall.sh
│   └── build-deb.sh
└── packaging/
    └── arch/PKGBUILD
```

---

## 3. Data Flow and Threading Model

```text
[Child Shell / CLI App]
       │  ▲
  slave│  │PTY (TIOCSWINSZ, TIOCSCTTY, SIGINT/SIGHUP)
       ▼  │
[PTY Master FD]
   │         ▲
   │read()   │write() (non-blocking writer channel)
   ▼         │
[Reader Thread: coalesces up to 64 KiB bursts]
   │
   │ mpsc::channel + AtomicBool wakeup_pending (at most 1 pending glib wakeup per frame)
   ▼
[GTK4 Main Thread: drains coalesced byte batches -> VtParser -> TerminalScreen]
   │  - Updates dirty_gen on mutated rows only
   │  - Sends immediate DSR/DA replies back through writer channel
   │  - Calls canvas.queue_draw() only if visible tab/pane mutated
   ▼
[TerminalCanvas::snapshot (GTK4 GSK GPU glyph atlas / Cairo CPU fallback)]
   - Reuses cached gsk4::RenderNode for unchanged rows (O(1))
   - Batches contiguous same-style cells into single quad + Pango glyph run
```

### Key Non-Blocking Guarantees
- **Zero UI Blocking on PTY Floods:** The GTK4 main loop budgets each drain tick (up to `512 KiB` per tick, immediately rescheduling on remaining chunks) so input events, window resizing, tab switching, and `Ctrl+C` remain instantaneous even while `yes` or `seq 1 1000000` runs at full speed.
- **Zero Idle Polling:** When no child writes to a PTY and cursor blink is disabled (or unfocused), zero timers or background polls fire (`0.0%` idle CPU).
- **Hidden Tab Zero-Cost:** Inactive tabs still drain PTY output on demand (or keep state updated) without invoking `WidgetImpl::snapshot`, Pango shaping, or GPU node construction until the tab becomes visible.
