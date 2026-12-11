use std::path::PathBuf;
use std::process::ExitCode;

use gtk4::gio;
use gtk4::prelude::*;

use terminal_core::config::TerminalConfig;
use terminal_core::sysinfo::{self, ColorDepth, RenderOptions, SystemInfo};
use terminal_pty::{send_ipc_request, IpcRequest, IpcServer};
use terminal_ui::{LaunchOptions, WindowState};

const APP_ID: &str = "org.banyux.Terminal";
const VERSION: &str = env!("CARGO_PKG_VERSION");

enum CliMode {
    RunGui(LaunchOptions),
    CheckConfig(Option<PathBuf>),
    SendIpc {
        socket: PathBuf,
        request: IpcRequest,
    },
    Fetch(FetchOptions),
    PrintHelp,
    PrintVersion,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct FetchOptions {
    no_logo: bool,
    plain: bool,
}

fn main() -> ExitCode {
    // Security Requirement (Section 3 & 23): Never run as root!
    if unsafe { libc::geteuid() } == 0 {
        eprintln!(
            "Error: BANYUX Terminal refuses to run as root (UID 0). Run as a regular desktop user."
        );
        return ExitCode::from(1);
    }

    let mut args: Vec<String> = std::env::args().skip(1).collect();
    // `banyux-fetch` (a symlink to this binary) behaves like `banyux-terminal fetch`.
    if invoked_as_fetch(std::env::args().next().as_deref()) {
        args.insert(0, "fetch".to_string());
    }
    let mode = match parse_cli_args(&args) {
        Ok(m) => m,
        Err(err) => {
            eprintln!("banyux-terminal: {err}\nRun `banyux-terminal --help` for usage.");
            return ExitCode::from(2);
        }
    };

    match mode {
        CliMode::PrintHelp => {
            print_help();
            ExitCode::SUCCESS
        }
        CliMode::Fetch(opts) => {
            run_fetch(opts);
            ExitCode::SUCCESS
        }
        CliMode::PrintVersion => {
            println!("BANYUX Terminal {VERSION} ({APP_ID})");
            ExitCode::SUCCESS
        }
        CliMode::CheckConfig(path_opt) => {
            let path = path_opt.unwrap_or_else(TerminalConfig::default_config_path);
            let report = if path.exists() {
                TerminalConfig::load_from_path(&path)
            } else {
                println!(
                    "No config file at {} yet; built-in BANYUX defaults are valid.",
                    path.display()
                );
                return ExitCode::SUCCESS;
            };
            if report.warnings.is_empty() {
                println!("Configuration OK: {}", path.display());
                ExitCode::SUCCESS
            } else {
                eprintln!(
                    "Configuration loaded with {} warning(s) from {}:",
                    report.warnings.len(),
                    path.display()
                );
                for w in &report.warnings {
                    eprintln!("  - {w}");
                }
                ExitCode::from(1)
            }
        }
        CliMode::SendIpc { socket, request } => match send_ipc_request(&socket, &request) {
            Ok(resp) => {
                if resp.ok {
                    println!("{}", resp.message);
                    if let Some(tabs) = resp.tabs {
                        for t in tabs {
                            let mark = if t.active { "*" } else { " " };
                            let cwd = t.cwd.unwrap_or_else(|| "-".into());
                            println!(
                                "  {mark} [{}] {} ({} pane(s), cwd: {cwd})",
                                t.index, t.title, t.pane_count
                            );
                        }
                    }
                    ExitCode::SUCCESS
                } else {
                    eprintln!("IPC error: {}", resp.message);
                    ExitCode::from(1)
                }
            }
            Err(err) => {
                eprintln!("{err}");
                ExitCode::from(1)
            }
        },
        CliMode::RunGui(opts) => {
            let backend = opts
                .config_path
                .as_ref()
                .filter(|p| p.exists())
                .map(|p| TerminalConfig::load_from_path(p).config.rendering_backend)
                .unwrap_or_else(|| TerminalConfig::load_default().config.rendering_backend);

            if !backend.eq_ignore_ascii_case("gpu")
                && !backend.eq_ignore_ascii_case("gl")
                && !backend.eq_ignore_ascii_case("opengl")
                && !backend.eq_ignore_ascii_case("vulkan")
                && std::env::var_os("GSK_RENDERER").is_none()
            {
                std::env::set_var("GSK_RENDERER", "cairo");
            }

            let app = gtk4::Application::builder()
                .application_id(APP_ID)
                .flags(gio::ApplicationFlags::NON_UNIQUE)
                .build();

            app.connect_activate(move |application| {
                let _ = WindowState::build_and_present(application, opts.clone());
            });

            // Pass empty argv slice to GTK since we already parsed CLI arguments cleanly.
            let exit_code = app.run_with_args::<&str>(&[]);
            ExitCode::from(exit_code.value().clamp(0, 255) as u8)
        }
    }
}

fn parse_cli_args(args: &[String]) -> Result<CliMode, String> {
    if let Some(first) = args.first() {
        if first == "msg" {
            return parse_ipc_subcommand(&args[1..]);
        }
        if first == "fetch" || first == "--fetch" {
            return parse_fetch_flags(&args[1..]);
        }
    }

    let mut opts = LaunchOptions {
        start_maximized: true,
        ..LaunchOptions::default()
    };
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => return Ok(CliMode::PrintHelp),
            "-v" | "--version" => return Ok(CliMode::PrintVersion),
            "--no-maximize" => {
                opts.start_maximized = false;
                i += 1;
            }
            "--check-config" => {
                let next_path = args
                    .get(i + 1)
                    .filter(|s| !s.starts_with('-'))
                    .map(PathBuf::from);
                return Ok(CliMode::CheckConfig(next_path));
            }
            "-d" | "--working-directory" => {
                let dir = args
                    .get(i + 1)
                    .ok_or_else(|| "Missing path after --working-directory".to_string())?;
                opts.working_directory = Some(dir.clone());
                i += 2;
            }
            "-p" | "--profile" => {
                let prof = args
                    .get(i + 1)
                    .ok_or_else(|| "Missing profile name after --profile".to_string())?;
                opts.profile = Some(prof.clone());
                i += 2;
            }
            "-c" | "--config" => {
                let cfg = args
                    .get(i + 1)
                    .ok_or_else(|| "Missing file path after --config".to_string())?;
                opts.config_path = Some(PathBuf::from(cfg));
                i += 2;
            }
            "--listen" => {
                opts.force_ipc_listen = true;
                i += 1;
            }
            "--socket" => {
                let sock = args
                    .get(i + 1)
                    .ok_or_else(|| "Missing socket path after --socket".to_string())?;
                opts.ipc_socket_path = Some(PathBuf::from(sock));
                opts.force_ipc_listen = true;
                i += 2;
            }
            "-e" | "--command" | "--" => {
                let rest = &args[i + 1..];
                if rest.is_empty() {
                    return Err(format!("Expected executable after `{}`", args[i]));
                }
                opts.direct_command = Some(rest.to_vec());
                break;
            }
            unknown => {
                return Err(format!("Unrecognized option `{unknown}`"));
            }
        }
    }

    Ok(CliMode::RunGui(opts))
}

fn parse_fetch_flags(args: &[String]) -> Result<CliMode, String> {
    let mut opts = FetchOptions::default();
    for a in args {
        match a.as_str() {
            "--no-logo" => opts.no_logo = true,
            "--plain" => opts.plain = true,
            other => {
                return Err(format!(
                    "Unknown fetch flag `{other}` (use --no-logo, --plain)"
                ))
            }
        }
    }
    Ok(CliMode::Fetch(opts))
}

fn invoked_as_fetch(argv0: Option<&str>) -> bool {
    argv0
        .and_then(|p| std::path::Path::new(p).file_name())
        .and_then(|n| n.to_str())
        .is_some_and(|n| n == "banyux-fetch")
}

fn stdout_columns() -> usize {
    // SAFETY: `ws` is a plain-old-data out-parameter; TIOCGWINSZ only writes into it.
    let mut ws: libc::winsize = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &mut ws) };
    if rc == 0 && ws.ws_col > 0 {
        return ws.ws_col as usize;
    }
    std::env::var("COLUMNS")
        .ok()
        .and_then(|c| c.parse::<usize>().ok())
        .filter(|c| *c > 0)
        .unwrap_or(80)
}

fn detect_color_depth(plain: bool) -> ColorDepth {
    let is_tty = unsafe { libc::isatty(libc::STDOUT_FILENO) } == 1;
    let no_color = std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty());
    let term = std::env::var("TERM").unwrap_or_default();
    if plain || !is_tty || no_color || term == "dumb" {
        return ColorDepth::None;
    }
    let colorterm = std::env::var("COLORTERM").unwrap_or_default();
    if colorterm.contains("truecolor") || colorterm.contains("24bit") {
        ColorDepth::TrueColor
    } else if term.contains("256color") {
        ColorDepth::Ansi256
    } else {
        ColorDepth::None
    }
}

fn run_fetch(opts: FetchOptions) {
    let info = SystemInfo::collect(&SystemInfo::detect_terminal_label());
    let render_opts = RenderOptions {
        color: detect_color_depth(opts.plain),
        logo: !opts.no_logo,
        max_width: stdout_columns().min(120),
    };
    print!("{}", sysinfo::render(&info, &render_opts));
}

fn parse_ipc_subcommand(args: &[String]) -> Result<CliMode, String> {
    let mut socket = IpcServer::default_socket_path();
    let mut idx = 0usize;
    if args.get(idx).map(String::as_str) == Some("--socket") {
        let s = args
            .get(idx + 1)
            .ok_or_else(|| "Missing socket path after `msg --socket`".to_string())?;
        socket = PathBuf::from(s);
        idx += 2;
    }
    let sub = args
        .get(idx)
        .ok_or_else(|| {
            "Expected IPC subcommand: ping | list-tabs | new-tab | split | focus-tab | set-theme | reload-config".to_string()
        })?
        .as_str();
    let tail = &args[idx + 1..];

    let request = match sub {
        "ping" => IpcRequest::Ping,
        "list-tabs" => IpcRequest::ListTabs,
        "new-tab" => {
            let mut cwd = None;
            let mut profile = None;
            let mut title = None;
            let mut j = 0;
            while j < tail.len() {
                match tail[j].as_str() {
                    "--cwd" => {
                        cwd = tail.get(j + 1).cloned();
                        j += 2;
                    }
                    "--profile" => {
                        profile = tail.get(j + 1).cloned();
                        j += 2;
                    }
                    "--title" => {
                        title = tail.get(j + 1).cloned();
                        j += 2;
                    }
                    other => return Err(format!("Unknown `msg new-tab` flag `{other}`")),
                }
            }
            IpcRequest::NewTab {
                cwd,
                profile,
                title,
            }
        }
        "split" => {
            let axis = tail
                .first()
                .cloned()
                .unwrap_or_else(|| "vertical".to_string());
            IpcRequest::SplitPane { axis, cwd: None }
        }
        "focus-tab" => {
            let index = tail
                .first()
                .ok_or_else(|| "Usage: banyux-terminal msg focus-tab <INDEX>".to_string())?
                .parse::<usize>()
                .map_err(|_| "Tab index must be a non-negative integer".to_string())?;
            IpcRequest::FocusTab { index }
        }
        "set-theme" => {
            let theme = tail
                .first()
                .ok_or_else(|| "Usage: banyux-terminal msg set-theme <THEME_NAME>".to_string())?
                .clone();
            IpcRequest::SetTheme { theme }
        }
        "reload-config" => IpcRequest::ReloadConfig,
        other => return Err(format!("Unknown IPC command `{other}`")),
    };

    Ok(CliMode::SendIpc { socket, request })
}

fn print_help() {
    println!(
        "BANYUX Terminal {VERSION} ({APP_ID})
Native Linux GTK4 Terminal Emulator for BANYUX OS

USAGE:
    banyux-terminal [OPTIONS] [-e <PROGRAM> [ARGS...]]
    banyux-terminal msg [--socket <PATH>] <COMMAND>
    banyux-terminal fetch [--no-logo] [--plain]     (also installed as `banyux-fetch`)

OPTIONS:
    -d, --working-directory <DIR>   Start initial shell in <DIR>
    -p, --profile <NAME>            Start with named profile from config.toml
    -c, --config <FILE>             Load TOML configuration from <FILE>
        --check-config [FILE]       Validate TOML configuration and exit
        --listen                    Enable authenticated 0600 Unix socket IPC
        --socket <PATH>             Custom Unix socket path (implies --listen)
    -e, --command <PROG> [ARGS...]  Execute <PROG> directly inside the PTY (no shell eval)
    -h, --help                      Show this help message
    -v, --version                   Show version information

SYSTEM INFO (`banyux-terminal fetch` / `banyux-fetch`):
    Prints the BANYUX logo with OS, kernel, CPU, GPU, memory and disk details.
        --no-logo                   Information only, without the logo
        --plain                     No colors (also automatic when piped or NO_COLOR is set)

IPC REMOTE COMMANDS (`banyux-terminal msg ...`):
    ping                            Verify connection to running window
    list-tabs                       List open tabs, pane counts, and CWDs
    new-tab [--cwd DIR] [--title T] Open a new tab in the running window
    split [vertical|horizontal]     Split the active terminal pane
    focus-tab <INDEX>               Focus tab by 0-based index
    set-theme <THEME_NAME>          Switch theme live (e.g. \"BANYUX Cyan\")
    reload-config                   Reload ~/.config/banyux-terminal/config.toml"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn fetch_subcommand_and_flag_forms_parse() {
        for first in ["fetch", "--fetch"] {
            match parse_cli_args(&args(&[first])) {
                Ok(CliMode::Fetch(o)) => assert_eq!(o, FetchOptions::default()),
                _ => panic!("`{first}` must select fetch mode"),
            }
        }
        match parse_cli_args(&args(&["fetch", "--no-logo", "--plain"])) {
            Ok(CliMode::Fetch(o)) => assert!(o.no_logo && o.plain),
            _ => panic!("flags must parse"),
        }
        assert!(parse_cli_args(&args(&["fetch", "--bogus"])).is_err());
    }

    #[test]
    fn banyux_fetch_alias_is_detected_by_executable_name() {
        assert!(invoked_as_fetch(Some("/usr/bin/banyux-fetch")));
        assert!(invoked_as_fetch(Some("banyux-fetch")));
        assert!(!invoked_as_fetch(Some("/usr/bin/banyux-terminal")));
        assert!(!invoked_as_fetch(None));
    }
}
