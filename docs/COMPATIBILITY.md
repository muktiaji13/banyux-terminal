# BANYUX Terminal CLI & TUI Compatibility Report

This document records automated and manual compatibility testing of **BANYUX Terminal** against real shells, editors, multiplexers, system monitors, and language REPLs on the Arch Linux development machine (`x86_64`).

Automated PTY integration tests live in [`crates/terminal-pty/tests/cli_compatibility.rs`](../crates/terminal-pty/tests/cli_compatibility.rs).

---

## 1. Compatibility Matrix

| Application | Binary Tested | Status | Verified Terminal Behaviors |
|---|---|---|---|
| **GNU Bash** | `/usr/bin/bash` | **Tested & Passing** | Interactive prompt, job control, `Ctrl+C` (`SIGINT`), `TIOCSWINSZ` resize, ANSI 16/256/TrueColor (`ls --color=always`), `/proc` CWD tracking |
| **Zsh** | `/usr/bin/zsh` | **Tested & Passing** | Interactive ZLE startup (`zsh -f`), line editing, prompt rendering, clean exit & PID reaping |
| **POSIX `sh`** | `/usr/bin/sh` | **Tested & Passing** | High-throughput `25,000+` line output flood, exit status reporting |
| **Neovim (Vim family)** | `/usr/bin/nvim` | **Tested & Passing** | Alternate screen (`?1049h`/`?1049l`), `DECSCUSR` cursor shape switching, TrueColor syntax, SGR `1006` mouse, `:q!` clean restore |
| **GNU Nano** | `/usr/bin/nano` | **Tested & Passing** | Alternate screen buffer, reverse-video title/shortcut bars, `Ctrl+X` (`0x18`) clean exit |
| **Tmux** | `/usr/bin/tmux` | **Tested & Passing** | Nested PTY multiplexer session, `DECSTBM` scroll regions, status bar at bottom row (80-col pending-wrap accuracy), clean detach/exit |
| **Htop** | `/usr/bin/htop` | **Tested & Passing** | Alternate screen (`?1049h`), ANSI meter bars, function/character commands (`q` quit), `TIOCSWINSZ` dynamic resize |
| **Python 3 REPL** | `/usr/bin/python3` | **Tested & Passing** | Interactive `python3 -i`, expression evaluation, `Ctrl+C` `KeyboardInterrupt`, `quit()` EOF |
| **Node.js REPL** | `/usr/bin/node` | **Tested & Passing** | Interactive `node -i`, ANSI syntax output, cursor positioning (`CHA` / `EL`), `.exit` cleanup |
| **OpenSSH Client** | `/usr/bin/ssh` | **Tested & Passing** | PTY banner/version negotiation (`ssh -V`), `TERM=xterm-256color` standard terminfo compatibility for remote hosts |
| **Fish Shell** | `fish` | **Not Tested on Host** | Binary `fish` is not installed on this development machine; standard VT/xterm sequences used by Fish (`?2004` bracketed paste, TrueColor, `OSC 7`, `DECSCUSR`) are implemented |
| **Classic `vim`** | `vim` | **Tested via `nvim`** | Standalone `/usr/bin/vim` is not installed on this host; tested via Neovim (`/usr/bin/nvim --clean`) |

---

## 2. Supported Escape Sequence & Protocol Scope

### Implemented & Verified
- **C0 Controls:** `BEL` (`0x07`), `BS` (`0x08`), `HT` (`0x09`), `LF`/`VT`/`FF` (`0x0A..0x0C`), `CR` (`0x0D`), `CAN`/`SUB` (`0x18`/`0x1A`), `ESC` (`0x1B`).
- **ESC Sequences:** `DECSC` (`ESC 7`), `DECRC` (`ESC 8`), `IND` (`ESC D`), `NEL` (`ESC E`), `HTS` (`ESC H`), `RI` (`ESC M`), `DECKPAM`/`DECKPNM` (`ESC =`/`ESC >`), `RIS` (`ESC c`), `DECALN` (`ESC # 8`).
- **CSI Sequences:** `CUU`/`CUD`/`CUF`/`CUB`/`CNL`/`CPL`/`CHA`/`CUP`/`VPA`/`HVP`, `ED` (`0`,`1`,`2`,`3`), `EL` (`0`,`1`,`2`), `ICH` (`@`), `DCH` (`P`), `IL` (`L`), `DL` (`M`), `ECH` (`X`), `SU` (`S`), `SD` (`T`), `CHT` (`I`), `CBT` (`Z`), `TBC` (`g`), `DECSTBM` (`r`), `DSR` (`5n`, `6n`), `DA1` (`c`), `DA2` (`>c`), `DECSCUSR` (`SP q`), `SM`/`RM` (`4` `IRM`, `20` `LNM`).
- **DEC Private Modes (`?h` / `?l`):** `?1` (`DECCKM`), `?5` (`DECSCNM`), `?6` (`DECOM`), `?7` (`DECAWM`), `?9` / `?1000` / `?1002` / `?1003` / `?1006` (X10 & SGR mouse tracking), `?12` / `?25` (cursor blink/visibility), `?47` / `?1047` / `?1048` / `?1049` (alternate screen & cursor save), `?1004` (focus events), `?2004` (bracketed paste).
- **SGR Formatting (`CSI m`):** Reset, bold, dim, italic, single/double/curly underline (`4`, `4:2`, `4:3`, `21`), blink, reverse, hidden, strikethrough, 16 ANSI colors, 256-color indexed (`38;5;n`, `48;5;n`, `58;5;n`), and 24-bit TrueColor (`38;2;r;g;b`, `38:2::r:g:b`, `48;2;r;g;b`, `58;2;r;g;b`).
- **OSC & APC:** `OSC 0`/`2` title, `OSC 7` working directory URI, `OSC 8` hyperlinks, opt-in `OSC 52` clipboard write, and bounded direct-transmission (`t=d`) Kitty Graphics Protocol (`APC G` query `a=q`, display `a=T`, delete `a=d`, PNG/RGBA/RGB).

### Known Protocol Limitations (Documented Transparently)
- **Kitty Keyboard Protocol (`CSI > u` progressive enhancement):** Not enabled; standard xterm modifier encoding (`CSI 1 ; <mod> A..D` etc.) is used for maximum compatibility across `TERM=xterm-256color`.
- **Kitty Graphics Shared-Memory / File / Animation Subcommands:** Only direct base64 (`t=d`) static PNG/RGB/RGBA inline placements are supported; `t=f`, `t=s`, z-index under-text compositing, and animated frames are intentionally omitted.
- **BiDi / RTL Shaping & Complex Font Ligatures:** Standard LTR monospace cell alignment with Pango fallback is used; RTL paragraph reordering (`BDSM`) is not implemented.
