use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use gtk4::glib;
use gtk4::prelude::*;

use terminal_core::config::{ConfigLoadReport, TerminalConfig};
use terminal_core::keyboard::ShortcutAction;
use terminal_core::search::SearchOptions;
use terminal_core::session::{SavedPaneLayout, SavedSession, SplitAxis};
use terminal_core::sysinfo::{self, RenderOptions, SystemInfo};
use terminal_core::theme::ColorTheme;
use terminal_pty::{
    resolve_user_shell, resolve_working_directory, IpcRequest, IpcResponse, IpcServer, IpcTabInfo,
    SpawnSpec,
};

use crate::palette::{show_command_palette, PaletteCommand};
use crate::panes::{PaneCallbacks, PaneContextAction, TerminalPane};
use crate::search_bar::{SearchBarCallbacks, SearchBarWidget};
use crate::settings::show_settings_window;
use crate::style::install_banyux_css;
use crate::tabs::TerminalTab;

/// Startup banner width: fits a classic 80-column window without wrapping.
const STARTUP_BANNER_COLS: usize = 80;

static NEXT_WIN_ID: AtomicU64 = AtomicU64::new(1);

thread_local! {
    static MAIN_THREAD_WINDOWS: RefCell<HashMap<u64, Weak<WindowState>>> = RefCell::new(HashMap::new());
}

fn schedule_window_ipc_drain(win_id: u64) {
    glib::idle_add_once(move || {
        let win_opt =
            MAIN_THREAD_WINDOWS.with(|reg| reg.borrow().get(&win_id).and_then(Weak::upgrade));
        if let Some(win) = win_opt {
            win.drain_ipc_requests();
        }
    });
}

#[derive(Debug, Clone, Default)]
pub struct LaunchOptions {
    pub config_path: Option<PathBuf>,
    pub working_directory: Option<String>,
    pub profile: Option<String>,
    pub direct_command: Option<Vec<String>>,
    pub force_ipc_listen: bool,
    pub ipc_socket_path: Option<PathBuf>,
    pub start_maximized: bool,
}

pub struct WindowState {
    pub win_id: u64,
    pub app: gtk4::Application,
    pub window: Rc<gtk4::ApplicationWindow>,
    pub config_path: PathBuf,
    pub config: RefCell<TerminalConfig>,
    pub config_warnings: RefCell<Vec<String>>,
    pub launch_opts: LaunchOptions,

    pub header_title: gtk4::Label,
    pub toolbar_box: gtk4::Box,
    pub sidebar_vbox: gtk4::Box,
    pub sidebar_profiles_box: gtk4::Box,
    pub tab_strip_outer: gtk4::Box,
    pub tab_strip_box: gtk4::Box,
    pub search_bar: SearchBarWidget,
    pub tab_stack: gtk4::Stack,
    pub status_left: gtk4::Label,
    pub status_right: gtk4::Label,

    pub tabs: RefCell<Vec<TerminalTab>>,
    pub active_tab_idx: Cell<usize>,
    pub current_zoom_pt: Cell<f64>,
    pub is_fullscreen: Cell<bool>,
    pub force_closing: Cell<bool>,
    pub ipc_server: RefCell<Option<IpcServer>>,
}

impl Drop for WindowState {
    fn drop(&mut self) {
        let id = self.win_id;
        MAIN_THREAD_WINDOWS.with(|reg| {
            reg.borrow_mut().remove(&id);
        });
    }
}

impl WindowState {
    pub fn build_and_present(app: &gtk4::Application, opts: LaunchOptions) -> Rc<Self> {
        install_banyux_css();

        let cfg_path = opts
            .config_path
            .clone()
            .unwrap_or_else(TerminalConfig::default_config_path);
        let ConfigLoadReport { config, warnings } = if cfg_path.exists() {
            TerminalConfig::load_from_path(&cfg_path)
        } else {
            ConfigLoadReport {
                config: TerminalConfig::default(),
                warnings: Vec::new(),
            }
        };

        let (def_w, def_h) = gtk4::gdk::Display::default()
            .and_then(|d| d.monitors().item(0))
            .and_downcast::<gtk4::gdk::Monitor>()
            .map(|m| {
                let g = m.geometry();
                (
                    g.width().clamp(620, config.window_width.max(620)),
                    g.height().clamp(380, config.window_height.max(380)),
                )
            })
            .unwrap_or((config.window_width, config.window_height));

        let app_window = gtk4::ApplicationWindow::builder()
            .application(app)
            .title("BANYUX Terminal")
            .default_width(def_w)
            .default_height(def_h)
            .build();
        app_window.set_size_request(620, 380);
        app_window.add_css_class("banyux-terminal-window");
        let window_rc = Rc::new(app_window);

        // HeaderBar
        let header = gtk4::HeaderBar::new();
        header.set_show_title_buttons(true);
        header.add_css_class("banyux-header");

        let brand_lbl = gtk4::Label::new(Some("BANYUX"));
        brand_lbl.add_css_class("banyux-brand-badge");
        header.pack_start(&brand_lbl);

        let sidebar_btn = gtk4::Button::with_label("Profiles");
        sidebar_btn.set_tooltip_text(Some("Toggle Profiles & Themes Sidebar (Ctrl+Shift+B)"));
        sidebar_btn.add_css_class("banyux-icon-btn");
        header.pack_start(&sidebar_btn);

        let new_tab_btn = gtk4::Button::with_label("+ Tab");
        new_tab_btn.set_tooltip_text(Some("New Terminal Tab (Ctrl+Shift+T)"));
        new_tab_btn.add_css_class("banyux-icon-btn");
        header.pack_start(&new_tab_btn);

        let header_title = gtk4::Label::new(Some("BANYUX Terminal"));
        header_title.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
        header.set_title_widget(Some(&header_title));

        let settings_btn = gtk4::Button::with_label("Settings");
        settings_btn.set_tooltip_text(Some("Terminal Settings"));
        settings_btn.add_css_class("banyux-icon-btn");
        header.pack_end(&settings_btn);

        let palette_btn = gtk4::Button::with_label("Actions");
        palette_btn.set_tooltip_text(Some("Command Palette (Ctrl+Shift+P)"));
        palette_btn.add_css_class("banyux-icon-btn");
        header.pack_end(&palette_btn);

        let find_btn = gtk4::Button::with_label("Find");
        find_btn.set_tooltip_text(Some("Search Scrollback (Ctrl+Shift+F)"));
        find_btn.add_css_class("banyux-icon-btn");
        header.pack_end(&find_btn);

        let split_h_btn = gtk4::Button::with_label("Split H");
        split_h_btn.set_tooltip_text(Some("Split Horizontally Top/Bottom (Ctrl+Shift+O)"));
        split_h_btn.add_css_class("banyux-icon-btn");
        header.pack_end(&split_h_btn);

        let split_v_btn = gtk4::Button::with_label("Split V");
        split_v_btn.set_tooltip_text(Some("Split Vertically Left/Right (Ctrl+Shift+Enter)"));
        split_v_btn.add_css_class("banyux-icon-btn");
        header.pack_end(&split_v_btn);

        window_rc.set_titlebar(Some(&header));

        // Root vertical layout
        let root_vbox = gtk4::Box::new(gtk4::Orientation::Vertical, 0);

        // Optional Quick Toolbar (0px height when hidden so terminal canvas gets full screen space)
        let toolbar_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        toolbar_box.add_css_class("banyux-tab-strip");
        toolbar_box.set_visible(config.show_toolbar);
        let tb_copy_btn = gtk4::Button::with_label("Copy");
        tb_copy_btn.add_css_class("banyux-icon-btn");
        let tb_paste_btn = gtk4::Button::with_label("Paste");
        tb_paste_btn.add_css_class("banyux-icon-btn");
        let tb_clear_btn = gtk4::Button::with_label("Clear Scrollback");
        tb_clear_btn.add_css_class("banyux-icon-btn");
        let tb_zoom_out = gtk4::Button::with_label("A-");
        tb_zoom_out.add_css_class("banyux-icon-btn");
        let tb_zoom_reset = gtk4::Button::with_label("100%");
        tb_zoom_reset.add_css_class("banyux-icon-btn");
        let tb_zoom_in = gtk4::Button::with_label("A+");
        tb_zoom_in.add_css_class("banyux-icon-btn");
        toolbar_box.append(&tb_copy_btn);
        toolbar_box.append(&tb_paste_btn);
        toolbar_box.append(&tb_clear_btn);
        toolbar_box.append(&tb_zoom_out);
        toolbar_box.append(&tb_zoom_reset);
        toolbar_box.append(&tb_zoom_in);
        root_vbox.append(&toolbar_box);

        // Tab Strip
        let tab_strip_outer = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
        tab_strip_outer.add_css_class("banyux-tab-strip");
        tab_strip_outer.set_visible(config.tab_bar_always_visible);

        let tab_strip_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 2);
        let tab_scroller = gtk4::ScrolledWindow::builder()
            .hscrollbar_policy(gtk4::PolicyType::Automatic)
            .vscrollbar_policy(gtk4::PolicyType::Never)
            .hexpand(true)
            .child(&tab_strip_box)
            .build();
        tab_strip_outer.append(&tab_scroller);
        root_vbox.append(&tab_strip_outer);

        // Placeholder slot for Search Bar (wired once Rc<WindowState> exists)
        let search_slot = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        root_vbox.append(&search_slot);

        // Center Content: Optional slim Sidebar (0px width when hidden!) + Terminal Stack
        let content_hbox = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        content_hbox.set_hexpand(true);
        content_hbox.set_vexpand(true);

        let sidebar_vbox = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        sidebar_vbox.set_size_request(172, -1);
        sidebar_vbox.set_hexpand(false);
        sidebar_vbox.set_hexpand_set(true);
        sidebar_vbox.add_css_class("banyux-sidebar");
        sidebar_vbox.set_visible(config.show_sidebar);

        let sidebar_profiles_box = gtk4::Box::new(gtk4::Orientation::Vertical, 5);
        sidebar_vbox.append(&sidebar_profiles_box);
        content_hbox.append(&sidebar_vbox);

        let tab_stack = gtk4::Stack::new();
        tab_stack.set_hhomogeneous(false);
        tab_stack.set_vhomogeneous(false);
        tab_stack.set_transition_type(gtk4::StackTransitionType::None);
        tab_stack.set_hexpand(true);
        tab_stack.set_hexpand_set(true);
        tab_stack.set_vexpand(true);
        tab_stack.set_vexpand_set(true);
        content_hbox.append(&tab_stack);

        root_vbox.append(&content_hbox);

        // Slim Status Bar
        let status_hbox = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        status_hbox.add_css_class("banyux-statusbar");
        let status_left = gtk4::Label::new(Some("Ready"));
        status_left.set_hexpand(true);
        status_left.set_halign(gtk4::Align::Start);
        status_left.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);

        let status_right = gtk4::Label::new(Some("BANYUX Dark"));
        status_right.set_halign(gtk4::Align::End);
        status_right.add_css_class("banyux-status-accent");

        status_hbox.append(&status_left);
        status_hbox.append(&status_right);
        root_vbox.append(&status_hbox);

        window_rc.set_child(Some(&root_vbox));

        // Temporary placeholder search bar before binding Weak<Self>
        let win_weak_holder: Rc<RefCell<Option<Weak<Self>>>> = Rc::new(RefCell::new(None));
        let search_bar = {
            let h1 = Rc::clone(&win_weak_holder);
            let h2 = Rc::clone(&win_weak_holder);
            let h3 = Rc::clone(&win_weak_holder);
            SearchBarWidget::build(SearchBarCallbacks {
                on_query_changed: Rc::new(move |q: String, opts: SearchOptions| {
                    let Some(win) = h1.borrow().as_ref().and_then(Weak::upgrade) else {
                        return Ok((0, None));
                    };
                    let Some(pane) = win.active_pane() else {
                        return Ok((0, None));
                    };
                    if q.is_empty() {
                        pane.clear_search();
                        Ok((0, None))
                    } else {
                        pane.run_search(&q, &opts)
                    }
                }),
                on_step: Rc::new(move |forward: bool| {
                    let Some(win) = h2.borrow().as_ref().and_then(Weak::upgrade) else {
                        return (0, None);
                    };
                    win.active_pane()
                        .map(|p| p.step_search_match(forward))
                        .unwrap_or((0, None))
                }),
                on_close: Rc::new(move || {
                    if let Some(win) = h3.borrow().as_ref().and_then(Weak::upgrade) {
                        if let Some(pane) = win.active_pane() {
                            pane.clear_search();
                            pane.canvas.grab_focus();
                        }
                    }
                }),
            })
        };
        search_slot.append(&search_bar.container);

        let initial_zoom = config.font_size;
        let win_id = NEXT_WIN_ID.fetch_add(1, Ordering::Relaxed);
        let state = Rc::new(Self {
            win_id,
            app: app.clone(),
            window: Rc::clone(&window_rc),
            config_path: cfg_path,
            config: RefCell::new(config),
            config_warnings: RefCell::new(warnings),
            launch_opts: opts,
            header_title,
            toolbar_box,
            sidebar_vbox,
            sidebar_profiles_box,
            tab_strip_outer,
            tab_strip_box,
            search_bar,
            tab_stack,
            status_left,
            status_right,
            tabs: RefCell::new(Vec::new()),
            active_tab_idx: Cell::new(0),
            current_zoom_pt: Cell::new(initial_zoom),
            is_fullscreen: Cell::new(false),
            force_closing: Cell::new(false),
            ipc_server: RefCell::new(None),
        });

        *win_weak_holder.borrow_mut() = Some(Rc::downgrade(&state));
        MAIN_THREAD_WINDOWS.with(|reg| {
            reg.borrow_mut().insert(win_id, Rc::downgrade(&state));
        });

        state.anchor_lifecycle_to_window();
        state.wire_chrome_buttons(
            &sidebar_btn,
            &new_tab_btn,
            &split_v_btn,
            &split_h_btn,
            &find_btn,
            &palette_btn,
            &settings_btn,
            &tb_copy_btn,
            &tb_paste_btn,
            &tb_clear_btn,
            &tb_zoom_out,
            &tb_zoom_reset,
            &tb_zoom_in,
        );
        state.rebuild_sidebar_contents();
        state.sync_ipc_server();
        state.bootstrap_initial_tabs();

        if state.launch_opts.start_maximized {
            window_rc.maximize();
        }
        window_rc.present();
        if let Some(pane) = state.active_pane() {
            pane.canvas.grab_focus();
        }

        state
    }

    fn anchor_lifecycle_to_window(self: &Rc<Self>) {
        // Anchor Rc<WindowState> inside Rc<Cell<Option<Rc<Self>>>> tied to ApplicationWindow so callbacks
        // never drop after activate() returns and never panic on re-entrant RefCell borrow during close!
        let keepalive: Rc<Cell<Option<Rc<Self>>>> = Rc::new(Cell::new(Some(Rc::clone(self))));

        {
            let weak_self = Rc::downgrade(self);
            let ka_close = Rc::clone(&keepalive);
            self.window.connect_close_request(move |_win| {
                if let Some(st) = weak_self.upgrade() {
                    if !st.force_closing.get() {
                        let confirm = st.config.borrow().confirm_close_running_process;
                        let any_running = st
                            .tabs
                            .borrow()
                            .iter()
                            .any(|t| t.has_any_active_foreground_process());
                        if confirm && any_running {
                            st.prompt_confirm_close_window();
                            return glib::Propagation::Stop;
                        }
                    }
                    st.maybe_save_session_on_exit();
                }

                let ka_idle = Rc::clone(&ka_close);
                glib::idle_add_local_once(move || {
                    let _ = ka_idle.take();
                });
                glib::Propagation::Proceed
            });
        }

        {
            let ka_destroy = Rc::clone(&keepalive);
            self.window.connect_destroy(move |_| {
                let _ = ka_destroy.take();
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn wire_chrome_buttons(
        self: &Rc<Self>,
        sidebar_btn: &gtk4::Button,
        new_tab_btn: &gtk4::Button,
        split_v_btn: &gtk4::Button,
        split_h_btn: &gtk4::Button,
        find_btn: &gtk4::Button,
        palette_btn: &gtk4::Button,
        settings_btn: &gtk4::Button,
        tb_copy_btn: &gtk4::Button,
        tb_paste_btn: &gtk4::Button,
        tb_clear_btn: &gtk4::Button,
        tb_zoom_out: &gtk4::Button,
        tb_zoom_reset: &gtk4::Button,
        tb_zoom_in: &gtk4::Button,
    ) {
        let bind = |btn: &gtk4::Button, action: ShortcutAction| {
            let weak = Rc::downgrade(self);
            btn.connect_clicked(move |_| {
                if let Some(st) = weak.upgrade() {
                    st.execute_shortcut(action);
                }
            });
        };

        bind(sidebar_btn, ShortcutAction::ToggleSidebar);
        bind(new_tab_btn, ShortcutAction::NewTab);
        bind(split_v_btn, ShortcutAction::SplitVertical);
        bind(split_h_btn, ShortcutAction::SplitHorizontal);
        bind(find_btn, ShortcutAction::Search);
        bind(palette_btn, ShortcutAction::CommandPalette);
        bind(settings_btn, ShortcutAction::OpenSettings);
        bind(tb_copy_btn, ShortcutAction::Copy);
        bind(tb_paste_btn, ShortcutAction::Paste);
        bind(tb_clear_btn, ShortcutAction::ClearScrollback);
        bind(tb_zoom_out, ShortcutAction::ZoomOut);
        bind(tb_zoom_reset, ShortcutAction::ZoomReset);
        bind(tb_zoom_in, ShortcutAction::ZoomIn);
    }

    fn bootstrap_initial_tabs(self: &Rc<Self>) {
        let should_restore = self.config.borrow().restore_session_layout
            && self.launch_opts.direct_command.is_none()
            && self.launch_opts.working_directory.is_none()
            && self.launch_opts.profile.is_none();

        if should_restore {
            if let Some(saved) = SavedSession::load_from_path(&SavedSession::default_session_path())
            {
                if self.restore_from_saved_session(&saved) {
                    return;
                }
            }
        }

        let profile_name = self
            .launch_opts
            .profile
            .clone()
            .unwrap_or_else(|| self.config.borrow().active_profile.clone());
        let cwd_opt = self.launch_opts.working_directory.clone();
        let direct_cmd = self.launch_opts.direct_command.clone();
        let is_default_shell = direct_cmd.is_none();
        let created =
            self.create_new_tab(cwd_opt.as_deref(), Some(&profile_name), direct_cmd, None);
        if is_default_shell && self.config.borrow().show_system_info {
            if let Ok(idx) = created {
                self.show_startup_banner(idx);
            }
        }
    }

    /// Prints the BANYUX logo + system details into the first pane of a new window.
    /// Rendered locally by the emulator, never typed into the shell.
    fn show_startup_banner(self: &Rc<Self>, tab_idx: usize) {
        let pane = self
            .tabs
            .borrow()
            .get(tab_idx)
            .and_then(|tab| tab.active_pane());
        let Some(pane) = pane else {
            return;
        };
        let label = format!("BANYUX Terminal {}", env!("CARGO_PKG_VERSION"));
        let info = SystemInfo::collect(&label);
        let banner = sysinfo::render(&info, &RenderOptions::embedded(STARTUP_BANNER_COLS));
        pane.print_local(&banner);
    }

    fn restore_from_saved_session(self: &Rc<Self>, saved: &SavedSession) -> bool {
        let mut created_any = false;
        for saved_tab in &saved.tabs {
            if self.restore_single_saved_tab(saved_tab).is_ok() {
                created_any = true;
            }
        }
        if created_any {
            let count = self.tabs.borrow().len();
            self.switch_to_tab(saved.active_tab.min(count.saturating_sub(1)));
        }
        created_any
    }

    fn restore_single_saved_tab(
        self: &Rc<Self>,
        saved_tab: &terminal_core::session::SavedTabSession,
    ) -> Result<(), String> {
        let mut leaves = Vec::<(Option<String>, Option<String>)>::new();
        collect_saved_leaves(&saved_tab.root, &mut leaves);
        let Some((first_cwd, first_prof)) = leaves.first() else {
            return Err("Empty saved tab".into());
        };

        let tab_idx = self.create_new_tab(
            first_cwd.as_deref(),
            first_prof.as_deref(),
            None,
            saved_tab.custom_title.then(|| saved_tab.title.clone()),
        )?;

        if let SavedPaneLayout::Split { axis, second, .. } = &saved_tab.root {
            let mut second_leaves = Vec::new();
            collect_saved_leaves(second, &mut second_leaves);
            for (cwd, prof) in second_leaves {
                let _ = self.split_tab_active_pane(tab_idx, *axis, cwd.as_deref(), prof.as_deref());
            }
        }
        Ok(())
    }

    fn make_pane_callbacks(self: &Rc<Self>) -> PaneCallbacks {
        let w1 = Rc::downgrade(self);
        let w2 = Rc::downgrade(self);
        let w3 = Rc::downgrade(self);
        let w4 = Rc::downgrade(self);
        let w5 = Rc::downgrade(self);

        PaneCallbacks {
            on_shortcut: Rc::new(move |key, mods| {
                w1.upgrade()
                    .and_then(|win| win.config.borrow().resolve_shortcut(key, mods))
            }),
            on_dispatch_shortcut: Rc::new(move |action| {
                if let Some(win) = w2.upgrade() {
                    win.execute_shortcut(action);
                }
            }),
            on_focus_pane: Rc::new(move |pane_id| {
                if let Some(win) = w3.upgrade() {
                    win.mark_pane_focused(pane_id);
                }
            }),
            on_meta_changed: Rc::new(move || {
                if let Some(win) = w4.upgrade() {
                    win.refresh_tab_strip_and_statusbar();
                }
            }),
            on_context_action: Rc::new(move |pane_id, ctx_act| {
                if let Some(win) = w5.upgrade() {
                    win.mark_pane_focused(pane_id);
                    match ctx_act {
                        PaneContextAction::SplitVertical => {
                            win.execute_shortcut(ShortcutAction::SplitVertical);
                        }
                        PaneContextAction::SplitHorizontal => {
                            win.execute_shortcut(ShortcutAction::SplitHorizontal);
                        }
                        PaneContextAction::ClosePane => {
                            win.execute_shortcut(ShortcutAction::ClosePane);
                        }
                        PaneContextAction::Search => {
                            win.execute_shortcut(ShortcutAction::Search);
                        }
                        PaneContextAction::ClearScrollback => {
                            win.execute_shortcut(ShortcutAction::ClearScrollback);
                        }
                        PaneContextAction::OpenSettings => {
                            win.execute_shortcut(ShortcutAction::OpenSettings);
                        }
                    }
                }
            }),
            parent_window: Rc::downgrade(&self.window),
        }
    }

    fn build_spawn_spec(
        &self,
        cwd_override: Option<&str>,
        profile_name: Option<&str>,
        direct_command: Option<Vec<String>>,
        allow_profile_startup_cmd: bool,
    ) -> (SpawnSpec, String) {
        let cfg = self.config.borrow();
        let chosen_prof_name = profile_name
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&cfg.active_profile);
        let prof_opt = cfg.profile_by_name(chosen_prof_name);
        let resolved_prof_name = prof_opt
            .map(|p| p.name.clone())
            .unwrap_or_else(|| "Default".to_string());

        let configured_shell = prof_opt
            .map(|p| p.shell.as_str())
            .filter(|s| !s.trim().is_empty())
            .or_else(|| (!cfg.shell.trim().is_empty()).then_some(cfg.shell.as_str()));

        let configured_cwd = cwd_override
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                prof_opt
                    .map(|p| p.working_directory.as_str())
                    .filter(|s| !s.trim().is_empty())
            })
            .or_else(|| {
                (!cfg.working_directory.trim().is_empty()).then_some(cfg.working_directory.as_str())
            });

        let (program, args) = if let Some(cmd_vec) = direct_command.filter(|v| !v.is_empty()) {
            (cmd_vec[0].clone(), cmd_vec[1..].to_vec())
        } else if allow_profile_startup_cmd && prof_opt.is_some_and(|p| !p.startup_args.is_empty())
        {
            let sa = &prof_opt.map(|p| p.startup_args.clone()).unwrap_or_default();
            (sa[0].clone(), sa[1..].to_vec())
        } else {
            (resolve_user_shell(configured_shell), Vec::new())
        };

        let mut env_overrides = cfg.env.clone();
        if let Some(prof) = prof_opt {
            for (k, v) in &prof.env {
                env_overrides.insert(k.clone(), v.clone());
            }
        }

        let spec = SpawnSpec {
            program,
            args,
            cwd: resolve_working_directory(configured_cwd),
            env_overrides,
            cols: 100,
            rows: 30,
            pixel_width: 0,
            pixel_height: 0,
        };
        (spec, resolved_prof_name)
    }

    pub fn create_new_tab(
        self: &Rc<Self>,
        cwd_override: Option<&str>,
        profile_name: Option<&str>,
        direct_command: Option<Vec<String>>,
        custom_title: Option<String>,
    ) -> Result<usize, String> {
        let (spec, prof_name) = self.build_spawn_spec(
            cwd_override,
            profile_name,
            direct_command,
            profile_name.is_some(),
        );
        let callbacks = self.make_pane_callbacks();
        let pane = {
            let cfg = self.config.borrow();
            TerminalPane::spawn(&spec, &cfg, prof_name, callbacks)?
        };
        pane.apply_config(&self.config.borrow(), Some(self.current_zoom_pt.get()));

        let mut tab = TerminalTab::new(Rc::clone(&pane));
        tab.custom_title = custom_title;

        self.tab_stack
            .add_named(&tab.container, Some(&tab.stack_name));
        let idx = {
            let mut tabs = self.tabs.borrow_mut();
            tabs.push(tab);
            tabs.len() - 1
        };

        self.switch_to_tab(idx);
        pane.canvas.grab_focus();
        Ok(idx)
    }

    pub fn split_tab_active_pane(
        self: &Rc<Self>,
        tab_idx: usize,
        axis: SplitAxis,
        cwd_override: Option<&str>,
        profile_override: Option<&str>,
    ) -> Result<(), String> {
        let (target_pane_id, inherited_cwd, inherited_prof) = {
            let tabs = self.tabs.borrow();
            let Some(tab) = tabs.get(tab_idx) else {
                return Err("No active tab".into());
            };
            let Some(active) = tab.active_pane() else {
                return Err("No active pane".into());
            };
            let cwd = active
                .current_cwd()
                .map(|p| p.to_string_lossy().into_owned());
            let prof = active
                .inner
                .try_borrow()
                .ok()
                .map(|s| s.profile_name.clone());
            (active.id, cwd, prof)
        };

        let effective_cwd = cwd_override.or(inherited_cwd.as_deref());
        let effective_prof = profile_override.or(inherited_prof.as_deref());
        let (spec, prof_name) = self.build_spawn_spec(effective_cwd, effective_prof, None, false);
        let callbacks = self.make_pane_callbacks();
        let new_pane = {
            let cfg = self.config.borrow();
            TerminalPane::spawn(&spec, &cfg, prof_name, callbacks)?
        };
        new_pane.apply_config(&self.config.borrow(), Some(self.current_zoom_pt.get()));

        {
            let mut tabs = self.tabs.borrow_mut();
            if let Some(tab) = tabs.get_mut(tab_idx) {
                tab.split_pane(target_pane_id, axis, Rc::clone(&new_pane));
            }
        }
        new_pane.canvas.grab_focus();
        self.refresh_tab_strip_and_statusbar();
        Ok(())
    }

    pub fn switch_to_tab(self: &Rc<Self>, index: usize) {
        let stack_name_opt = {
            let tabs = self.tabs.borrow();
            if index >= tabs.len() {
                return;
            }
            self.active_tab_idx.set(index);
            Some(tabs[index].stack_name.clone())
        };
        if let Some(name) = stack_name_opt {
            self.tab_stack.set_visible_child_name(&name);
        }
        self.refresh_tab_strip_and_statusbar();
        if let Some(pane) = self.active_pane() {
            pane.canvas.grab_focus();
            pane.canvas.queue_draw();
        }
    }

    pub fn active_pane(&self) -> Option<Rc<TerminalPane>> {
        let tabs = self.tabs.borrow();
        tabs.get(self.active_tab_idx.get())
            .and_then(TerminalTab::active_pane)
    }

    pub fn mark_pane_focused(self: &Rc<Self>, pane_id: u64) {
        {
            let Ok(mut tabs) = self.tabs.try_borrow_mut() else {
                return;
            };
            let cur = self.active_tab_idx.get();
            if let Some(tab) = tabs.get_mut(cur) {
                tab.set_active_pane(pane_id);
            }
        }
        self.refresh_tab_strip_and_statusbar();
    }

    pub fn request_close_tab(self: &Rc<Self>, tab_idx: usize, force: bool) {
        let needs_confirm = {
            let tabs = self.tabs.borrow();
            let Some(tab) = tabs.get(tab_idx) else {
                return;
            };
            !force
                && self.config.borrow().confirm_close_running_process
                && tab.has_any_active_foreground_process()
        };

        if needs_confirm {
            let weak = Rc::downgrade(self);
            self.show_process_confirm_dialog(
                "A foreground command is still running in this tab. Terminate it and close the tab?",
                move || {
                    if let Some(st) = weak.upgrade() {
                        st.request_close_tab(tab_idx, true);
                    }
                },
            );
            return;
        }

        let (removed_container, should_close_window) = {
            let mut tabs = self.tabs.borrow_mut();
            if tab_idx >= tabs.len() {
                return;
            }
            let removed = tabs.remove(tab_idx);
            (removed.container, tabs.is_empty())
        };
        self.tab_stack.remove(&removed_container);

        if should_close_window {
            self.force_closing.set(true);
            self.window.close();
            return;
        }

        let new_len = self.tabs.borrow().len();
        let next_idx = self.active_tab_idx.get().min(new_len - 1);
        self.switch_to_tab(next_idx);
    }

    pub fn request_close_active_pane(self: &Rc<Self>, force: bool) {
        let cur_tab = self.active_tab_idx.get();
        let (pane_id, pane_count, running) = {
            let tabs = self.tabs.borrow();
            let Some(tab) = tabs.get(cur_tab) else {
                return;
            };
            let Some(pane) = tab.active_pane() else {
                return;
            };
            (
                pane.id,
                tab.panes().len(),
                pane.has_active_foreground_process(),
            )
        };

        if pane_count <= 1 {
            self.request_close_tab(cur_tab, force);
            return;
        }

        if !force && self.config.borrow().confirm_close_running_process && running {
            let weak = Rc::downgrade(self);
            self.show_process_confirm_dialog(
                "A foreground command is still running in this split pane. Close it anyway?",
                move || {
                    if let Some(st) = weak.upgrade() {
                        st.request_close_active_pane(true);
                    }
                },
            );
            return;
        }

        let (still_has_panes, focus_target) = {
            let mut tabs = self.tabs.borrow_mut();
            tabs.get_mut(cur_tab)
                .map(|t| t.close_pane(pane_id))
                .unwrap_or((false, None))
        };
        if let Some(target) = focus_target {
            target.canvas.grab_focus();
        }
        if !still_has_panes {
            self.request_close_tab(cur_tab, true);
        } else {
            self.refresh_tab_strip_and_statusbar();
        }
    }

    pub fn reorder_tab(self: &Rc<Self>, from_idx: usize, to_idx: usize) {
        {
            let mut tabs = self.tabs.borrow_mut();
            if from_idx >= tabs.len() || to_idx >= tabs.len() || from_idx == to_idx {
                return;
            }
            let item = tabs.remove(from_idx);
            tabs.insert(to_idx, item);
        }
        self.switch_to_tab(to_idx);
    }

    pub fn duplicate_tab(self: &Rc<Self>, tab_idx: usize) {
        let (cwd, prof) = {
            let tabs = self.tabs.borrow();
            let Some(tab) = tabs.get(tab_idx) else {
                return;
            };
            let cwd = tab
                .active_pane()
                .and_then(|p| p.current_cwd())
                .map(|p| p.to_string_lossy().into_owned());
            let prof = tab
                .active_pane()
                .and_then(|p| p.inner.try_borrow().ok().map(|s| s.profile_name.clone()));
            (cwd, prof)
        };
        let _ = self.create_new_tab(cwd.as_deref(), prof.as_deref(), None, None);
    }

    pub fn prompt_rename_tab(self: &Rc<Self>, tab_idx: usize) {
        let initial = {
            let tabs = self.tabs.borrow();
            let Some(t) = tabs.get(tab_idx) else {
                return;
            };
            t.custom_title
                .clone()
                .unwrap_or_else(|| t.effective_title())
        };

        let dlg = gtk4::Window::builder()
            .title("Rename Tab")
            .transient_for(self.window.as_ref())
            .modal(true)
            .default_width(360)
            .resizable(false)
            .build();
        dlg.add_css_class("banyux-dialog");

        let vbox = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
        vbox.set_margin_top(14);
        vbox.set_margin_bottom(14);
        vbox.set_margin_start(14);
        vbox.set_margin_end(14);

        let entry = gtk4::Entry::builder()
            .placeholder_text("Leave empty to follow shell title")
            .text(&initial)
            .build();
        vbox.append(&entry);

        let btns = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        btns.set_halign(gtk4::Align::End);
        let cancel = gtk4::Button::with_label("Cancel");
        cancel.add_css_class("banyux-icon-btn");
        let save = gtk4::Button::with_label("Apply");
        save.add_css_class("banyux-primary-btn");
        btns.append(&cancel);
        btns.append(&save);
        vbox.append(&btns);

        {
            let d = dlg.clone();
            cancel.connect_clicked(move |_| d.close());
        }
        let commit = {
            let weak = Rc::downgrade(self);
            let d = dlg.clone();
            let e = entry.clone();
            Rc::new(move || {
                let txt = e.text().trim().to_string();
                if let Some(st) = weak.upgrade() {
                    if let Some(t) = st.tabs.borrow_mut().get_mut(tab_idx) {
                        t.custom_title = (!txt.is_empty()).then_some(txt);
                    }
                    st.refresh_tab_strip_and_statusbar();
                }
                d.close();
            })
        };
        {
            let c = Rc::clone(&commit);
            save.connect_clicked(move |_| c());
        }
        {
            let c = Rc::clone(&commit);
            entry.connect_activate(move |_| c());
        }

        dlg.set_child(Some(&vbox));
        dlg.present();
        entry.grab_focus();
    }

    pub fn execute_shortcut(self: &Rc<Self>, action: ShortcutAction) {
        match action {
            ShortcutAction::NewTab => {
                let cwd = self
                    .active_pane()
                    .and_then(|p| p.current_cwd())
                    .map(|p| p.to_string_lossy().into_owned());
                let _ = self.create_new_tab(cwd.as_deref(), None, None, None);
            }
            ShortcutAction::CloseTab => {
                self.request_close_tab(self.active_tab_idx.get(), false);
            }
            ShortcutAction::NextTab => {
                let len = self.tabs.borrow().len();
                if len > 1 {
                    self.switch_to_tab((self.active_tab_idx.get() + 1) % len);
                }
            }
            ShortcutAction::PrevTab => {
                let len = self.tabs.borrow().len();
                if len > 1 {
                    let cur = self.active_tab_idx.get();
                    self.switch_to_tab(if cur == 0 { len - 1 } else { cur - 1 });
                }
            }
            ShortcutAction::Copy => {
                if let Some(p) = self.active_pane() {
                    p.copy_selection();
                }
            }
            ShortcutAction::Paste => {
                if let Some(p) = self.active_pane() {
                    p.paste_from_clipboard(Some(self.window.as_ref()));
                }
            }
            ShortcutAction::Search => {
                self.search_bar.open_and_focus();
            }
            ShortcutAction::ZoomIn => {
                self.apply_zoom_delta(Some(1.0));
            }
            ShortcutAction::ZoomOut => {
                self.apply_zoom_delta(Some(-1.0));
            }
            ShortcutAction::ZoomReset => {
                self.apply_zoom_delta(None);
            }
            ShortcutAction::SplitVertical => {
                let _ = self.split_tab_active_pane(
                    self.active_tab_idx.get(),
                    SplitAxis::Vertical,
                    None,
                    None,
                );
            }
            ShortcutAction::SplitHorizontal => {
                let _ = self.split_tab_active_pane(
                    self.active_tab_idx.get(),
                    SplitAxis::Horizontal,
                    None,
                    None,
                );
            }
            ShortcutAction::ClosePane => {
                self.request_close_active_pane(false);
            }
            ShortcutAction::FocusNextPane => {
                let cur = self.active_tab_idx.get();
                let next_pane = {
                    let mut tabs = self.tabs.borrow_mut();
                    tabs.get_mut(cur).and_then(TerminalTab::focus_next_pane)
                };
                if let Some(p) = next_pane {
                    p.canvas.grab_focus();
                }
                self.refresh_tab_strip_and_statusbar();
            }
            ShortcutAction::NewWindow => {
                let mut opts = self.launch_opts.clone();
                opts.direct_command = None;
                opts.force_ipc_listen = false;
                let _ = Self::build_and_present(&self.app, opts);
            }
            ShortcutAction::CommandPalette => {
                let cfg_snapshot = self.config.borrow().clone();
                let weak = Rc::downgrade(self);
                show_command_palette(self.window.as_ref(), &cfg_snapshot, move |cmd| {
                    let Some(st) = weak.upgrade() else {
                        return;
                    };
                    match cmd {
                        PaletteCommand::Action(act) => st.execute_shortcut(act),
                        PaletteCommand::SwitchTheme(theme_name) => {
                            st.switch_theme(&theme_name);
                        }
                        PaletteCommand::LaunchProfile(prof_name) => {
                            let _ = st.create_new_tab(None, Some(&prof_name), None, None);
                        }
                        PaletteCommand::RenameActiveTab => {
                            st.prompt_rename_tab(st.active_tab_idx.get());
                        }
                        PaletteCommand::DuplicateActiveTab => {
                            st.duplicate_tab(st.active_tab_idx.get());
                        }
                    }
                });
            }
            ShortcutAction::OpenSettings => {
                let cfg_snapshot = self.config.borrow().clone();
                let weak = Rc::downgrade(self);
                show_settings_window(self.window.as_ref(), &cfg_snapshot, move |updated_cfg| {
                    if let Some(st) = weak.upgrade() {
                        st.apply_updated_config(updated_cfg, Vec::new());
                    }
                });
            }
            ShortcutAction::ReloadConfig => {
                let report = if self.config_path.exists() {
                    TerminalConfig::load_from_path(&self.config_path)
                } else {
                    ConfigLoadReport {
                        config: TerminalConfig::default(),
                        warnings: Vec::new(),
                    }
                };
                self.apply_updated_config(report.config, report.warnings);
            }
            ShortcutAction::ClearScrollback => {
                if let Some(p) = self.active_pane() {
                    p.clear_scrollback();
                }
            }
            ShortcutAction::ToggleSidebar => {
                let cur = self.sidebar_vbox.is_visible();
                self.sidebar_vbox.set_visible(!cur);
                if cur {
                    if let Some(p) = self.active_pane() {
                        p.canvas.grab_focus();
                    }
                }
            }
            ShortcutAction::ToggleFullscreen => {
                if self.is_fullscreen.get() {
                    self.window.unfullscreen();
                    self.is_fullscreen.set(false);
                } else {
                    self.window.fullscreen();
                    self.is_fullscreen.set(true);
                }
            }
            ShortcutAction::ScrollPageUp => {
                if let Some(p) = self.active_pane() {
                    if let Ok(mut st) = p.inner.try_borrow_mut() {
                        let page = (st.emulator.screen.rows() as isize)
                            .saturating_sub(2)
                            .max(1);
                        st.emulator.screen.scroll_viewport_delta(page);
                    }
                    p.canvas.queue_draw();
                }
            }
            ShortcutAction::ScrollPageDown => {
                if let Some(p) = self.active_pane() {
                    if let Ok(mut st) = p.inner.try_borrow_mut() {
                        let page = (st.emulator.screen.rows() as isize)
                            .saturating_sub(2)
                            .max(1);
                        st.emulator.screen.scroll_viewport_delta(-page);
                    }
                    p.canvas.queue_draw();
                }
            }
            ShortcutAction::ScrollToTop => {
                if let Some(p) = self.active_pane() {
                    if let Ok(mut st) = p.inner.try_borrow_mut() {
                        st.emulator.screen.scroll_to_top();
                    }
                    p.canvas.queue_draw();
                }
            }
            ShortcutAction::ScrollToBottom => {
                if let Some(p) = self.active_pane() {
                    if let Ok(mut st) = p.inner.try_borrow_mut() {
                        st.emulator.screen.scroll_to_bottom();
                    }
                    p.canvas.queue_draw();
                }
            }
        }
    }

    pub fn switch_theme(self: &Rc<Self>, theme_name: &str) {
        let updated = {
            let mut cfg = self.config.borrow_mut();
            cfg.theme = theme_name.to_string();
            for p in &mut cfg.profiles {
                if p.name == "Default" {
                    p.theme = theme_name.to_string();
                }
            }
            let _ = cfg.save_to_path(&self.config_path);
            cfg.clone()
        };
        self.apply_updated_config(updated, Vec::new());
    }

    fn apply_zoom_delta(self: &Rc<Self>, delta: Option<f64>) {
        let base_pt = self.config.borrow().font_size;
        let next_pt = match delta {
            Some(d) => (self.current_zoom_pt.get() + d).clamp(6.0, 36.0),
            None => base_pt,
        };
        self.current_zoom_pt.set(next_pt);
        let panes: Vec<Rc<TerminalPane>> = self
            .tabs
            .borrow()
            .iter()
            .flat_map(TerminalTab::panes)
            .collect();
        for p in panes {
            let _ = p.adjust_font_zoom(None, next_pt);
        }
        self.refresh_tab_strip_and_statusbar();
    }

    pub fn apply_updated_config(self: &Rc<Self>, updated: TerminalConfig, warnings: Vec<String>) {
        self.current_zoom_pt.set(updated.font_size);
        self.toolbar_box.set_visible(updated.show_toolbar);
        *self.config.borrow_mut() = updated.clone();
        *self.config_warnings.borrow_mut() = warnings;

        let panes: Vec<Rc<TerminalPane>> = self
            .tabs
            .borrow()
            .iter()
            .flat_map(TerminalTab::panes)
            .collect();
        for p in panes {
            p.apply_config(&updated, Some(updated.font_size));
        }

        self.rebuild_sidebar_contents();
        self.sync_ipc_server();
        self.refresh_tab_strip_and_statusbar();
    }

    fn rebuild_sidebar_contents(self: &Rc<Self>) {
        while let Some(child) = self.sidebar_profiles_box.first_child() {
            self.sidebar_profiles_box.remove(&child);
        }

        let prof_hdr = gtk4::Label::new(Some("PROFILES"));
        prof_hdr.set_halign(gtk4::Align::Start);
        prof_hdr.add_css_class("banyux-section-title");
        self.sidebar_profiles_box.append(&prof_hdr);

        let profiles = self.config.borrow().profiles.clone();
        for prof in profiles {
            let btn = gtk4::Button::with_label(&prof.name);
            btn.add_css_class("banyux-profile-row");
            let weak = Rc::downgrade(self);
            let p_name = prof.name.clone();
            btn.connect_clicked(move |_| {
                if let Some(st) = weak.upgrade() {
                    let _ = st.create_new_tab(None, Some(&p_name), None, None);
                }
            });
            self.sidebar_profiles_box.append(&btn);
        }

        let theme_hdr = gtk4::Label::new(Some("COLOR THEMES"));
        theme_hdr.set_halign(gtk4::Align::Start);
        theme_hdr.set_margin_top(10);
        theme_hdr.add_css_class("banyux-section-title");
        self.sidebar_profiles_box.append(&theme_hdr);

        for &theme_name in ColorTheme::built_in_names() {
            let btn = gtk4::Button::with_label(theme_name);
            btn.add_css_class("banyux-profile-row");
            let weak = Rc::downgrade(self);
            let t_str = theme_name.to_string();
            btn.connect_clicked(move |_| {
                if let Some(st) = weak.upgrade() {
                    st.switch_theme(&t_str);
                }
            });
            self.sidebar_profiles_box.append(&btn);
        }

        let sess_hdr = gtk4::Label::new(Some("SESSION LAYOUT"));
        sess_hdr.set_halign(gtk4::Align::Start);
        sess_hdr.set_margin_top(10);
        sess_hdr.add_css_class("banyux-section-title");
        self.sidebar_profiles_box.append(&sess_hdr);

        let save_sess_btn = gtk4::Button::with_label("Save Current Layout");
        save_sess_btn.add_css_class("banyux-profile-row");
        {
            let weak = Rc::downgrade(self);
            save_sess_btn.connect_clicked(move |_| {
                if let Some(st) = weak.upgrade() {
                    st.save_current_session_now();
                }
            });
        }
        self.sidebar_profiles_box.append(&save_sess_btn);
    }

    pub fn refresh_tab_strip_and_statusbar(self: &Rc<Self>) {
        while let Some(child) = self.tab_strip_box.first_child() {
            self.tab_strip_box.remove(&child);
        }

        let cur_idx = self.active_tab_idx.get();
        let tab_summaries: Vec<(usize, String)> = {
            let tabs = self.tabs.borrow();
            tabs.iter()
                .enumerate()
                .map(|(i, t)| (i, t.effective_title()))
                .collect()
        };

        let show_strip = self.config.borrow().tab_bar_always_visible || tab_summaries.len() > 1;
        self.tab_strip_outer.set_visible(show_strip);

        for (idx, title) in &tab_summaries {
            let pill = gtk4::Box::new(gtk4::Orientation::Horizontal, 2);
            pill.add_css_class("banyux-tab-pill");
            if *idx == cur_idx {
                pill.add_css_class("active-tab");
            }

            let btn = gtk4::Button::with_label(title);
            btn.add_css_class("banyux-tab-btn");
            {
                let weak = Rc::downgrade(self);
                let target = *idx;
                btn.connect_clicked(move |_| {
                    if let Some(st) = weak.upgrade() {
                        st.switch_to_tab(target);
                    }
                });
            }

            // Right-click tab context menu (Rename, Duplicate, Move Left/Right, Close)
            {
                let rclick = gtk4::GestureClick::new();
                rclick.set_button(3);
                let weak = Rc::downgrade(self);
                let target = *idx;
                let total_tabs = tab_summaries.len();
                let pill_ref = pill.clone();
                rclick.connect_pressed(move |_, _, x, y| {
                    let Some(st) = weak.upgrade() else {
                        return;
                    };
                    st.show_tab_context_popover(&pill_ref, x, y, target, total_tabs);
                });
                pill.add_controller(rclick);
            }

            let close_btn = gtk4::Button::with_label("x");
            close_btn.add_css_class("banyux-tab-close");
            close_btn.set_tooltip_text(Some("Close Tab"));
            {
                let weak = Rc::downgrade(self);
                let target = *idx;
                close_btn.connect_clicked(move |_| {
                    if let Some(st) = weak.upgrade() {
                        st.request_close_tab(target, false);
                    }
                });
            }

            pill.append(&btn);
            pill.append(&close_btn);
            self.tab_strip_box.append(&pill);
        }

        // Update Header Title & Status Bar
        let active_title = tab_summaries
            .get(cur_idx)
            .map(|(_, t)| t.clone())
            .unwrap_or_else(|| "BANYUX Terminal".into());
        self.header_title
            .set_text(&format!("{active_title} - BANYUX Terminal"));
        self.window
            .set_title(Some(&format!("{active_title} - BANYUX Terminal")));

        let (cwd_str, pane_count, prof_str) = {
            let tabs = self.tabs.borrow();
            if let Some(tab) = tabs.get(cur_idx) {
                let p_count = tab.panes().len();
                let active_p = tab.active_pane();
                let cwd = active_p
                    .as_ref()
                    .and_then(|p| p.current_cwd())
                    .map(|p| shorten_home(&p.to_string_lossy()))
                    .unwrap_or_else(|| "~".into());
                let prof = active_p
                    .and_then(|p| p.inner.try_borrow().ok().map(|s| s.profile_name.clone()))
                    .unwrap_or_else(|| "Default".into());
                (cwd, p_count, prof)
            } else {
                ("~".into(), 1, "Default".into())
            }
        };

        let warn_count = self.config_warnings.borrow().len();
        let left_status = if warn_count > 0 {
            format!("{cwd_str}  ·  {warn_count} config warning(s) recovered")
        } else {
            cwd_str
        };
        self.status_left.set_text(&left_status);

        let theme_name = self.config.borrow().theme.clone();
        let zoom_pt = self.current_zoom_pt.get();
        let pane_word = if pane_count == 1 { "pane" } else { "panes" };
        self.status_right.set_text(&format!(
            "{prof_str}  ·  {theme_name}  ·  {zoom_pt:.1}pt  ·  {pane_count} {pane_word}"
        ));
    }

    fn show_tab_context_popover(
        self: &Rc<Self>,
        anchor: &gtk4::Box,
        x: f64,
        y: f64,
        tab_idx: usize,
        total_tabs: usize,
    ) {
        let pop = gtk4::Popover::new();
        pop.set_parent(anchor);
        pop.set_has_arrow(false);
        pop.set_pointing_to(Some(&gtk4::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));

        let vbox = gtk4::Box::new(gtk4::Orientation::Vertical, 3);
        vbox.set_margin_top(6);
        vbox.set_margin_bottom(6);
        vbox.set_margin_start(6);
        vbox.set_margin_end(6);

        let add = |label: &str, sensitive: bool| -> gtk4::Button {
            let b = gtk4::Button::with_label(label);
            b.add_css_class("banyux-tab-btn");
            b.set_sensitive(sensitive);
            vbox.append(&b);
            b
        };

        let rename_b = add("Rename Tab", true);
        {
            let w = Rc::downgrade(self);
            let p = pop.clone();
            rename_b.connect_clicked(move |_| {
                p.popdown();
                if let Some(st) = w.upgrade() {
                    st.prompt_rename_tab(tab_idx);
                }
            });
        }

        let dup_b = add("Duplicate Tab Session", true);
        {
            let w = Rc::downgrade(self);
            let p = pop.clone();
            dup_b.connect_clicked(move |_| {
                p.popdown();
                if let Some(st) = w.upgrade() {
                    st.duplicate_tab(tab_idx);
                }
            });
        }

        let left_b = add("Move Tab Left", tab_idx > 0);
        {
            let w = Rc::downgrade(self);
            let p = pop.clone();
            left_b.connect_clicked(move |_| {
                p.popdown();
                if let Some(st) = w.upgrade() {
                    st.reorder_tab(tab_idx, tab_idx.saturating_sub(1));
                }
            });
        }

        let right_b = add("Move Tab Right", tab_idx + 1 < total_tabs);
        {
            let w = Rc::downgrade(self);
            let p = pop.clone();
            right_b.connect_clicked(move |_| {
                p.popdown();
                if let Some(st) = w.upgrade() {
                    st.reorder_tab(tab_idx, tab_idx + 1);
                }
            });
        }

        let close_b = add("Close Tab", true);
        {
            let w = Rc::downgrade(self);
            let p = pop.clone();
            close_b.connect_clicked(move |_| {
                p.popdown();
                if let Some(st) = w.upgrade() {
                    st.request_close_tab(tab_idx, false);
                }
            });
        }

        pop.connect_closed(|p| p.unparent());
        pop.set_child(Some(&vbox));
        pop.popup();
    }

    fn show_process_confirm_dialog<F>(&self, message: &str, on_confirm: F)
    where
        F: Fn() + 'static,
    {
        let dlg = gtk4::Window::builder()
            .title("Active Process Running")
            .transient_for(self.window.as_ref())
            .modal(true)
            .default_width(420)
            .resizable(false)
            .build();
        dlg.add_css_class("banyux-dialog");

        let vbox = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
        vbox.set_margin_top(16);
        vbox.set_margin_bottom(16);
        vbox.set_margin_start(16);
        vbox.set_margin_end(16);

        let lbl = gtk4::Label::new(Some(message));
        lbl.set_wrap(true);
        lbl.set_xalign(0.0);
        vbox.append(&lbl);

        let btns = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        btns.set_halign(gtk4::Align::End);
        let cancel = gtk4::Button::with_label("Cancel");
        cancel.add_css_class("banyux-icon-btn");
        let confirm = gtk4::Button::with_label("Close Anyway");
        confirm.add_css_class("banyux-danger-btn");

        {
            let d = dlg.clone();
            cancel.connect_clicked(move |_| d.close());
        }
        {
            let d = dlg.clone();
            confirm.connect_clicked(move |_| {
                d.close();
                on_confirm();
            });
        }

        btns.append(&cancel);
        btns.append(&confirm);
        vbox.append(&btns);
        dlg.set_child(Some(&vbox));
        dlg.present();
    }

    fn prompt_confirm_close_window(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.show_process_confirm_dialog(
            "One or more terminal tabs still have an active foreground command running. Quit BANYUX Terminal anyway?",
            move || {
                if let Some(st) = weak.upgrade() {
                    st.force_closing.set(true);
                    st.window.close();
                }
            },
        );
    }

    pub fn save_current_session_now(&self) {
        let tabs = self.tabs.borrow();
        let saved_tabs: Vec<_> = tabs.iter().filter_map(TerminalTab::to_saved_tab).collect();
        if saved_tabs.is_empty() {
            return;
        }
        let session = SavedSession {
            active_tab: self.active_tab_idx.get().min(saved_tabs.len() - 1),
            tabs: saved_tabs,
        };
        if session
            .save_to_path(&SavedSession::default_session_path())
            .is_ok()
        {
            self.status_left.set_text("Session layout saved");
        }
    }

    fn maybe_save_session_on_exit(&self) {
        if self.config.borrow().restore_session_layout {
            self.save_current_session_now();
        }
    }

    fn sync_ipc_server(self: &Rc<Self>) {
        let should_enable =
            self.launch_opts.force_ipc_listen || self.config.borrow().enable_ipc_socket;
        if !should_enable {
            let _ = self.ipc_server.borrow_mut().take();
            return;
        }
        if self.ipc_server.borrow().is_some() {
            return;
        }
        let sock_path = self
            .launch_opts
            .ipc_socket_path
            .clone()
            .unwrap_or_else(IpcServer::default_socket_path);
        let win_id = self.win_id;
        let wakeup: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            schedule_window_ipc_drain(win_id);
        });
        if let Ok(srv) = IpcServer::bind(sock_path, Some(wakeup)) {
            *self.ipc_server.borrow_mut() = Some(srv);
        }
    }

    pub fn drain_ipc_requests(self: &Rc<Self>) {
        let mut pending = Vec::new();
        if let Some(srv) = self.ipc_server.borrow().as_ref() {
            while let Some(call) = srv.try_recv() {
                pending.push(call);
            }
        }
        for call in pending {
            let resp = self.handle_single_ipc(call.request);
            let _ = call.reply_tx.send(resp);
        }
    }

    fn handle_single_ipc(self: &Rc<Self>, req: IpcRequest) -> IpcResponse {
        match req {
            IpcRequest::Ping => IpcResponse::success("pong"),
            IpcRequest::ListTabs => {
                let cur = self.active_tab_idx.get();
                let infos: Vec<IpcTabInfo> = self
                    .tabs
                    .borrow()
                    .iter()
                    .enumerate()
                    .map(|(idx, t)| IpcTabInfo {
                        index: idx,
                        title: t.effective_title(),
                        active: idx == cur,
                        pane_count: t.panes().len(),
                        cwd: t
                            .active_pane()
                            .and_then(|p| p.current_cwd())
                            .map(|p| p.to_string_lossy().into_owned()),
                    })
                    .collect();
                IpcResponse {
                    ok: true,
                    message: format!("{} tab(s)", infos.len()),
                    tabs: Some(infos),
                }
            }
            IpcRequest::NewTab {
                cwd,
                profile,
                title,
            } => match self.create_new_tab(cwd.as_deref(), profile.as_deref(), None, title) {
                Ok(idx) => IpcResponse::success(format!("Created tab #{idx}")),
                Err(e) => IpcResponse::error(e),
            },
            IpcRequest::SplitPane { axis, cwd } => {
                let ax = if axis.eq_ignore_ascii_case("horizontal") {
                    SplitAxis::Horizontal
                } else {
                    SplitAxis::Vertical
                };
                match self.split_tab_active_pane(
                    self.active_tab_idx.get(),
                    ax,
                    cwd.as_deref(),
                    None,
                ) {
                    Ok(()) => IpcResponse::success("Pane split created"),
                    Err(e) => IpcResponse::error(e),
                }
            }
            IpcRequest::FocusTab { index } => {
                let count = self.tabs.borrow().len();
                if index < count {
                    self.switch_to_tab(index);
                    IpcResponse::success(format!("Focused tab #{index}"))
                } else {
                    IpcResponse::error(format!("Tab index {index} out of range (0..{count})"))
                }
            }
            IpcRequest::SetTheme { theme } => {
                self.switch_theme(&theme);
                IpcResponse::success(format!("Switched theme to {theme}"))
            }
            IpcRequest::ReloadConfig => {
                self.execute_shortcut(ShortcutAction::ReloadConfig);
                IpcResponse::success("Configuration reloaded")
            }
        }
    }
}

fn collect_saved_leaves(layout: &SavedPaneLayout, out: &mut Vec<(Option<String>, Option<String>)>) {
    match layout {
        SavedPaneLayout::Leaf {
            working_directory,
            profile_name,
        } => {
            out.push((working_directory.clone(), profile_name.clone()));
        }
        SavedPaneLayout::Split { first, second, .. } => {
            collect_saved_leaves(first, out);
            collect_saved_leaves(second, out);
        }
    }
}

fn shorten_home(path: &str) -> String {
    if let Ok(home) = std::env::var("HOME") {
        if !home.is_empty() && path.starts_with(&home) {
            let suffix = &path[home.len()..];
            if suffix.is_empty() {
                return "~".to_string();
            } else if suffix.starts_with('/') {
                return format!("~{suffix}");
            }
        }
    }
    path.to_string()
}
