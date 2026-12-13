use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use gtk4::gdk;
use gtk4::glib;
use gtk4::prelude::*;

use terminal_core::config::TerminalConfig;
use terminal_core::keyboard::{
    encode_key_to_vt, encode_paste_bytes, KeyCode, Modifiers, ShortcutAction,
};
use terminal_core::mouse::{encode_mouse_event, MouseButton, MouseEventKind};
use terminal_core::screen::{MouseTrackingMode, Selection, SelectionMode, SelectionPoint};
use terminal_core::search::{search_screen, SearchMatch, SearchOptions};
use terminal_core::session::{SavedPaneLayout, SplitAxis};
use terminal_core::theme::ColorTheme;
use terminal_core::TerminalEmulator;
use terminal_pty::{ExitInfo, PtyEvent, PtySession, SpawnSpec};

use crate::clipboard::{
    copy_text_to_clipboard, copy_text_to_primary_selection, open_safe_url, request_clipboard_paste,
};
use crate::font::FontSet;
use crate::renderer::{
    render_terminal_snapshot, RenderCache, RenderParams, TerminalCanvas, CANVAS_PAD_PX,
};

static NEXT_PANE_ID: AtomicU64 = AtomicU64::new(1);
const DRAIN_BUDGET_BYTES_PER_TICK: usize = 512 * 1024;

thread_local! {
    static MAIN_THREAD_PANES: RefCell<HashMap<u64, Weak<TerminalPane>>> = RefCell::new(HashMap::new());
}

fn schedule_pane_drain(pane_id: u64) {
    glib::idle_add_once(move || {
        let pane_opt =
            MAIN_THREAD_PANES.with(|reg| reg.borrow().get(&pane_id).and_then(Weak::upgrade));
        if let Some(pane) = pane_opt {
            pane.drain_pty_events();
        }
    });
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaneContextAction {
    SplitVertical,
    SplitHorizontal,
    ClosePane,
    Search,
    ClearScrollback,
    OpenSettings,
}

#[derive(Clone)]
pub struct PaneCallbacks {
    pub on_shortcut: Rc<dyn Fn(KeyCode, Modifiers) -> Option<ShortcutAction>>,
    pub on_dispatch_shortcut: Rc<dyn Fn(ShortcutAction)>,
    pub on_focus_pane: Rc<dyn Fn(u64)>,
    pub on_meta_changed: Rc<dyn Fn()>,
    pub on_context_action: Rc<dyn Fn(u64, PaneContextAction)>,
    pub parent_window: Weak<gtk4::ApplicationWindow>,
}

pub struct PaneInner {
    pub emulator: TerminalEmulator,
    pub pty: PtySession,
    pub fonts: FontSet,
    pub render_cache: RenderCache,
    pub theme: ColorTheme,
    pub bold_is_bright: bool,
    pub background_opacity: f64,
    pub copy_on_select: bool,
    pub confirm_multiline_paste: bool,
    pub visual_bell: bool,
    pub scroll_lines_per_notch: usize,
    pub profile_name: String,
    pub is_focused: bool,
    pub cursor_blink_on: bool,
    pub search_matches: Vec<SearchMatch>,
    pub active_search_idx: Option<usize>,
    pub exit_info: Option<ExitInfo>,
    pub drag_start_cell: Option<SelectionPoint>,
    pub drag_pointer_xy: Option<(f64, f64)>,
    pub last_title: String,
    pub last_cwd: Option<String>,
}

pub struct TerminalPane {
    pub id: u64,
    pub frame: gtk4::Box,
    pub canvas: TerminalCanvas,
    pub inner: Rc<RefCell<PaneInner>>,
    wakeup_pending: Arc<AtomicBool>,
    on_meta_changed: Rc<dyn Fn()>,
    blink_source: RefCell<Option<glib::SourceId>>,
    drag_autoscroll_source: RefCell<Option<glib::SourceId>>,
    im_context: gtk4::IMMulticontext,
}

impl Drop for TerminalPane {
    fn drop(&mut self) {
        if let Some(src) = self.blink_source.borrow_mut().take() {
            src.remove();
        }
        if let Some(src) = self.drag_autoscroll_source.borrow_mut().take() {
            src.remove();
        }
        let id = self.id;
        MAIN_THREAD_PANES.with(|reg| {
            reg.borrow_mut().remove(&id);
        });
    }
}

impl TerminalPane {
    pub fn spawn(
        spec: &SpawnSpec,
        cfg: &TerminalConfig,
        profile_name: String,
        callbacks: PaneCallbacks,
    ) -> Result<Rc<Self>, String> {
        let id = NEXT_PANE_ID.fetch_add(1, Ordering::Relaxed);
        let canvas = TerminalCanvas::new();
        let frame = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        frame.set_hexpand(true);
        frame.set_hexpand_set(true);
        frame.set_vexpand(true);
        frame.set_vexpand_set(true);
        frame.add_css_class("banyux-pane-frame");
        frame.append(&canvas);

        let pango_ctx = canvas.pango_context();
        let fonts = FontSet::build(
            &pango_ctx,
            &cfg.font_family,
            cfg.font_size,
            cfg.line_spacing,
        );
        let theme = cfg.resolve_theme_by_name(
            cfg.profile_by_name(&profile_name)
                .map(|p| p.theme.as_str())
                .unwrap_or(&cfg.theme),
        );

        let sb_lines = cfg
            .profile_by_name(&profile_name)
            .map(|p| p.scrollback_lines)
            .unwrap_or(cfg.scrollback_lines);

        let mut emulator = TerminalEmulator::new(spec.cols as usize, spec.rows as usize, sb_lines);
        emulator.screen.modes.cursor_shape = cfg.resolved_cursor_shape();
        emulator.screen.modes.cursor_blink = cfg.cursor_blink;
        emulator
            .screen
            .set_allow_osc52_write(cfg.allow_osc52_clipboard);

        let wakeup_pending = Arc::new(AtomicBool::new(false));
        let wakeup_flag = Arc::clone(&wakeup_pending);
        let wakeup_cb: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            if !wakeup_flag.swap(true, Ordering::AcqRel) {
                schedule_pane_drain(id);
            }
        });

        let pty = PtySession::spawn(spec, Some(wakeup_cb))?;
        let initial_cwd = Some(spec.cwd.to_string_lossy().into_owned());

        let inner = Rc::new(RefCell::new(PaneInner {
            emulator,
            pty,
            fonts,
            render_cache: RenderCache::new(cfg.max_cached_rows),
            theme,
            bold_is_bright: cfg.bold_is_bright,
            background_opacity: cfg.background_opacity,
            copy_on_select: cfg.copy_on_select,
            confirm_multiline_paste: cfg.confirm_multiline_paste,
            visual_bell: cfg.visual_bell,
            scroll_lines_per_notch: cfg.scroll_lines_per_notch,
            profile_name,
            is_focused: false,
            cursor_blink_on: true,
            search_matches: Vec::new(),
            active_search_idx: None,
            exit_info: None,
            drag_start_cell: None,
            drag_pointer_xy: None,
            last_title: String::new(),
            last_cwd: initial_cwd,
        }));

        let im_context = gtk4::IMMulticontext::new();
        im_context.set_client_widget(Some(&canvas));

        let pane = Rc::new(Self {
            id,
            frame,
            canvas,
            inner,
            wakeup_pending,
            on_meta_changed: Rc::clone(&callbacks.on_meta_changed),
            blink_source: RefCell::new(None),
            drag_autoscroll_source: RefCell::new(None),
            im_context,
        });

        MAIN_THREAD_PANES.with(|reg| {
            reg.borrow_mut().insert(id, Rc::downgrade(&pane));
        });

        pane.setup_canvas_handlers(callbacks);
        pane.update_cursor_blink_timer(cfg.cursor_blink);

        // Drain any early output emitted before registration completed.
        schedule_pane_drain(id);

        Ok(pane)
    }

    /// Writes locally generated text straight into the emulator screen. It is never
    /// sent to the PTY, so the shell does not see (or execute) any of it.
    pub fn print_local(&self, text: &str) {
        let bytes = text.replace('\n', "\r\n");
        if let Ok(mut st) = self.inner.try_borrow_mut() {
            st.emulator.feed_bytes(bytes.as_bytes());
        }
        self.canvas.queue_draw();
    }

    pub fn drain_pty_events(self: &Rc<Self>) {
        self.wakeup_pending.store(false, Ordering::Release);

        let mut processed_bytes = 0usize;
        let mut needs_redraw = false;
        let mut meta_dirty = false;
        let mut more_pending = false;
        let mut visual_bell_triggered = false;
        let mut osc52_text: Option<String> = None;

        if let Ok(mut st) = self.inner.try_borrow_mut() {
            while let Some(ev) = st.pty.try_recv_event() {
                match ev {
                    PtyEvent::Output(chunk) => {
                        processed_bytes += chunk.len();
                        st.emulator.feed_bytes(&chunk);
                        let replies = st.emulator.screen.take_pending_replies();
                        for reply in replies {
                            let _ = st.pty.write_input(&reply);
                        }
                        if let Some(clip) = st.emulator.screen.take_osc52_clipboard() {
                            osc52_text = Some(clip);
                        }
                        if st.emulator.screen.take_bell() && st.visual_bell {
                            visual_bell_triggered = true;
                        }
                        needs_redraw = true;
                        if processed_bytes >= DRAIN_BUDGET_BYTES_PER_TICK {
                            more_pending = true;
                            break;
                        }
                    }
                    PtyEvent::Exited(info) => {
                        st.exit_info = Some(info);
                        let msg = match (info.code, info.signal) {
                            (Some(code), _) => {
                                format!("\r\n\x1b[90m[Process exited with code {code}]\x1b[0m\r\n")
                            }
                            (None, Some(sig)) => {
                                format!(
                                    "\r\n\x1b[90m[Process terminated by signal {sig}]\x1b[0m\r\n"
                                )
                            }
                            _ => "\r\n\x1b[90m[Process exited]\x1b[0m\r\n".to_string(),
                        };
                        st.emulator.feed_bytes(msg.as_bytes());
                        needs_redraw = true;
                        meta_dirty = true;
                    }
                }
            }

            let cur_title = st.emulator.screen.title().to_string();
            if cur_title != st.last_title {
                st.last_title = cur_title;
                meta_dirty = true;
            }
            let cur_cwd = st.emulator.screen.cwd().map(str::to_string).or_else(|| {
                st.pty
                    .current_working_directory()
                    .map(|p| p.to_string_lossy().into_owned())
            });
            if cur_cwd != st.last_cwd && cur_cwd.is_some() {
                st.last_cwd = cur_cwd;
                meta_dirty = true;
            }
        }

        if let Some(text) = osc52_text {
            copy_text_to_clipboard(&text);
        }

        if visual_bell_triggered {
            self.frame.add_css_class("banyux-pane-bell");
            let frame_clone = self.frame.clone();
            glib::timeout_add_local_once(Duration::from_millis(180), move || {
                frame_clone.remove_css_class("banyux-pane-bell");
            });
        }

        if needs_redraw && self.canvas.is_mapped() {
            self.canvas.queue_draw();
        }

        if meta_dirty {
            (self.on_meta_changed)();
        }

        if more_pending {
            schedule_pane_drain(self.id);
        }
    }

    fn setup_canvas_handlers(self: &Rc<Self>, callbacks: PaneCallbacks) {
        // 1. Snapshot renderer
        {
            let inner_rc = Rc::clone(&self.inner);
            self.canvas.set_snapshot_handler(move |widget, snapshot| {
                let Ok(mut st) = inner_rc.try_borrow_mut() else {
                    return;
                };
                // Split borrows cleanly by cloning cheap metadata or reborrowing fields.
                let PaneInner {
                    ref emulator,
                    ref fonts,
                    ref mut render_cache,
                    ref theme,
                    bold_is_bright,
                    background_opacity,
                    is_focused,
                    cursor_blink_on,
                    ref search_matches,
                    active_search_idx,
                    ..
                } = *st;
                let params = RenderParams {
                    screen: &emulator.screen,
                    theme,
                    fonts,
                    bold_is_bright,
                    background_opacity,
                    is_focused,
                    cursor_blink_on,
                    search_matches,
                    active_search_idx,
                };
                render_terminal_snapshot(widget, snapshot, render_cache, &params);
            });
        }

        // 2. Resize handler -> updates TerminalScreen and sends TIOCSWINSZ to PTY
        {
            let inner_rc = Rc::clone(&self.inner);
            self.canvas.set_resize_handler(move |w, h| {
                if w <= 10 || h <= 10 {
                    return;
                }
                let Ok(mut st) = inner_rc.try_borrow_mut() else {
                    return;
                };
                let (cols, rows) = st.fonts.grid_dimensions_for_pixels(w, h, CANVAS_PAD_PX);
                if cols != st.emulator.screen.cols() || rows != st.emulator.screen.rows() {
                    st.emulator.resize(cols, rows);
                    st.render_cache.invalidate_all();
                    let _ = st.pty.resize(
                        cols as u16,
                        rows as u16,
                        w.clamp(0, u16::MAX as i32) as u16,
                        h.clamp(0, u16::MAX as i32) as u16,
                    );
                }
            });
        }

        // 3. IME text commit handler (handles Compose, dead keys, CJK input methods)
        {
            let weak_self = Rc::downgrade(self);
            self.im_context.connect_commit(move |_, committed| {
                if committed.is_empty() {
                    return;
                }
                if let Some(pane) = weak_self.upgrade() {
                    pane.send_user_bytes(committed.as_bytes());
                }
            });
        }

        // 4. Keyboard controller (Capture phase so terminal receives Tab, arrows, Ctrl+C, etc.)
        {
            let key_ctrl = gtk4::EventControllerKey::new();
            key_ctrl.set_propagation_phase(gtk4::PropagationPhase::Capture);
            let weak_self = Rc::downgrade(self);
            let on_shortcut = Rc::clone(&callbacks.on_shortcut);
            let on_dispatch = Rc::clone(&callbacks.on_dispatch_shortcut);
            let im_ctx = self.im_context.clone();

            key_ctrl.connect_key_pressed(move |ctrl, keyval, _keycode, state| {
                let Some(pane) = weak_self.upgrade() else {
                    return glib::Propagation::Proceed;
                };
                let mods = gdk_to_modifiers(state);
                if let Some(key_code) = gdk_key_to_keycode(keyval) {
                    if let Some(action) = on_shortcut(key_code, mods) {
                        on_dispatch(action);
                        return glib::Propagation::Stop;
                    }
                }

                // Allow IME to compose regular non-Ctrl/Alt text input.
                if !mods.intersects(Modifiers::CTRL | Modifiers::ALT | Modifiers::SUPER) {
                    if let Some(ev) = ctrl.current_event() {
                        if im_ctx.filter_keypress(&ev) {
                            return glib::Propagation::Stop;
                        }
                    }
                }

                if let Some(key_code) = gdk_key_to_keycode(keyval) {
                    let app_cursor = pane
                        .inner
                        .try_borrow()
                        .map(|s| s.emulator.screen.modes.app_cursor)
                        .unwrap_or(false);
                    if let Some(vt_bytes) = encode_key_to_vt(key_code, mods, app_cursor) {
                        pane.send_user_bytes(&vt_bytes);
                        return glib::Propagation::Stop;
                    }
                }
                glib::Propagation::Proceed
            });

            let im_ctx_rel = self.im_context.clone();
            key_ctrl.connect_key_released(move |ctrl, _, _, _| {
                if let Some(ev) = ctrl.current_event() {
                    let _ = im_ctx_rel.filter_keypress(&ev);
                }
            });
            self.canvas.add_controller(key_ctrl);
        }

        // 5. Focus event tracking (DECSET ?1004 focus reporting + IME focus)
        {
            let focus_ctrl = gtk4::EventControllerFocus::new();
            let weak_enter = Rc::downgrade(self);
            let on_focus = Rc::clone(&callbacks.on_focus_pane);
            let pane_id = self.id;
            focus_ctrl.connect_enter(move |_| {
                on_focus(pane_id);
                if let Some(pane) = weak_enter.upgrade() {
                    pane.im_context.focus_in();
                    let send_focus = pane
                        .inner
                        .try_borrow()
                        .map(|s| s.emulator.screen.modes.focus_events)
                        .unwrap_or(false);
                    if send_focus {
                        if let Ok(st) = pane.inner.try_borrow() {
                            let _ = st.pty.write_input(b"\x1b[I");
                        }
                    }
                }
            });
            let weak_leave = Rc::downgrade(self);
            focus_ctrl.connect_leave(move |_| {
                if let Some(pane) = weak_leave.upgrade() {
                    pane.im_context.focus_out();
                    let send_focus = pane
                        .inner
                        .try_borrow()
                        .map(|s| s.emulator.screen.modes.focus_events)
                        .unwrap_or(false);
                    if send_focus {
                        if let Ok(st) = pane.inner.try_borrow() {
                            let _ = st.pty.write_input(b"\x1b[O");
                        }
                    }
                }
            });
            self.canvas.add_controller(focus_ctrl);
        }

        // 6. Mouse Click (Left selection/Ctrl+Click URL/SGR mouse, Middle paste, Right context menu)
        {
            let click_ctrl = gtk4::GestureClick::new();
            click_ctrl.set_button(0);
            let weak_press = Rc::downgrade(self);
            let on_focus = Rc::clone(&callbacks.on_focus_pane);
            let cb_ctx = callbacks.clone();

            click_ctrl.connect_pressed(move |gesture, n_press, x, y| {
                let Some(pane) = weak_press.upgrade() else {
                    return;
                };
                on_focus(pane.id);
                pane.canvas.grab_focus();

                let button = gesture.current_button();
                let mods = gdk_to_modifiers(gesture.current_event_state());

                let (col, v_row, abs_line, tracking, sgr) = {
                    let Ok(st) = pane.inner.try_borrow() else {
                        return;
                    };
                    let (c, vr) = pane.pixel_to_cell(&st, x, y);
                    let abs = st.emulator.screen.viewport_start_abs_line() + vr;
                    (
                        c,
                        vr,
                        abs,
                        st.emulator.screen.modes.mouse_mode,
                        st.emulator.screen.modes.sgr_mouse,
                    )
                };

                // Forward to TUI app if mouse reporting is enabled and Shift is not held
                if tracking != MouseTrackingMode::Off && !mods.contains(Modifiers::SHIFT) {
                    let mbtn = match button {
                        1 => Some(MouseButton::Left),
                        2 => Some(MouseButton::Middle),
                        3 => Some(MouseButton::Right),
                        _ => None,
                    };
                    if let Some(mb) = mbtn {
                        if let Some(bytes) = encode_mouse_event(
                            MouseEventKind::Press(mb),
                            col,
                            v_row,
                            mods,
                            tracking,
                            sgr,
                        ) {
                            if let Ok(st) = pane.inner.try_borrow() {
                                let _ = st.pty.write_input(&bytes);
                            }
                            return;
                        }
                    }
                }

                match button {
                    1 => {
                        if mods.contains(Modifiers::CTRL) && n_press == 1 {
                            let url_opt = pane
                                .inner
                                .try_borrow()
                                .ok()
                                .and_then(|s| s.emulator.screen.detect_url_at(abs_line, col));
                            if let Some(url) = url_opt {
                                open_safe_url(&url);
                                return;
                            }
                        }

                        if let Ok(mut st) = pane.inner.try_borrow_mut() {
                            match n_press {
                                2 => {
                                    st.emulator.screen.select_word_at(abs_line, col);
                                    st.drag_start_cell = None;
                                }
                                3 => {
                                    st.emulator.screen.select_line_at(abs_line);
                                    st.drag_start_cell = None;
                                }
                                _ => {
                                    let pt = SelectionPoint { abs_line, col };
                                    st.drag_start_cell = Some(pt);
                                    st.drag_pointer_xy = Some((x, y));
                                    st.emulator.screen.selection = None;
                                }
                            }
                        }
                        pane.stop_drag_autoscroll();
                        pane.canvas.queue_draw();
                    }
                    2 => {
                        pane.paste_from_clipboard(cb_ctx.parent_window.upgrade().as_deref());
                    }
                    3 => {
                        pane.show_context_menu(x, y, abs_line, col, &cb_ctx);
                    }
                    _ => {}
                }
            });

            let weak_rel = Rc::downgrade(self);
            click_ctrl.connect_released(move |gesture, _n_press, x, y| {
                let Some(pane) = weak_rel.upgrade() else {
                    return;
                };
                let button = gesture.current_button();
                let mods = gdk_to_modifiers(gesture.current_event_state());

                let mut auto_copied: Option<(String, bool)> = None;
                if let Ok(mut st) = pane.inner.try_borrow_mut() {
                    let (col, v_row) = pane.pixel_to_cell(&st, x, y);
                    let tracking = st.emulator.screen.modes.mouse_mode;
                    let sgr = st.emulator.screen.modes.sgr_mouse;

                    if tracking != MouseTrackingMode::Off && !mods.contains(Modifiers::SHIFT) {
                        let mbtn = match button {
                            1 => Some(MouseButton::Left),
                            2 => Some(MouseButton::Middle),
                            3 => Some(MouseButton::Right),
                            _ => None,
                        };
                        if let Some(mb) = mbtn {
                            if let Some(bytes) = encode_mouse_event(
                                MouseEventKind::Release(mb),
                                col,
                                v_row,
                                mods,
                                tracking,
                                sgr,
                            ) {
                                let _ = st.pty.write_input(&bytes);
                            }
                        }
                        return;
                    }

                    pane.stop_drag_autoscroll();
                    st.drag_start_cell = None;
                    st.drag_pointer_xy = None;
                    if button == 1 {
                        if let Some(sel_txt) = st.emulator.screen.selected_text() {
                            auto_copied = Some((sel_txt, st.copy_on_select));
                        }
                    }
                }

                if let Some((txt, copy_clip)) = auto_copied {
                    copy_text_to_primary_selection(&txt);
                    if copy_clip {
                        copy_text_to_clipboard(&txt);
                    }
                }
            });
            self.canvas.add_controller(click_ctrl);
        }

        // 7. Drag selection with GTK pointer grab + viewport edge autoscroll
        {
            let drag_ctrl = gtk4::GestureDrag::builder().button(1).build();
            let weak_begin = Rc::downgrade(self);
            drag_ctrl.connect_drag_begin(move |_, x, y| {
                let Some(pane) = weak_begin.upgrade() else {
                    return;
                };
                if let Ok(mut st) = pane.inner.try_borrow_mut() {
                    if st.drag_start_cell.is_some() {
                        st.drag_pointer_xy = Some((x, y));
                    }
                };
            });

            let weak_upd = Rc::downgrade(self);
            drag_ctrl.connect_drag_update(move |ctrl, dx, dy| {
                let Some(pane) = weak_upd.upgrade() else {
                    return;
                };
                let Some((sx, sy)) = ctrl.start_point() else {
                    return;
                };
                let cur_x = sx + dx;
                let cur_y = sy + dy;
                let mut redraw = false;
                let mut need_autoscroll = false;
                let canvas_h = pane.canvas.height() as f64;
                if let Ok(mut st) = pane.inner.try_borrow_mut() {
                    if st.drag_start_cell.is_some() {
                        st.drag_pointer_xy = Some((cur_x, cur_y));
                        redraw = pane.update_drag_selection_at(&mut st, cur_x, cur_y);
                        need_autoscroll = !st.emulator.screen.in_alt_screen()
                            && drag_autoscroll_delta(cur_y, canvas_h) != 0;
                    }
                }
                if need_autoscroll {
                    pane.ensure_drag_autoscroll();
                } else {
                    pane.stop_drag_autoscroll();
                }
                if redraw {
                    pane.canvas.queue_draw();
                }
            });

            let weak_end = Rc::downgrade(self);
            drag_ctrl.connect_drag_end(move |_, _, _| {
                let Some(pane) = weak_end.upgrade() else {
                    return;
                };
                pane.stop_drag_autoscroll();
                let mut auto_copied: Option<(String, bool)> = None;
                if let Ok(mut st) = pane.inner.try_borrow_mut() {
                    if st.drag_start_cell.take().is_some() {
                        st.drag_pointer_xy = None;
                        if let Some(sel_txt) = st.emulator.screen.selected_text() {
                            auto_copied = Some((sel_txt, st.copy_on_select));
                        }
                    }
                }
                if let Some((txt, copy_clip)) = auto_copied {
                    copy_text_to_primary_selection(&txt);
                    if copy_clip {
                        copy_text_to_clipboard(&txt);
                    }
                }
            });
            self.canvas.add_controller(drag_ctrl);
        }

        // 8. Hover URL detection & mouse motion reporting
        {
            let motion_ctrl = gtk4::EventControllerMotion::new();
            let weak_motion = Rc::downgrade(self);
            motion_ctrl.connect_motion(move |ctrl, x, y| {
                let Some(pane) = weak_motion.upgrade() else {
                    return;
                };
                let state = ctrl.current_event_state();
                let mods = gdk_to_modifiers(state);
                let left_down = state.contains(gdk::ModifierType::BUTTON1_MASK);

                let mut redraw = false;
                let mut hover_url = false;
                let mut need_autoscroll = false;
                let canvas_h = pane.canvas.height() as f64;
                if let Ok(mut st) = pane.inner.try_borrow_mut() {
                    let (col, v_row) = pane.pixel_to_cell(&st, x, y);
                    let abs_line = st.emulator.screen.viewport_start_abs_line() + v_row;
                    let tracking = st.emulator.screen.modes.mouse_mode;
                    let sgr = st.emulator.screen.modes.sgr_mouse;

                    if mods.contains(Modifiers::CTRL) {
                        hover_url = st.emulator.screen.detect_url_at(abs_line, col).is_some();
                    }

                    if tracking != MouseTrackingMode::Off && !mods.contains(Modifiers::SHIFT) {
                        let btn = if left_down {
                            MouseButton::Left
                        } else if state.contains(gdk::ModifierType::BUTTON2_MASK) {
                            MouseButton::Middle
                        } else if state.contains(gdk::ModifierType::BUTTON3_MASK) {
                            MouseButton::Right
                        } else {
                            MouseButton::None
                        };
                        if let Some(bytes) = encode_mouse_event(
                            MouseEventKind::Motion(btn),
                            col,
                            v_row,
                            mods,
                            tracking,
                            sgr,
                        ) {
                            let _ = st.pty.write_input(&bytes);
                        }
                        return;
                    }

                    if left_down && st.drag_start_cell.is_some() {
                        st.drag_pointer_xy = Some((x, y));
                        redraw = pane.update_drag_selection_at(&mut st, x, y);
                        need_autoscroll = !st.emulator.screen.in_alt_screen()
                            && drag_autoscroll_delta(y, canvas_h) != 0;
                    }
                }
                if need_autoscroll {
                    pane.ensure_drag_autoscroll();
                }
                pane.canvas
                    .set_cursor_from_name(Some(if hover_url { "pointer" } else { "text" }));
                if redraw {
                    pane.canvas.queue_draw();
                }
            });
            self.canvas.add_controller(motion_ctrl);
        }

        // 9. Mouse Wheel Scrollback / Alternate Screen & SGR Mouse Wheel forwarding
        {
            let scroll_ctrl =
                gtk4::EventControllerScroll::new(gtk4::EventControllerScrollFlags::VERTICAL);
            let weak_scroll = Rc::downgrade(self);
            scroll_ctrl.connect_scroll(move |ctrl, _dx, dy| {
                let Some(pane) = weak_scroll.upgrade() else {
                    return glib::Propagation::Proceed;
                };
                if dy.abs() < 0.01 {
                    return glib::Propagation::Proceed;
                }
                let mods = gdk_to_modifiers(ctrl.current_event_state());
                let mut redraw = false;
                if let Ok(mut st) = pane.inner.try_borrow_mut() {
                    let tracking = st.emulator.screen.modes.mouse_mode;
                    let sgr = st.emulator.screen.modes.sgr_mouse;
                    if tracking != MouseTrackingMode::Off && !mods.contains(Modifiers::SHIFT) {
                        let btn = if dy < 0.0 {
                            MouseButton::WheelUp
                        } else {
                            MouseButton::WheelDown
                        };
                        if let Some(bytes) = encode_mouse_event(
                            MouseEventKind::Press(btn),
                            0,
                            0,
                            mods,
                            tracking,
                            sgr,
                        ) {
                            let _ = st.pty.write_input(&bytes);
                            return glib::Propagation::Stop;
                        }
                    } else if st.emulator.screen.in_alt_screen() {
                        // Forward Up/Down cursor keys in alternate screen apps (e.g. less / man)
                        let key = if dy < 0.0 { KeyCode::Up } else { KeyCode::Down };
                        let app_cur = st.emulator.screen.modes.app_cursor;
                        if let Some(seq) = encode_key_to_vt(key, Modifiers::empty(), app_cur) {
                            for _ in 0..st.scroll_lines_per_notch.min(5) {
                                let _ = st.pty.write_input(&seq);
                            }
                            return glib::Propagation::Stop;
                        }
                    } else {
                        let step = st.scroll_lines_per_notch as isize;
                        let delta = if dy < 0.0 { step } else { -step };
                        st.emulator.screen.scroll_viewport_delta(delta);
                        redraw = true;
                    }
                }
                if redraw {
                    pane.canvas.queue_draw();
                }
                glib::Propagation::Stop
            });
            self.canvas.add_controller(scroll_ctrl);
        }
    }

    fn pixel_to_cell(&self, st: &PaneInner, x: f64, y: f64) -> (usize, usize) {
        let cx = ((x as f32 - CANVAS_PAD_PX).max(0.0) / st.fonts.cell_width).floor() as usize;
        let cy = ((y as f32 - CANVAS_PAD_PX).max(0.0) / st.fonts.cell_height).floor() as usize;
        (
            cx.min(st.emulator.screen.cols().saturating_sub(1)),
            cy.min(st.emulator.screen.rows().saturating_sub(1)),
        )
    }

    fn update_drag_selection_at(&self, st: &mut PaneInner, x: f64, y: f64) -> bool {
        let Some(anchor) = st.drag_start_cell else {
            return false;
        };
        let (col, v_row) = self.pixel_to_cell(st, x, y);
        let abs_line = st.emulator.screen.viewport_start_abs_line() + v_row;
        let head = SelectionPoint { abs_line, col };
        let changed = match st.emulator.screen.selection {
            Some(sel) => sel.anchor != anchor || sel.head != head,
            None => anchor != head,
        };
        if changed {
            st.emulator.screen.selection = Some(Selection {
                anchor,
                head,
                mode: SelectionMode::Normal,
            });
        }
        changed
    }

    fn stop_drag_autoscroll(&self) {
        if let Some(src) = self.drag_autoscroll_source.borrow_mut().take() {
            src.remove();
        }
    }

    fn ensure_drag_autoscroll(self: &Rc<Self>) {
        if self.drag_autoscroll_source.borrow().is_some() {
            return;
        }
        let weak = Rc::downgrade(self);
        let src = glib::timeout_add_local(Duration::from_millis(45), move || {
            let Some(pane) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let canvas_h = pane.canvas.height() as f64;
            let mut keep_running = false;
            let mut redraw = false;
            if let Ok(mut st) = pane.inner.try_borrow_mut() {
                if let (Some(_anchor), Some((px, py))) = (st.drag_start_cell, st.drag_pointer_xy) {
                    let delta = drag_autoscroll_delta(py, canvas_h);
                    if delta != 0 && !st.emulator.screen.in_alt_screen() {
                        keep_running = true;
                        let before = st.emulator.screen.scroll_offset();
                        st.emulator.screen.scroll_viewport_delta(delta);
                        let scrolled = st.emulator.screen.scroll_offset() != before;
                        let sel_updated = pane.update_drag_selection_at(&mut st, px, py);
                        redraw = scrolled || sel_updated;
                    }
                }
            }
            if redraw {
                pane.canvas.queue_draw();
            }
            if keep_running {
                glib::ControlFlow::Continue
            } else {
                *pane.drag_autoscroll_source.borrow_mut() = None;
                glib::ControlFlow::Break
            }
        });
        *self.drag_autoscroll_source.borrow_mut() = Some(src);
    }

    pub fn send_user_bytes(&self, bytes: &[u8]) {
        let mut redraw = false;
        if let Ok(mut st) = self.inner.try_borrow_mut() {
            if st.emulator.screen.scroll_offset() > 0 {
                st.emulator.screen.scroll_to_bottom();
                redraw = true;
            }
            if st.emulator.screen.selection.take().is_some() {
                redraw = true;
            }
            let _ = st.pty.write_input(bytes);
        }
        if redraw {
            self.canvas.queue_draw();
        }
    }

    pub fn paste_text(&self, text: &str) {
        let bracketed = self
            .inner
            .try_borrow()
            .map(|s| s.emulator.screen.modes.bracketed_paste)
            .unwrap_or(false);
        let payload = encode_paste_bytes(text, bracketed);
        self.send_user_bytes(&payload);
    }

    pub fn paste_from_clipboard(self: &Rc<Self>, parent: Option<&gtk4::ApplicationWindow>) {
        let (confirm, bracketed) = self
            .inner
            .try_borrow()
            .map(|s| {
                (
                    s.confirm_multiline_paste,
                    s.emulator.screen.modes.bracketed_paste,
                )
            })
            .unwrap_or((true, false));
        let weak_self = Rc::downgrade(self);
        let win_ref = parent.map(|w| w.clone().upcast::<gtk4::Window>());
        request_clipboard_paste(
            win_ref.as_ref(),
            confirm,
            bracketed,
            move |confirmed_text| {
                if let Some(pane) = weak_self.upgrade() {
                    pane.paste_text(&confirmed_text);
                }
            },
        );
    }

    pub fn copy_selection(&self) -> bool {
        let txt_opt = self
            .inner
            .try_borrow()
            .ok()
            .and_then(|s| s.emulator.screen.selected_text());
        if let Some(txt) = txt_opt {
            copy_text_to_clipboard(&txt);
            true
        } else {
            false
        }
    }

    fn show_context_menu(
        self: &Rc<Self>,
        x: f64,
        y: f64,
        abs_line: usize,
        col: usize,
        callbacks: &PaneCallbacks,
    ) {
        let (has_sel, url_opt) = {
            let Ok(st) = self.inner.try_borrow() else {
                return;
            };
            (
                st.emulator.screen.selected_text().is_some(),
                st.emulator.screen.detect_url_at(abs_line, col),
            )
        };

        let popover = gtk4::Popover::new();
        popover.set_parent(&self.canvas);
        popover.set_has_arrow(false);
        popover.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));

        let menu_box = gtk4::Box::new(gtk4::Orientation::Vertical, 3);
        menu_box.set_margin_top(6);
        menu_box.set_margin_bottom(6);
        menu_box.set_margin_start(6);
        menu_box.set_margin_end(6);

        let add_item = |label: &str, enabled: bool| -> gtk4::Button {
            let btn = gtk4::Button::with_label(label);
            btn.add_css_class("banyux-tab-btn");
            btn.set_halign(gtk4::Align::Fill);
            btn.set_sensitive(enabled);
            menu_box.append(&btn);
            btn
        };

        if let Some(url) = url_opt {
            let open_btn = add_item("Open Link in Browser", true);
            let pop = popover.clone();
            open_btn.connect_clicked(move |_| {
                open_safe_url(&url);
                pop.popdown();
            });
        }

        let copy_btn = add_item("Copy (Ctrl+Shift+C)", has_sel);
        {
            let weak = Rc::downgrade(self);
            let pop = popover.clone();
            copy_btn.connect_clicked(move |_| {
                if let Some(p) = weak.upgrade() {
                    p.copy_selection();
                }
                pop.popdown();
            });
        }

        let paste_btn = add_item("Paste (Ctrl+Shift+V)", true);
        {
            let weak = Rc::downgrade(self);
            let win_weak = callbacks.parent_window.clone();
            let pop = popover.clone();
            paste_btn.connect_clicked(move |_| {
                pop.popdown();
                if let Some(p) = weak.upgrade() {
                    p.paste_from_clipboard(win_weak.upgrade().as_deref());
                }
            });
        }

        menu_box.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));

        let split_v = add_item("Split Vertically (Ctrl+Shift+Enter)", true);
        {
            let cb = Rc::clone(&callbacks.on_context_action);
            let pid = self.id;
            let pop = popover.clone();
            split_v.connect_clicked(move |_| {
                pop.popdown();
                cb(pid, PaneContextAction::SplitVertical);
            });
        }

        let split_h = add_item("Split Horizontally (Ctrl+Shift+O)", true);
        {
            let cb = Rc::clone(&callbacks.on_context_action);
            let pid = self.id;
            let pop = popover.clone();
            split_h.connect_clicked(move |_| {
                pop.popdown();
                cb(pid, PaneContextAction::SplitHorizontal);
            });
        }

        let close_p = add_item("Close Pane (Ctrl+Shift+X)", true);
        {
            let cb = Rc::clone(&callbacks.on_context_action);
            let pid = self.id;
            let pop = popover.clone();
            close_p.connect_clicked(move |_| {
                pop.popdown();
                cb(pid, PaneContextAction::ClosePane);
            });
        }

        menu_box.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));

        let search_btn = add_item("Search Scrollback (Ctrl+Shift+F)", true);
        {
            let cb = Rc::clone(&callbacks.on_context_action);
            let pid = self.id;
            let pop = popover.clone();
            search_btn.connect_clicked(move |_| {
                pop.popdown();
                cb(pid, PaneContextAction::Search);
            });
        }

        let clear_btn = add_item("Clear Scrollback (Ctrl+Shift+K)", true);
        {
            let cb = Rc::clone(&callbacks.on_context_action);
            let pid = self.id;
            let pop = popover.clone();
            clear_btn.connect_clicked(move |_| {
                pop.popdown();
                cb(pid, PaneContextAction::ClearScrollback);
            });
        }

        let settings_btn = add_item("Settings", true);
        {
            let cb = Rc::clone(&callbacks.on_context_action);
            let pid = self.id;
            let pop = popover.clone();
            settings_btn.connect_clicked(move |_| {
                pop.popdown();
                cb(pid, PaneContextAction::OpenSettings);
            });
        }

        popover.connect_closed(|pop| {
            pop.unparent();
        });
        popover.set_child(Some(&menu_box));
        popover.popup();
    }

    pub fn set_focused_visual(&self, focused: bool) {
        if focused {
            self.frame.add_css_class("focused-pane");
        } else {
            self.frame.remove_css_class("focused-pane");
        }
        if let Ok(mut st) = self.inner.try_borrow_mut() {
            st.is_focused = focused;
            st.cursor_blink_on = true;
        }
        self.canvas.queue_draw();
    }

    pub fn update_cursor_blink_timer(self: &Rc<Self>, blink_enabled: bool) {
        if let Some(old) = self.blink_source.borrow_mut().take() {
            old.remove();
        }
        if let Ok(mut st) = self.inner.try_borrow_mut() {
            st.cursor_blink_on = true;
        }
        if !blink_enabled {
            return;
        }
        let weak_self = Rc::downgrade(self);
        let src = glib::timeout_add_local(Duration::from_millis(530), move || {
            let Some(pane) = weak_self.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let mut should_draw = false;
            if let Ok(mut st) = pane.inner.try_borrow_mut() {
                if st.is_focused && st.emulator.screen.modes.cursor_blink {
                    st.cursor_blink_on = !st.cursor_blink_on;
                    should_draw = true;
                } else if !st.cursor_blink_on {
                    st.cursor_blink_on = true;
                    should_draw = true;
                }
            }
            if should_draw && pane.canvas.is_mapped() {
                pane.canvas.queue_draw();
            }
            glib::ControlFlow::Continue
        });
        *self.blink_source.borrow_mut() = Some(src);
    }

    pub fn apply_config(self: &Rc<Self>, cfg: &TerminalConfig, override_font_size: Option<f64>) {
        let pango_ctx = self.canvas.pango_context();
        let w = self.canvas.width();
        let h = self.canvas.height();

        if let Ok(mut st) = self.inner.try_borrow_mut() {
            let prof_theme = cfg
                .profile_by_name(&st.profile_name)
                .map(|p| p.theme.as_str())
                .unwrap_or(&cfg.theme);
            let font_pt = override_font_size.unwrap_or(cfg.font_size);

            st.fonts = FontSet::build(&pango_ctx, &cfg.font_family, font_pt, cfg.line_spacing);
            st.theme = cfg.resolve_theme_by_name(prof_theme);
            st.bold_is_bright = cfg.bold_is_bright;
            st.background_opacity = cfg.background_opacity;
            st.copy_on_select = cfg.copy_on_select;
            st.confirm_multiline_paste = cfg.confirm_multiline_paste;
            st.visual_bell = cfg.visual_bell;
            st.scroll_lines_per_notch = cfg.scroll_lines_per_notch;
            st.render_cache.max_cached_rows = cfg.max_cached_rows.clamp(32, 2048);
            st.render_cache.invalidate_all();

            st.emulator
                .screen
                .scrollback
                .set_capacity(cfg.scrollback_lines);
            st.emulator.screen.modes.cursor_shape = cfg.resolved_cursor_shape();
            st.emulator.screen.modes.cursor_blink = cfg.cursor_blink;
            st.emulator
                .screen
                .set_allow_osc52_write(cfg.allow_osc52_clipboard);

            if w > 10 && h > 10 {
                let (cols, rows) = st.fonts.grid_dimensions_for_pixels(w, h, CANVAS_PAD_PX);
                if cols != st.emulator.screen.cols() || rows != st.emulator.screen.rows() {
                    st.emulator.resize(cols, rows);
                    let _ = st.pty.resize(cols as u16, rows as u16, w as u16, h as u16);
                }
            }
        }
        self.update_cursor_blink_timer(cfg.cursor_blink);
        self.canvas.queue_draw();
    }

    pub fn adjust_font_zoom(self: &Rc<Self>, delta_pt: Option<f64>, default_pt: f64) -> f64 {
        let pango_ctx = self.canvas.pango_context();
        let w = self.canvas.width();
        let h = self.canvas.height();
        let mut new_size = default_pt;

        if let Ok(mut st) = self.inner.try_borrow_mut() {
            new_size = match delta_pt {
                Some(d) => (st.fonts.size_pt + d).clamp(6.0, 36.0),
                None => default_pt.clamp(6.0, 36.0),
            };
            let family = st.fonts.family.clone();
            let spacing = st.fonts.line_spacing;
            st.fonts = FontSet::build(&pango_ctx, &family, new_size, spacing);
            st.render_cache.invalidate_all();

            if w > 10 && h > 10 {
                let (cols, rows) = st.fonts.grid_dimensions_for_pixels(w, h, CANVAS_PAD_PX);
                if cols != st.emulator.screen.cols() || rows != st.emulator.screen.rows() {
                    st.emulator.resize(cols, rows);
                    let _ = st.pty.resize(cols as u16, rows as u16, w as u16, h as u16);
                }
            }
        }
        self.canvas.queue_draw();
        new_size
    }

    pub fn run_search(
        &self,
        query: &str,
        opts: &SearchOptions,
    ) -> Result<(usize, Option<usize>), String> {
        let mut count = 0usize;
        let mut active = None;
        if let Ok(mut st) = self.inner.try_borrow_mut() {
            let matches = search_screen(&st.emulator.screen, query, opts)?;
            count = matches.len();
            active = if count > 0 { Some(count - 1) } else { None };
            st.search_matches = matches;
            st.active_search_idx = active;
            if let Some(idx) = active {
                jump_to_match(&mut st, idx);
            }
        }
        self.canvas.queue_draw();
        Ok((count, active))
    }

    pub fn step_search_match(&self, forward: bool) -> (usize, Option<usize>) {
        let mut count = 0usize;
        let mut active = None;
        if let Ok(mut st) = self.inner.try_borrow_mut() {
            count = st.search_matches.len();
            if count > 0 {
                let cur = st.active_search_idx.unwrap_or(0);
                let next = if forward {
                    (cur + 1) % count
                } else if cur == 0 {
                    count - 1
                } else {
                    cur - 1
                };
                st.active_search_idx = Some(next);
                active = Some(next);
                jump_to_match(&mut st, next);
            }
        }
        self.canvas.queue_draw();
        (count, active)
    }

    pub fn clear_search(&self) {
        if let Ok(mut st) = self.inner.try_borrow_mut() {
            st.search_matches.clear();
            st.active_search_idx = None;
        }
        self.canvas.queue_draw();
    }

    pub fn clear_scrollback(&self) {
        if let Ok(mut st) = self.inner.try_borrow_mut() {
            st.emulator.screen.clear_scrollback();
            st.search_matches.clear();
            st.active_search_idx = None;
            st.render_cache.invalidate_all();
        }
        self.canvas.queue_draw();
    }

    pub fn current_cwd(&self) -> Option<PathBuf> {
        let Ok(st) = self.inner.try_borrow() else {
            return None;
        };
        if let Some(osc_cwd) = st.emulator.screen.cwd() {
            let p = PathBuf::from(osc_cwd);
            if p.is_dir() {
                return Some(p);
            }
        }
        st.pty.current_working_directory()
    }

    pub fn display_title(&self) -> String {
        let Ok(st) = self.inner.try_borrow() else {
            return "Terminal".into();
        };
        if !st.emulator.screen.title().trim().is_empty() {
            return st.emulator.screen.title().trim().to_string();
        }
        if let Some(proc_name) = st.pty.foreground_process_name() {
            if let Some(cwd) = &st.last_cwd {
                let short_dir = std::path::Path::new(cwd)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(cwd);
                return format!("{proc_name} · {short_dir}");
            }
            return proc_name;
        }
        "Terminal".to_string()
    }

    pub fn has_active_foreground_process(&self) -> bool {
        self.inner
            .try_borrow()
            .map(|s| s.pty.has_active_foreground_process())
            .unwrap_or(false)
    }

    pub fn exit_badge(&self) -> Option<String> {
        self.inner.try_borrow().ok().and_then(|s| {
            s.exit_info.map(|info| match (info.code, info.signal) {
                (Some(0), _) => "exit 0".to_string(),
                (Some(c), _) => format!("exit {c}"),
                (None, Some(sig)) => format!("sig {sig}"),
                _ => "exited".to_string(),
            })
        })
    }
}

fn jump_to_match(st: &mut PaneInner, idx: usize) {
    let Some(m) = st.search_matches.get(idx).copied() else {
        return;
    };
    let sb_len = st.emulator.screen.scrollback.len();
    let rows = st.emulator.screen.rows();
    if m.abs_line < sb_len {
        let target_offset = sb_len.saturating_sub(m.abs_line).saturating_add(rows / 3);
        st.emulator.screen.set_scroll_offset(target_offset);
    } else {
        st.emulator.screen.set_scroll_offset(0);
    }
}

pub enum PaneTree {
    Leaf(Rc<TerminalPane>),
    Split {
        axis: SplitAxis,
        paned: gtk4::Paned,
        first: Box<PaneTree>,
        second: Box<PaneTree>,
    },
}

impl PaneTree {
    pub fn widget(&self) -> gtk4::Widget {
        match self {
            Self::Leaf(pane) => pane.frame.clone().upcast::<gtk4::Widget>(),
            Self::Split { paned, .. } => paned.clone().upcast::<gtk4::Widget>(),
        }
    }

    pub fn collect_panes(&self, out: &mut Vec<Rc<TerminalPane>>) {
        match self {
            Self::Leaf(pane) => out.push(Rc::clone(pane)),
            Self::Split { first, second, .. } => {
                first.collect_panes(out);
                second.collect_panes(out);
            }
        }
    }

    pub fn find_pane(&self, id: u64) -> Option<Rc<TerminalPane>> {
        match self {
            Self::Leaf(p) => (p.id == id).then(|| Rc::clone(p)),
            Self::Split { first, second, .. } => {
                first.find_pane(id).or_else(|| second.find_pane(id))
            }
        }
    }

    pub fn split_target(
        self,
        target_id: u64,
        axis: SplitAxis,
        new_pane: Rc<TerminalPane>,
    ) -> (Self, bool) {
        match self {
            Self::Leaf(existing) if existing.id == target_id => {
                let orientation = match axis {
                    SplitAxis::Vertical => gtk4::Orientation::Horizontal,
                    SplitAxis::Horizontal => gtk4::Orientation::Vertical,
                };
                let paned = gtk4::Paned::new(orientation);
                paned.set_hexpand(true);
                paned.set_hexpand_set(true);
                paned.set_vexpand(true);
                paned.set_vexpand_set(true);
                paned.set_wide_handle(true);
                paned.set_shrink_start_child(false);
                paned.set_shrink_end_child(false);

                let cur_w = existing.frame.width();
                let cur_h = existing.frame.height();
                if axis == SplitAxis::Vertical && cur_w > 40 {
                    paned.set_position(cur_w / 2);
                } else if axis == SplitAxis::Horizontal && cur_h > 40 {
                    paned.set_position(cur_h / 2);
                }

                paned.set_start_child(Some(&existing.frame));
                paned.set_end_child(Some(&new_pane.frame));

                (
                    Self::Split {
                        axis,
                        paned,
                        first: Box::new(Self::Leaf(existing)),
                        second: Box::new(Self::Leaf(new_pane)),
                    },
                    true,
                )
            }
            Self::Leaf(other) => (Self::Leaf(other), false),
            Self::Split {
                axis: cur_axis,
                paned,
                first,
                second,
            } => {
                if first.find_pane(target_id).is_some() {
                    paned.set_start_child(gtk4::Widget::NONE);
                    let (new_first, did_split) = first.split_target(target_id, axis, new_pane);
                    let w = new_first.widget();
                    paned.set_start_child(Some(&w));
                    (
                        Self::Split {
                            axis: cur_axis,
                            paned,
                            first: Box::new(new_first),
                            second,
                        },
                        did_split,
                    )
                } else if second.find_pane(target_id).is_some() {
                    paned.set_end_child(gtk4::Widget::NONE);
                    let (new_second, did_split) = second.split_target(target_id, axis, new_pane);
                    let w = new_second.widget();
                    paned.set_end_child(Some(&w));
                    (
                        Self::Split {
                            axis: cur_axis,
                            paned,
                            first,
                            second: Box::new(new_second),
                        },
                        did_split,
                    )
                } else {
                    (
                        Self::Split {
                            axis: cur_axis,
                            paned,
                            first,
                            second,
                        },
                        false,
                    )
                }
            }
        }
    }

    pub fn remove_target(self, target_id: u64) -> Option<Self> {
        match self {
            Self::Leaf(pane) => {
                if pane.id == target_id {
                    None
                } else {
                    Some(Self::Leaf(pane))
                }
            }
            Self::Split {
                axis,
                paned,
                first,
                second,
            } => {
                if first.find_pane(target_id).is_some() {
                    paned.set_start_child(gtk4::Widget::NONE);
                    match first.remove_target(target_id) {
                        Some(remaining_first) => {
                            let w = remaining_first.widget();
                            paned.set_start_child(Some(&w));
                            Some(Self::Split {
                                axis,
                                paned,
                                first: Box::new(remaining_first),
                                second,
                            })
                        }
                        None => {
                            paned.set_end_child(gtk4::Widget::NONE);
                            Some(*second)
                        }
                    }
                } else if second.find_pane(target_id).is_some() {
                    paned.set_end_child(gtk4::Widget::NONE);
                    match second.remove_target(target_id) {
                        Some(remaining_second) => {
                            let w = remaining_second.widget();
                            paned.set_end_child(Some(&w));
                            Some(Self::Split {
                                axis,
                                paned,
                                first,
                                second: Box::new(remaining_second),
                            })
                        }
                        None => {
                            paned.set_start_child(gtk4::Widget::NONE);
                            Some(*first)
                        }
                    }
                } else {
                    Some(Self::Split {
                        axis,
                        paned,
                        first,
                        second,
                    })
                }
            }
        }
    }

    pub fn to_saved_layout(&self) -> SavedPaneLayout {
        match self {
            Self::Leaf(pane) => {
                let cwd = pane.current_cwd().map(|p| p.to_string_lossy().into_owned());
                let profile_name = pane.inner.try_borrow().ok().map(|s| s.profile_name.clone());
                SavedPaneLayout::Leaf {
                    working_directory: cwd,
                    profile_name,
                }
            }
            Self::Split {
                axis,
                paned,
                first,
                second,
            } => {
                let total = match axis {
                    SplitAxis::Vertical => paned.width(),
                    SplitAxis::Horizontal => paned.height(),
                };
                let ratio = if total > 20 {
                    (paned.position() as f64 / total as f64).clamp(0.15, 0.85)
                } else {
                    0.5
                };
                SavedPaneLayout::Split {
                    axis: *axis,
                    ratio,
                    first: Box::new(first.to_saved_layout()),
                    second: Box::new(second.to_saved_layout()),
                }
            }
        }
    }
}

pub fn gdk_to_modifiers(state: gdk::ModifierType) -> Modifiers {
    let mut m = Modifiers::empty();
    if state.contains(gdk::ModifierType::SHIFT_MASK) {
        m.insert(Modifiers::SHIFT);
    }
    if state.contains(gdk::ModifierType::ALT_MASK) {
        m.insert(Modifiers::ALT);
    }
    if state.contains(gdk::ModifierType::CONTROL_MASK) {
        m.insert(Modifiers::CTRL);
    }
    if state.contains(gdk::ModifierType::SUPER_MASK) {
        m.insert(Modifiers::SUPER);
    }
    m
}

pub fn gdk_key_to_keycode(key: gdk::Key) -> Option<KeyCode> {
    match key {
        gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::ISO_Enter => Some(KeyCode::Enter),
        gdk::Key::Tab | gdk::Key::KP_Tab => Some(KeyCode::Tab),
        gdk::Key::ISO_Left_Tab => Some(KeyCode::BackTab),
        gdk::Key::BackSpace => Some(KeyCode::Backspace),
        gdk::Key::Escape => Some(KeyCode::Escape),
        gdk::Key::Up | gdk::Key::KP_Up => Some(KeyCode::Up),
        gdk::Key::Down | gdk::Key::KP_Down => Some(KeyCode::Down),
        gdk::Key::Right | gdk::Key::KP_Right => Some(KeyCode::Right),
        gdk::Key::Left | gdk::Key::KP_Left => Some(KeyCode::Left),
        gdk::Key::Home | gdk::Key::KP_Home => Some(KeyCode::Home),
        gdk::Key::End | gdk::Key::KP_End => Some(KeyCode::End),
        gdk::Key::Insert | gdk::Key::KP_Insert => Some(KeyCode::Insert),
        gdk::Key::Delete | gdk::Key::KP_Delete => Some(KeyCode::Delete),
        gdk::Key::Page_Up | gdk::Key::KP_Page_Up => Some(KeyCode::PageUp),
        gdk::Key::Page_Down | gdk::Key::KP_Page_Down => Some(KeyCode::PageDown),
        gdk::Key::F1 => Some(KeyCode::F(1)),
        gdk::Key::F2 => Some(KeyCode::F(2)),
        gdk::Key::F3 => Some(KeyCode::F(3)),
        gdk::Key::F4 => Some(KeyCode::F(4)),
        gdk::Key::F5 => Some(KeyCode::F(5)),
        gdk::Key::F6 => Some(KeyCode::F(6)),
        gdk::Key::F7 => Some(KeyCode::F(7)),
        gdk::Key::F8 => Some(KeyCode::F(8)),
        gdk::Key::F9 => Some(KeyCode::F(9)),
        gdk::Key::F10 => Some(KeyCode::F(10)),
        gdk::Key::F11 => Some(KeyCode::F(11)),
        gdk::Key::F12 => Some(KeyCode::F(12)),
        gdk::Key::plus | gdk::Key::KP_Add => Some(KeyCode::Char('+')),
        gdk::Key::minus | gdk::Key::KP_Subtract => Some(KeyCode::Char('-')),
        _ => key.to_unicode().map(KeyCode::Char),
    }
}

pub fn drag_autoscroll_delta(y: f64, canvas_h: f64) -> isize {
    if canvas_h <= 16.0 {
        return 0;
    }
    let top_edge = (CANVAS_PAD_PX as f64) + 2.0;
    if y <= top_edge {
        if y < -28.0 {
            3
        } else if y < -4.0 {
            2
        } else {
            1
        }
    } else {
        let bottom_edge = canvas_h - (CANVAS_PAD_PX as f64) - 2.0;
        if y >= bottom_edge {
            if y > canvas_h + 28.0 {
                -3
            } else if y > canvas_h + 4.0 {
                -2
            } else {
                -1
            }
        } else {
            0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::drag_autoscroll_delta;

    #[test]
    fn drag_autoscroll_scrolls_up_above_top_and_down_below_bottom() {
        assert_eq!(drag_autoscroll_delta(150.0, 500.0), 0);
        assert_eq!(drag_autoscroll_delta(2.0, 500.0), 1);
        assert_eq!(drag_autoscroll_delta(-10.0, 500.0), 2);
        assert_eq!(drag_autoscroll_delta(-40.0, 500.0), 3);
        assert_eq!(drag_autoscroll_delta(495.0, 500.0), -1);
        assert_eq!(drag_autoscroll_delta(510.0, 500.0), -2);
        assert_eq!(drag_autoscroll_delta(540.0, 500.0), -3);
        assert_eq!(drag_autoscroll_delta(-10.0, 0.0), 0);
    }
}
