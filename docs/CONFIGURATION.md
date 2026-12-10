# BANYUX Terminal Configuration Guide

BANYUX Terminal reads its configuration from an XDG-compliant TOML file:

`~/.config/banyux-terminal/config.toml` (or `$XDG_CONFIG_HOME/banyux-terminal/config.toml`).

You can validate any configuration file without opening a GUI window by running:

```bash
banyux-terminal --check-config
banyux-terminal --check-config /path/to/custom.toml
```

If `config.toml` contains a syntax error or out-of-range setting, BANYUX Terminal never crashes: it recovers valid lines, clamps numeric fields into safe bounds, displays a non-intrusive warning indicator in the status bar, and falls back to safe defaults.

---

## 1. Core Keys

| Key | Type | Default | Description |
|---|---|---|---|
| `font_family` | String | `"Monospace"` | Monospace font family rendered via Pango |
| `font_size` | Float | `11.0` | Font size in points (`6.0` to `36.0`) |
| `line_spacing` | Float | `1.05` | Line height multiplier (`0.90` to `1.80`) |
| `bold_is_bright` | Bool | `true` | Maps bold ANSI colors `0..7` to bright `8..15` |
| `theme` | String | `"BANYUX Dark"` | `"BANYUX Dark"`, `"BANYUX Graphite"`, `"BANYUX Blue"`, `"BANYUX Cyan"`, `"BANYUX Light"`, or `"Custom"` |
| `background_opacity` | Float | `1.0` | Terminal canvas opacity (`0.40` to `1.00`) |
| `shell` | String | `""` | Custom shell binary; empty auto-detects `$SHELL` / `/etc/passwd` |
| `working_directory` | String | `""` | Startup working directory; empty defaults to `$HOME` |
| `scrollback_lines` | Integer | `10000` | Bounded ring-buffer capacity (`0` to `100000` lines) |
| `cursor_shape` | String | `"block"` | `"block"`, `"beam"`, or `"underline"` |
| `cursor_blink` | Bool | `false` | Enables cursor blink timer when focused (`false` yields `0%` idle CPU) |
| `window_width` | Integer | `1040` | Initial window width in pixels (`1280x720` friendly) |
| `window_height` | Integer | `660` | Initial window height in pixels |
| `show_toolbar` | Bool | `false` | Shows optional quick-action toolbar below header |
| `show_sidebar` | Bool | `false` | Opens Profiles & Themes sidebar on startup |
| `tab_bar_always_visible` | Bool | `true` | Keeps tab bar visible even with 1 tab |
| `confirm_close_running_process` | Bool | `true` | Prompts before closing a tab/pane with an active foreground job |
| `restore_session_layout` | Bool | `false` | Saves and restores tab/split layout & CWDs on restart |
| `show_system_info` | Bool | `true` | Prints the BANYUX logo with OS, kernel, CPU, GPU, memory and disk details in the first tab of a new window (never typed into your shell). Run it any time with `banyux-fetch` |
| `copy_on_select` | Bool | `false` | Automatically copies mouse selection to system clipboard |
| `confirm_multiline_paste` | Bool | `true` | Shows preview dialog before pasting multiline or risky shell commands |
| `allow_osc52_clipboard` | Bool | `false` | Permits CLI apps to write system clipboard via `OSC 52` |
| `scroll_lines_per_notch` | Integer | `3` | Lines scrolled per mouse wheel step |
| `rendering_backend` | String | `"auto"` | `"auto"` (GTK4 GSK GPU + automatic CPU fallback), `"gpu"`, or `"cpu"` |
| `max_cached_rows` | Integer | `256` | Row `GskRenderNode` cache size (`32` to `2048`) |
| `visual_bell` | Bool | `true` | Flashes active pane border briefly on `BEL` (`0x07`) |
| `enable_ipc_socket` | Bool | `false` | Enables `0600` `SO_PEERCRED`-verified local Unix socket IPC |

---

## 2. Custom Color Theme (`[custom_theme]`)

Set `theme = "Custom"` and define hex `#RRGGBB` or `#RRGGBBAA` colors:

```toml
theme = "Custom"

[custom_theme]
foreground = "#E2E8F0"
background = "#0B0F17"
cursor = "#38BDF8"
cursor_text = "#0B0F17"
selection_bg = "#2563EB88"
selection_fg = "#F8FAFC"
ansi = [
  "#1E293B", "#EF4444", "#10B981", "#F59E0B",
  "#3B82F6", "#A855F7", "#06B6D4", "#CBD5E1",
  "#475569", "#F87171", "#34D399", "#FBBF24",
  "#60A5FA", "#C084FC", "#22D3EE", "#F8FAFC",
]
```

---

## 3. Keyboard Shortcuts (`[shortcuts]`)

All shortcuts are configurable under `[shortcuts]`. Single-Ctrl bindings (`Ctrl+C`, `Ctrl+D`, `Ctrl+Z`, `Ctrl+R`, `Ctrl+V`, `Ctrl+W`, `Ctrl+A`, `Ctrl+E`, `Ctrl+B`) are deliberately preserved for terminal applications (`bash`, `zsh`, `nvim`, `tmux`, `nano`).

---

## 4. Named Profiles (`[[profiles]]`)

```toml
[[profiles]]
name = "Dev Workspace"
shell = "/usr/bin/zsh"
working_directory = "~/Projects"
font_family = "Monospace"
font_size = 11.0
theme = "BANYUX Blue"
scrollback_lines = 25000
```

Launch directly with `banyux-terminal --profile "Dev Workspace"` or from the Command Palette (`Ctrl+Shift+P`).
