use std::rc::Rc;

use gtk4::prelude::*;

use terminal_core::config::TerminalConfig;
use terminal_core::theme::ColorTheme;

pub fn show_settings_window<F>(
    parent: &gtk4::ApplicationWindow,
    current_cfg: &TerminalConfig,
    on_apply: F,
) where
    F: Fn(TerminalConfig) + 'static,
{
    let win = gtk4::Window::builder()
        .title("BANYUX Terminal Settings")
        .transient_for(parent)
        .modal(true)
        .default_width(680)
        .default_height(500)
        .build();
    win.add_css_class("banyux-dialog");

    let root = gtk4::Box::new(gtk4::Orientation::Vertical, 0);

    let body = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    body.set_vexpand(true);

    let stack = gtk4::Stack::new();
    stack.set_hhomogeneous(false);
    stack.set_vhomogeneous(false);
    stack.set_hexpand(true);
    stack.set_vexpand(true);
    stack.set_margin_top(12);
    stack.set_margin_bottom(12);
    stack.set_margin_start(14);
    stack.set_margin_end(14);

    let switcher = gtk4::StackSidebar::new();
    switcher.set_stack(&stack);
    switcher.set_size_request(165, -1);

    // 1. Appearance & Colors
    let theme_names: Vec<&str> = {
        let mut v = ColorTheme::built_in_names().to_vec();
        v.push("Custom");
        v
    };
    let theme_combo = gtk4::DropDown::from_strings(&theme_names);
    let cur_theme_idx = theme_names
        .iter()
        .position(|t| t.eq_ignore_ascii_case(&current_cfg.theme))
        .unwrap_or(0) as u32;
    theme_combo.set_selected(cur_theme_idx);

    let opacity_spin = gtk4::SpinButton::with_range(0.40, 1.00, 0.05);
    opacity_spin.set_digits(2);
    opacity_spin.set_value(current_cfg.background_opacity);

    let cursor_shapes = ["block", "beam", "underline"];
    let cursor_combo = gtk4::DropDown::from_strings(&cursor_shapes);
    let cur_shape_idx = cursor_shapes
        .iter()
        .position(|s| s.eq_ignore_ascii_case(&current_cfg.cursor_shape))
        .unwrap_or(0) as u32;
    cursor_combo.set_selected(cur_shape_idx);

    let cursor_blink_chk = gtk4::CheckButton::with_label("Enable cursor blinking");
    cursor_blink_chk.set_active(current_cfg.cursor_blink);

    let bold_bright_chk =
        gtk4::CheckButton::with_label("Render bold ANSI text with bright palette colors");
    bold_bright_chk.set_active(current_cfg.bold_is_bright);

    let toolbar_chk = gtk4::CheckButton::with_label("Show action toolbar row below window header");
    toolbar_chk.set_active(current_cfg.show_toolbar);

    let sidebar_chk = gtk4::CheckButton::with_label("Open Profiles & Sessions sidebar on startup");
    sidebar_chk.set_active(current_cfg.show_sidebar);

    let appearance_page = form_page(&[
        ("Color Theme", theme_combo.clone().upcast()),
        ("Background Opacity", opacity_spin.clone().upcast()),
        ("Cursor Style", cursor_combo.clone().upcast()),
        ("Cursor Blink", cursor_blink_chk.clone().upcast()),
        ("Bold Colors", bold_bright_chk.clone().upcast()),
        ("Toolbar", toolbar_chk.clone().upcast()),
        ("Sidebar", sidebar_chk.clone().upcast()),
    ]);
    stack.add_titled(&appearance_page, Some("appearance"), "Appearance & Colors");

    // 2. Font
    let font_entry = gtk4::Entry::new();
    font_entry.set_text(&current_cfg.font_family);

    let font_size_spin = gtk4::SpinButton::with_range(6.0, 36.0, 0.5);
    font_size_spin.set_digits(1);
    font_size_spin.set_value(current_cfg.font_size);

    let line_spacing_spin = gtk4::SpinButton::with_range(0.90, 1.80, 0.05);
    line_spacing_spin.set_digits(2);
    line_spacing_spin.set_value(current_cfg.line_spacing);

    let font_page = form_page(&[
        ("Monospace Font Family", font_entry.clone().upcast()),
        ("Font Size (pt)", font_size_spin.clone().upcast()),
        ("Line Height Multiplier", line_spacing_spin.clone().upcast()),
    ]);
    stack.add_titled(&font_page, Some("font"), "Font");

    // 3. Shell & Profiles
    let shell_entry = gtk4::Entry::builder()
        .placeholder_text("Auto-detect ($SHELL / /etc/passwd)")
        .build();
    shell_entry.set_text(&current_cfg.shell);

    let cwd_entry = gtk4::Entry::builder()
        .placeholder_text("Default ($HOME)")
        .build();
    cwd_entry.set_text(&current_cfg.working_directory);

    let prof_names: Vec<String> = current_cfg
        .profiles
        .iter()
        .map(|p| p.name.clone())
        .collect();
    let prof_refs: Vec<&str> = prof_names.iter().map(String::as_str).collect();
    let profile_combo = gtk4::DropDown::from_strings(&prof_refs);
    let cur_prof_idx = prof_names
        .iter()
        .position(|p| p.eq_ignore_ascii_case(&current_cfg.active_profile))
        .unwrap_or(0) as u32;
    profile_combo.set_selected(cur_prof_idx);

    let shell_page = form_page(&[
        ("Shell Executable", shell_entry.clone().upcast()),
        ("Startup Working Directory", cwd_entry.clone().upcast()),
        ("Default Profile", profile_combo.clone().upcast()),
    ]);
    stack.add_titled(&shell_page, Some("shell"), "Shell & Profiles");

    // 4. Tabs & Split Panes
    let confirm_close_chk = gtk4::CheckButton::with_label(
        "Confirm before closing tab/pane with running foreground command",
    );
    confirm_close_chk.set_active(current_cfg.confirm_close_running_process);

    let restore_session_chk = gtk4::CheckButton::with_label(
        "Restore tab & split-pane layout on startup (safe CWD restore)",
    );
    restore_session_chk.set_active(current_cfg.restore_session_layout);

    let system_info_chk = gtk4::CheckButton::with_label(
        "Show BANYUX logo and system information when a window opens",
    );
    system_info_chk.set_active(current_cfg.show_system_info);

    let tab_always_chk =
        gtk4::CheckButton::with_label("Always show tab bar even with a single tab");
    tab_always_chk.set_active(current_cfg.tab_bar_always_visible);

    let split_axes = ["vertical", "horizontal"];
    let split_combo = gtk4::DropDown::from_strings(&split_axes);
    let cur_split_idx = split_axes
        .iter()
        .position(|s| s.eq_ignore_ascii_case(&current_cfg.default_split_orientation))
        .unwrap_or(0) as u32;
    split_combo.set_selected(cur_split_idx);

    let tabs_page = form_page(&[
        ("Close Guard", confirm_close_chk.clone().upcast()),
        ("Session Restore", restore_session_chk.clone().upcast()),
        ("Startup Banner", system_info_chk.clone().upcast()),
        ("Tab Strip", tab_always_chk.clone().upcast()),
        ("Default Split Axis", split_combo.clone().upcast()),
    ]);
    stack.add_titled(&tabs_page, Some("tabs"), "Tabs & Splits");

    // 5. Mouse, Clipboard & Keyboard
    let copy_sel_chk =
        gtk4::CheckButton::with_label("Automatically copy selected text to clipboard");
    copy_sel_chk.set_active(current_cfg.copy_on_select);

    let multiline_guard_chk = gtk4::CheckButton::with_label(
        "Confirm before pasting multiline or high-impact shell commands",
    );
    multiline_guard_chk.set_active(current_cfg.confirm_multiline_paste);

    let osc52_chk =
        gtk4::CheckButton::with_label("Allow terminal programs to write clipboard via OSC 52");
    osc52_chk.set_active(current_cfg.allow_osc52_clipboard);

    let scroll_notch_spin = gtk4::SpinButton::with_range(1.0, 15.0, 1.0);
    scroll_notch_spin.set_value(current_cfg.scroll_lines_per_notch as f64);

    let shortcuts_info = gtk4::Label::new(Some(
        "Custom keybindings can also be edited in ~/.config/banyux-terminal/config.toml under [shortcuts].\nDefaults preserve Ctrl+C, Ctrl+D, Ctrl+Z, Ctrl+R, and Ctrl+V for terminal apps.",
    ));
    shortcuts_info.set_wrap(true);
    shortcuts_info.set_xalign(0.0);

    let input_page = form_page(&[
        ("Copy on Select", copy_sel_chk.clone().upcast()),
        ("Safe Paste Guard", multiline_guard_chk.clone().upcast()),
        ("OSC 52 Clipboard", osc52_chk.clone().upcast()),
        ("Wheel Scroll Lines", scroll_notch_spin.clone().upcast()),
        ("Keyboard Shortcuts", shortcuts_info.upcast()),
    ]);
    stack.add_titled(&input_page, Some("input"), "Input & Clipboard");

    // 6. Scrollback, Performance & Advanced
    let scrollback_spin = gtk4::SpinButton::with_range(0.0, 100_000.0, 500.0);
    scrollback_spin.set_value(current_cfg.scrollback_lines as f64);

    let cache_rows_spin = gtk4::SpinButton::with_range(32.0, 2048.0, 32.0);
    cache_rows_spin.set_value(current_cfg.max_cached_rows as f64);

    let backends = ["auto", "gpu", "cpu"];
    let backend_combo = gtk4::DropDown::from_strings(&backends);
    let cur_backend_idx = backends
        .iter()
        .position(|b| b.eq_ignore_ascii_case(&current_cfg.rendering_backend))
        .unwrap_or(0) as u32;
    backend_combo.set_selected(cur_backend_idx);

    let visual_bell_chk = gtk4::CheckButton::with_label("Flash pane border on terminal bell (BEL)");
    visual_bell_chk.set_active(current_cfg.visual_bell);

    let ipc_chk = gtk4::CheckButton::with_label(
        "Enable authenticated local Unix socket IPC (0600, SO_PEERCRED UID-gated)",
    );
    ipc_chk.set_active(current_cfg.enable_ipc_socket);

    let perf_page = form_page(&[
        (
            "Scrollback Capacity (lines)",
            scrollback_spin.clone().upcast(),
        ),
        ("Row RenderNode Cache", cache_rows_spin.clone().upcast()),
        ("Rendering Backend", backend_combo.clone().upcast()),
        ("Visual Bell", visual_bell_chk.clone().upcast()),
        ("Remote Control IPC", ipc_chk.clone().upcast()),
    ]);
    stack.add_titled(&perf_page, Some("perf"), "Scrollback & Performance");

    body.append(&switcher);
    body.append(&stack);
    root.append(&body);

    let footer = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    footer.set_halign(gtk4::Align::End);
    footer.set_margin_top(8);
    footer.set_margin_bottom(10);
    footer.set_margin_start(12);
    footer.set_margin_end(12);

    let cfg_path_lbl = gtk4::Label::new(Some(&format!(
        "Config: {}",
        TerminalConfig::default_config_path().display()
    )));
    cfg_path_lbl.set_hexpand(true);
    cfg_path_lbl.set_halign(gtk4::Align::Start);
    footer.append(&cfg_path_lbl);

    let cancel_btn = gtk4::Button::with_label("Cancel");
    cancel_btn.add_css_class("banyux-icon-btn");
    let save_btn = gtk4::Button::with_label("Save & Apply");
    save_btn.add_css_class("banyux-primary-btn");

    {
        let w = win.clone();
        cancel_btn.connect_clicked(move |_| {
            w.close();
        });
    }

    let base_cfg = current_cfg.clone();
    let on_apply_rc = Rc::new(on_apply);
    let theme_strings: Vec<String> = theme_names.into_iter().map(str::to_string).collect();
    {
        let w = win.clone();
        let cb = Rc::clone(&on_apply_rc);
        save_btn.connect_clicked(move |_| {
            let mut next = base_cfg.clone();
            next.theme = theme_strings
                .get(theme_combo.selected() as usize)
                .cloned()
                .unwrap_or_else(|| "BANYUX Dark".into());
            next.background_opacity = opacity_spin.value();
            next.cursor_shape = cursor_shapes
                .get(cursor_combo.selected() as usize)
                .copied()
                .unwrap_or("block")
                .to_string();
            next.cursor_blink = cursor_blink_chk.is_active();
            next.bold_is_bright = bold_bright_chk.is_active();
            next.show_toolbar = toolbar_chk.is_active();
            next.show_sidebar = sidebar_chk.is_active();

            next.font_family = font_entry.text().trim().to_string();
            next.font_size = font_size_spin.value();
            next.line_spacing = line_spacing_spin.value();

            next.shell = shell_entry.text().trim().to_string();
            next.working_directory = cwd_entry.text().trim().to_string();
            if let Some(p_name) = prof_names.get(profile_combo.selected() as usize) {
                next.active_profile = p_name.clone();
            }

            next.confirm_close_running_process = confirm_close_chk.is_active();
            next.restore_session_layout = restore_session_chk.is_active();
            next.show_system_info = system_info_chk.is_active();
            next.tab_bar_always_visible = tab_always_chk.is_active();
            next.default_split_orientation = split_axes
                .get(split_combo.selected() as usize)
                .copied()
                .unwrap_or("vertical")
                .to_string();

            next.copy_on_select = copy_sel_chk.is_active();
            next.confirm_multiline_paste = multiline_guard_chk.is_active();
            next.allow_osc52_clipboard = osc52_chk.is_active();
            next.scroll_lines_per_notch = scroll_notch_spin.value().round() as usize;

            next.scrollback_lines = scrollback_spin.value().round() as usize;
            next.max_cached_rows = cache_rows_spin.value().round() as usize;
            next.rendering_backend = backends
                .get(backend_combo.selected() as usize)
                .copied()
                .unwrap_or("auto")
                .to_string();
            next.visual_bell = visual_bell_chk.is_active();
            next.enable_ipc_socket = ipc_chk.is_active();

            let mut warnings = Vec::new();
            next.validate_and_clamp(&mut warnings);
            let _ = next.save_to_path(&TerminalConfig::default_config_path());
            cb(next);
            w.close();
        });
    }

    footer.append(&cancel_btn);
    footer.append(&save_btn);
    root.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));
    root.append(&footer);

    win.set_child(Some(&root));
    win.present();
}

fn form_page(rows: &[(&str, gtk4::Widget)]) -> gtk4::ScrolledWindow {
    let grid = gtk4::Grid::new();
    grid.set_row_spacing(10);
    grid.set_column_spacing(14);

    for (idx, (label_txt, widget)) in rows.iter().enumerate() {
        let lbl = gtk4::Label::new(Some(label_txt));
        lbl.set_halign(gtk4::Align::Start);
        lbl.add_css_class("banyux-status-accent");
        widget.set_hexpand(true);
        grid.attach(&lbl, 0, idx as i32, 1, 1);
        grid.attach(widget, 1, idx as i32, 1, 1);
    }

    gtk4::ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .vexpand(true)
        .child(&grid)
        .build()
}
