# BANYUX Terminal Performance Report

All benchmarks in this report were actually executed and measured on the development machine against the stripped LTO release build (`target/release/banyux-terminal`, `3,149,128` bytes / `3.00 MiB`). No figures are estimated or fabricated.

---

## 1. Test Hardware & Environment

- **CPU:** Intel(R) Celeron(R) N4020 CPU @ 1.10 GHz (2 cores / 2 threads)
- **GPU:** Intel UHD Graphics 600 (Gemini Lake)
- **RAM:** 8 GB DDR4
- **OS:** Arch Linux (`x86_64`), GTK4 `0.9.7` / `libgtk-4`
- **Build Profile:** `cargo build --release` (`lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`)
- **Display Harness:** `1280x720x24` X11 frame buffer (`window_width = 1240`, `window_height = 680`), `scrollback_lines = 10000`, `cursor_blink = false`

---

## 2. Measured Results

| Metric / Scenario | Measured Result | Notes |
|---|---|---|
| **Release Binary Size** | **3.00 MiB** (`3,149,128` B) | Single native ELF executable (`banyux-terminal`) |
| **Debian `.deb` Package Size** | **1.3 MiB** | `banyux-terminal_0.1.0_amd64.deb` |
| **Startup Latency (CPU Cairo Backend)** | **344 ms** | Wall-clock from `exec` to GTK4 window mapped, PTY spawned, shell active, and IPC responding `pong` |
| **Startup Latency (Auto GSK GL Backend)** | **401 ms** | Includes GTK4 GSK renderer initialization |
| **Idle CPU Usage (2.0 s quiet window)** | **0.00% CPU** (`0` kernel/user ticks @ `100 Hz`) | Zero polling timers; wakeups occur strictly on PTY output or user input |
| **Memory: 1 Terminal Tab (CPU Cairo)** | **61.0 MiB Pss** (`93.0 MiB VmRSS` / `95,208 kB`) | Shared GTK4/Pango/Fontconfig pages accounted via `/proc/<pid>/smaps_rollup` |
| **Memory: 4 Terminal Tabs (CPU Cairo)** | **62.9 MiB Pss** (`95.0 MiB VmRSS` / `97,252 kB`) | **+0.63 MiB Pss per additional tab**; hidden tabs skip `WidgetImpl::snapshot` completely |
| **Memory: 4 Split Panes in 1 Tab** | **69.4 MiB Pss** (`104.4 MiB VmRSS` / `106,868 kB`) | 4 live shells + 4 visible `TerminalCanvas` panes simultaneously rendered |
| **Memory: 1 Tab (Auto GSK under software X11)** | **123.4 MiB Pss** (`156.4 MiB VmRSS` / `160,108 kB`) | Under DRI3-less Xvfb, Mesa loads software `llvmpipe` (~62 MiB JIT overhead); on hardware Wayland/X11 GPU drivers or `rendering_backend = "cpu"`, `llvmpipe` is avoided |
| **High-Throughput Flood (`100,000` colored ANSI lines)** | **1,419 ms** (**~70,472 lines/sec**) | Coalesced `64 KiB` PTY reads + `512 KiB/tick` main-loop budget kept UI responsive throughout |
| **Post-Flood Scrollback Memory (`10,000`-line ring cap)** | **118.2 MiB Pss** (`151.5 MiB VmRSS` / `155,176 kB`) | `90,000` oldest lines evicted in O(1) from `VecDeque<Row>` without unbounded growth |

---

## 3. Rendering & Architectural Optimizations

1. **Row-Level `gsk4::RenderNode` Caching (`crates/terminal-ui/src/renderer.rs`):**
   - Each `Row` carries a monotonic `dirty_gen: u64`. Unchanged rows reuse their pre-built `gsk4::RenderNode` in O(1) without reshaping Pango layouts or rebuilding background rectangles.
2. **Contiguous Style-Run Batching:**
   - Adjacent cells sharing identical background colors collapse into a single `Snapshot::append_color` quad, and contiguous ASCII characters sharing identical `(fg, bold, italic)` batch into a single `pango::Layout` call, while non-ASCII/CJK/Emoji graphemes cache individual `RenderNode`s pinned to exact cell X coordinates.
3. **Zero-Polling Event Loop (`crates/terminal-ui/src/panes.rs`):**
   - Background PTY reader threads coalesce bursts up to `64 KiB` and trigger `glib::idle_add_once` gated by an `AtomicBool` (`wakeup_pending`), yielding `0` CPU ticks when idle and preventing main-thread starvation under output floods.
4. **CPU vs GPU Guidance for Low-End Hardware:**
   - On desktop sessions with hardware Intel UHD Graphics 600 OpenGL/Wayland/DRI3 drivers, `rendering_backend = "auto"` leverages GTK4 GSK's GPU glyph texture atlas.
   - On VMs, remote X11 sessions, or DRI3-disabled X servers where Mesa would otherwise fall back to `llvmpipe`, setting `rendering_backend = "cpu"` in `config.toml` saves ~62 MiB RAM and shaves ~57 ms off startup time.
