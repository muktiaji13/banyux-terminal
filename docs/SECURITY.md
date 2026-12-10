# BANYUX Terminal Security Model

## 1. Privilege & Process Isolation

- **Root Execution Guard:** `banyux-terminal` checks `geteuid() != 0` at startup and refuses to run as root (`UID 0`). Privilege escalation inside a shell must use explicit system tools (`sudo`, `pkexec`) invoked by the user.
- **Direct `execvpe` Without Shell String Concatenation:** Custom commands (`banyux-terminal -e <prog> [args...]`) and configured shells are spawned directly via `fork()` + `execvpe(exe, argv, envp)`. Arguments are never interpolated through `sh -c`, preventing metacharacter injection.
- **File Descriptor & Signal Hygiene:** Between `fork()` and `execvpe()`, the child resets signal handlers and masks, starts a new session (`setsid`), binds the slave PTY via `TIOCSCTTY`, and marks inherited descriptors `3..1024` `FD_CLOEXEC` so GTK, Wayland/X11, and IPC sockets never leak into child processes.
- **Dangerous Environment Filtering:** `[env]` overrides in `config.toml` block loader injection variables (`LD_PRELOAD`, `LD_LIBRARY_PATH`, `LD_AUDIT`, `BASH_ENV`, `ENV`) and strip embedded NUL bytes.

---

## 2. Untrusted Terminal Output Hardening

Terminal output (for example, `cat` on an untrusted log file or SSH output from a remote server) is treated strictly as untrusted data:

- **Bounded Escape Sequence Buffers:** CSI parameter counts (`32`), subparameters (`8`), `OSC` strings (`64 KiB`), `DCS` strings (`64 KiB`), and `APC` payloads (`6 MiB`) are strictly bounded. Oversized payloads are dropped without heap exhaustion or crashes.
- **Title & Hyperlink Sanitization:** `OSC 0/2` window titles strip control characters and cap length to `256` chars. `OSC 8` hyperlinks only accept `https://`, `http://`, and `mailto:` schemes; `file://`, `javascript:`, or custom command URIs are rejected.
- **Guarded `OSC 52` Clipboard Access:** Terminal programs cannot read the user's clipboard (`OSC 52 ; ?` queries are ignored), and `OSC 52` clipboard writes are disabled by default (`allow_osc52_clipboard = false`).
- **Direct-Only Kitty Graphics (`APC G`):** Inline image rendering accepts only direct in-band base64 payloads (`t=d`) with a hard `16 MiB` / `32`-image cap. Host-filesystem (`t=f`, `t=t`) and shared-memory (`t=s`) transmission modes are rejected so malicious escape sequences cannot probe or exfiltrate local files.
- **Bounded Scrollback & Regex Search:** Scrollback defaults to `10,000` lines (hard-capped at `100,000`), and regex search enforces a `1 MiB` compiled DFA/NFA limit (`RegexBuilder::size_limit`) to prevent ReDoS memory spikes.

---

## 3. Paste & Session Safety

- **Bracketed Paste Escape Sanitization:** When pasting into applications with DEC mode `?2004` active, embedded `\x1b[201~` and `\u{009b}201~` sequences are stripped from clipboard text so malicious web snippets cannot break out of bracketed paste mode.
- **Multiline & High-Impact Paste Confirmation:** When `confirm_multiline_paste = true` (default), pasting multiline text, hidden control characters, or high-impact patterns (`sudo`, `rm -rf`, `| bash`, `curl`, `dd if=`) pauses and presents a preview confirmation dialog offering `Cancel`, `Paste Without Trailing Newline`, or `Paste As-Is`.
- **Safe Session Restoration:** Saved session layouts (`~/.local/share/banyux-terminal/session.json`, `0600` permissions) persist only tab titles, split ratios, profile names, and validated working directories. Arbitrary commands are never auto-executed on session restore.

---

## 4. Authenticated Local IPC

- **Opt-In Only:** Local remote control (`banyux-terminal msg ...`) is disabled by default (`enable_ipc_socket = false`) and requires zero background daemons.
- **Filesystem + Kernel Credential Gating:** When enabled, the Unix domain socket is created inside a `0700` runtime directory with `0600` socket permissions, and every connection is verified via Linux `getsockopt(..., SOL_SOCKET, SO_PEERCRED, ...)` to confirm `peer_cred.uid == geteuid()`. Furthermore, the IPC protocol exposes tab/pane/theme management only and omits arbitrary shell command injection primitives.
