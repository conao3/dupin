use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use rune::{App, AppSpec, WindowOptions, WindowSpec};

use crate::{backdrop, control, hotkey, latency, log, prefs, scripts, settings, trace, ui, update, view};

/// The panel with nothing below the field: the window's first size, before it fits its content.
pub(crate) const HEADER_HEIGHT: f32 = view::HEADER_H;
/// San Francisco's family, as its file names it (`dupin_mac::font::system_ui_font`).
const FAMILIES: (&str, &str) = ("System Font", "ui-monospace");

pub(crate) fn run() {
    let headless = rune::tooling::is_headless();
    if !headless {
        std::thread::spawn(|| {
            if let Err(error) = dupin_mac::file_ops::FileTransfers::default().recover_abandoned_copies() {
                log::warn(&format!("couldn't clean up abandoned copies: {error}"));
            }
        });
        rune::prewarm_gpu();
    }
    let paths = settings::Paths::discover();
    let (config, locked_keys, config_problem) = settings::load(&paths);
    // The system font instead of Rune's embedded Inter, which the build leaves out.
    let fonts: &'static [&'static [u8]] = match dupin_mac::font::system_ui_font() {
        Some(font) => Box::leak(Box::new([font])),
        None => {
            log::warn("couldn't map the system font; text falls back through CoreText");
            &[]
        }
    };

    let spec = AppSpec {
        setup: Some(ui::Ui::setup),
        poll: Some(ui::Ui::poll),
        on_key: Some(ui::Ui::unfocused_key),
        fonts,
        families: FAMILIES,
        ..AppSpec::new(
            "Dupin",
            (config.theme.panel_width as f32, HEADER_HEIGHT),
            || unreachable!(),
            view::view,
        )
    };
    // Blend in sRGB as Core Animation does, so the translucent frost over the glass reads as a
    // native layer would.
    let app = App::new(spec)
        .windowless()
        .accessory()
        .fit_content_height()
        .srgb_blend(true)
        .compositor(backdrop::Backdrop::default());
    let handle = app.handle();
    let _control = if headless {
        None
    } else {
        let panel = handle.clone();
        match control::Server::start(move |call| panel.update(move |s, tx| s.control(call, tx))) {
            Ok(server) => Some(server),
            Err(error) => {
                log::warn(&format!("local control unavailable: {error}"));
                None
            }
        }
    };
    let binding = Arc::new(hotkey::Binding::new(handle.clone()));

    // The settings window: an ordinary titled window, made when ⌘, first opens it.
    let prefs = App::new(AppSpec {
        fonts,
        families: FAMILIES,
        on_key: Some(prefs::Prefs::key),
        ..AppSpec::new("Dupin Settings", prefs::SIZE, || unreachable!(), prefs::view)
    })
    .windowless()
    .on_window(|window| {
        remember_frame(window, "Dupin Settings");
        trace::settings("created");
    })
    .on_ready(|_| trace::settings("ready"))
    .on_focus(|s, focused, _| {
        if focused {
            s.refresh_login_item();
            s.refresh_permissions();
            s.refresh_hotkey();
        }
        trace::settings(if focused { "focused" } else { "unfocused" });
    })
    .on_close(prefs::Prefs::closed);
    let prefs_handle = prefs.handle();
    crate::stored::on_change({
        let prefs = prefs_handle.clone();
        move || prefs.update(|_, _| {})
    });
    let calendar_access = dupin_mac::privacy::CalendarAccess::new({
        let panel = handle.clone();
        let prefs = prefs_handle.clone();
        move || {
            panel.update(ui::Ui::calendar_access_changed);
            prefs.update(|s, _| s.refresh_permissions());
        }
    });
    let running = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let scripts = App::new(AppSpec {
        fonts,
        families: FAMILIES,
        on_key: Some(scripts::output::Output::key),
        ..AppSpec::new(
            "Dupin Script Output",
            (900.0, 600.0),
            || unreachable!(),
            scripts::output::view,
        )
    })
    .windowless()
    .srgb_blend(true)
    .on_window(|window| remember_frame(window, "Dupin Script Output"))
    .on_close(scripts::output::Output::closed);
    let scripts_handle = scripts.handle();
    let scripts = scripts.init({
        let panel = handle.clone();
        move || scripts::output::Output::new(panel)
    });
    let settings = Arc::new(settings::Service::new(paths, {
        let panel = handle.clone();
        move |update| panel.update(move |s, tx| s.reload_config(update, tx))
    }));
    settings::overlay::on_synced({
        let settings = Arc::downgrade(&settings);
        move || {
            if let Some(settings) = settings.upgrade() {
                settings.reread();
            }
        }
    });
    let updater = update::Updater::start(config.auto_update, handle.clone(), prefs_handle.clone());
    let current_config = Rc::new(RefCell::new(config.clone()));
    let welcome = prefs::welcome::first_run();
    if !headless {
        let telemetry = crate::telemetry::start(config.telemetry);
        // The welcome opens now, and says what the ping sends.
        if welcome {
            telemetry.notice_shown();
        }
    }
    let prefs = prefs.init({
        let calendar_access = calendar_access.clone();
        let locked_keys = locked_keys.clone();
        let (config, binding, panel, me, updater, settings, running) = (
            current_config.clone(),
            binding.clone(),
            handle.clone(),
            prefs_handle.clone(),
            updater.clone(),
            settings.clone(),
            running.clone(),
        );
        move || {
            prefs::Prefs::new(
                (config, locked_keys),
                binding,
                (panel, me, running),
                updater,
                settings,
                welcome,
                calendar_access,
            )
        }
    });
    if welcome {
        prefs_handle.open();
    }

    let settings_window = prefs_handle.clone();
    let radius = config.theme.corner_radius as f32;
    let mut registered = false;
    let quick_look = Rc::new(RefCell::new(None));
    let app = app
        .init({
            let handle = handle.clone();
            let quick_look = quick_look.clone();
            let configuration = ui::Configuration {
                values: current_config,
                locked_keys,
                hotkey: binding.clone(),
                files: settings.clone(),
            };
            move || {
                let mut ui = ui::Ui::new(
                    ui::Windows {
                        panel: handle,
                        prefs: prefs_handle,
                        scripts: scripts_handle,
                    },
                    updater,
                    configuration,
                    match rune::tooling::is_headless() {
                        true => crate::store::headless_history(),
                        false => dupin_core::History::default(),
                    },
                    calendar_access,
                    quick_look,
                    running,
                );
                ui.config_problem = config_problem;
                ui
            }
        })
        .on_ready(move |window| {
            let panel = window.clone();
            handle.update(move |ui, _| ui.set_panel_window(panel));
            install_quick_look(window, &handle, &quick_look);
            // Once per process: a launcher window is made once and kept, but be explicit.
            if !std::mem::replace(&mut registered, true) {
                binding.register_at_launch(&config, !welcome);
                settings_window.update(|s, _| s.reflect_launch_hotkey());
                settings.activate();
            }
        })
        .on_frame_encoded(|frame| {
            trace::frame(frame);
            latency::frame(frame);
        })
        .on_quit(ui::Ui::stop_child_processes)
        .on_close(ui::Ui::closed)
        .on_reopen(ui::Ui::reopened)
        .on_focus(ui::Ui::focus_changed);

    rune::run_windows(move |_| {
        // AppKit rounds the panel and its shadow; the view also clips, for headless renders.
        let options = WindowOptions::launcher_panel().macos(|native| native.corner_radius(radius));
        let panel: rune::AnyWindowSpec = WindowSpec::from_app("panel", app)
            .configured_options(options)
            .into();
        let prefs: rune::AnyWindowSpec = {
            #[cfg(target_os = "macos")]
            {
                use objc2_app_kit::NSWindowCollectionBehavior as Behavior;

                let collection_behavior =
                    (Behavior::MoveToActiveSpace | Behavior::FullScreenAuxiliary).bits();
                WindowSpec::from_app("prefs", prefs)
                    .configured_options(
                        WindowOptions {
                            min_size: Some(prefs::MIN_SIZE),
                            ..Default::default()
                        }
                        .macos(rune::MacWindowOptions::default().collection_behavior(collection_behavior)),
                    )
                    .into()
            }
            #[cfg(not(target_os = "macos"))]
            {
                WindowSpec::from_app("prefs", prefs)
                    .options(WindowOptions {
                        min_size: Some(prefs::MIN_SIZE),
                        ..Default::default()
                    })
                    .into()
            }
        };
        let scripts: rune::AnyWindowSpec = WindowSpec::from_app("scripts", scripts)
            .options(WindowOptions {
                min_size: Some((720.0, 420.0)),
                ..Default::default()
            })
            .into();
        [panel, prefs, scripts]
    });
}

/// Open the window where the user last left it, at the size they left it, across launches.
fn remember_frame(window: &rune::WindowHandle, name: &str) {
    if rune::tooling::is_headless() {
        return;
    }
    use rune::raw_window_handle::RawWindowHandle;
    let saved = window.with_raw_handle(|handle| match handle.as_raw() {
        // SAFETY: Rune lends this NSView only for the duration of `with_raw_handle`, on the
        // main thread, and AppKit copies the name.
        RawWindowHandle::AppKit(appkit) => unsafe { dupin_mac::window::autosave_frame(appkit.ns_view, name) },
        _ => false,
    });
    if !matches!(saved, Ok(true)) {
        log::warn(&format!("couldn't remember where the {name} window was left"));
    }
}

fn install_quick_look(
    window: &rune::WindowHandle,
    app: &rune::AppHandle<ui::Ui>,
    slot: &Rc<RefCell<Option<dupin_mac::quick_look::Previewer>>>,
) {
    if rune::tooling::headless_run().is_some() {
        return;
    }
    use rune::raw_window_handle::RawWindowHandle;
    let app = app.clone();
    let attached = window.with_raw_handle(|handle| match handle.as_raw() {
        RawWindowHandle::AppKit(appkit) => {
            // SAFETY: Rune lends this NSView only for the duration of `with_raw_handle`; attach
            // retains it before adding the responder proxy.
            unsafe {
                dupin_mac::quick_look::Previewer::attach(appkit.ns_view, move || {
                    app.update(|state, tx| state.preview_panel_resigned(tx));
                })
            }
        }
        _ => None,
    });
    match attached {
        Ok(Some(previewer)) => *slot.borrow_mut() = Some(previewer),
        Ok(None) => crate::log::warn("couldn't attach the Quick Look responder"),
        Err(error) => crate::log::warn(&format!("couldn't access the panel's native view: {error}")),
    }
}
