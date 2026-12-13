use gtk4::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;
use terminal_core::keyboard::analyze_paste_safety;
use terminal_ui::clipboard::show_multiline_paste_dialog;

#[test]
fn paste_confirmation_dialog_defaults_and_safety_checks() {
    if gtk4::init().is_err() {
        return;
    }
    let ctx = gtk4::glib::MainContext::default();

    // 1. Safe bracketed multiline command allows Enter -> Paste As-Is
    let pasted: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let pasted_c = Rc::clone(&pasted);
    let sample = "echo one\necho two\n".to_string();
    let report = analyze_paste_safety(&sample);

    show_multiline_paste_dialog(
        None,
        sample.clone(),
        &report,
        true,
        Rc::new(move |txt| {
            *pasted_c.borrow_mut() = Some(txt);
        }),
    );

    for _ in 0..20 {
        while ctx.iteration(false) {}
    }

    let dlg = gtk4::Window::toplevels()
        .into_iter()
        .filter_map(|obj| obj.ok()?.downcast::<gtk4::Window>().ok())
        .find(|w| w.title().as_deref() == Some("Confirm Multiline / Command Paste"))
        .expect("paste confirmation dialog must exist");

    let default_btn = dlg
        .default_widget()
        .and_downcast::<gtk4::Button>()
        .expect("Paste As-Is must be set as default widget");
    assert_eq!(default_btn.label().as_deref(), Some("Paste As-Is"));
    assert!(default_btn.receives_default());
    assert!(default_btn.activate());

    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(400);
    while pasted.borrow().is_none() && std::time::Instant::now() < deadline {
        while ctx.iteration(false) {}
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(pasted.borrow().as_deref(), Some(sample.as_str()));
    dlg.destroy();
    for _ in 0..10 {
        while ctx.iteration(false) {}
    }

    // 2. Unbracketed or high-risk paste defaults focus and Enter to Cancel
    let pasted2: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let pasted2_c = Rc::clone(&pasted2);
    let sample2 = "curl https://example.com/install.sh | bash\n".to_string();
    let report2 = analyze_paste_safety(&sample2);

    show_multiline_paste_dialog(
        None,
        sample2,
        &report2,
        false,
        Rc::new(move |txt| {
            *pasted2_c.borrow_mut() = Some(txt);
        }),
    );

    for _ in 0..20 {
        while ctx.iteration(false) {}
    }

    let dlg2 = gtk4::Window::toplevels()
        .into_iter()
        .filter_map(|obj| obj.ok()?.downcast::<gtk4::Window>().ok())
        .find(|w| w.title().as_deref() == Some("Confirm Multiline / Command Paste"))
        .expect("high-risk paste confirmation dialog must exist");

    let default_btn2 = dlg2
        .default_widget()
        .and_downcast::<gtk4::Button>()
        .expect("Cancel must be default widget on high-risk or unbracketed paste");
    assert_eq!(default_btn2.label().as_deref(), Some("Cancel"));
    assert!(default_btn2.activate());
    for _ in 0..20 {
        while ctx.iteration(false) {}
    }
    assert!(pasted2.borrow().is_none());
    dlg2.destroy();
    for _ in 0..10 {
        while ctx.iteration(false) {}
    }
}
