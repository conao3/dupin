use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use rune::{App, AppSpec, WindowOptions, WindowSpec};

use crate::{backdrop, control, hotkey, latency, log, prefs, scripts, settings, trace, ui, update, view};

pub(crate) const HEADER_HEIGHT: f32 = view::HEADER_H;
#[cfg(target_os = "macos")]
const FAMILIES: (&str, &str) = ("System Font", "ui-monospace");
#[cfg(target_os = "linux")]
const FAMILIES: (&str, &str) = ("sans-serif", "monospace");

pub(crate) fn run() {
    let headless = rune::tooling::is_headless();
    if !headless {
        std::thread::spawn(|| {
            if let Err(error) = crate::platform::file_ops::FileTransfers::default().recover_abandoned_copies()
            {
                log::warn(&format!("couldn't clean up abandoned copies: {error}"));
            }
        });
        rune::prewarm_gpu();
    }
    let paths = settings::Paths::discover();
    let (config, locked_keys, config_problem) = settings::load(&paths);
    #[cfg(target_os = "macos")]
    let fonts: &'static [&'static [u8]] = match crate::platform::font::system_ui_font() {
        Some(font) => Box::leak(Box::new([font])),
        None => {
            log::warn("couldn't map the system font; text falls back through CoreText");
            &[]
        }
    };

    #[cfg(target_os = "linux")]
    let fonts: &'static [&'static [u8]] = &[];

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
    let app = App::new(spec)
        .windowless()
        .accessory()
        .fit_content_height()
        .srgb_blend(true)
        .compositor(backdrop::compositor());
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
    let prompts = crate::platform::privacy::Prompts::new({
        let panel = handle.clone();
        let prefs = prefs_handle.clone();
        move |permission| {
            panel.update(move |ui, tx| ui.os_access_changed(permission, tx));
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
    let welcome = cfg!(target_os = "macos") && prefs::welcome::first_run();
    if !headless {
        let telemetry = crate::telemetry::start(config.telemetry);
        if welcome {
            telemetry.notice_shown();
        }
    }
    let prefs = prefs.init({
        let prompts = prompts.clone();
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
                prompts,
            )
        }
    });
    if welcome {
        prefs_handle.open();
    }

    let settings_window = prefs_handle.clone();
    let radius = config.theme.corner_radius as f32;
    #[cfg(target_os = "macos")]
    let mut registered = false;
    let quick_look = Rc::new(RefCell::new(None));
    #[cfg(target_os = "linux")]
    handle.update({
        let binding = binding.clone();
        let config = config.clone();
        let settings = settings.clone();
        move |_, _| {
            binding.register_at_launch(&config, true);
            settings_window.update(|s, _| s.reflect_launch_hotkey());
            settings.activate();
        }
    });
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
                    prompts,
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
            #[cfg(target_os = "macos")]
            {
                install_quick_look(window, &handle, &quick_look);
                if !std::mem::replace(&mut registered, true) {
                    binding.register_at_launch(&config, !welcome);
                    settings_window.update(|s, _| s.reflect_launch_hotkey());
                    settings.activate();
                }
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

#[cfg(target_os = "macos")]
fn remember_frame(window: &rune::WindowHandle, name: &str) {
    if rune::tooling::is_headless() {
        return;
    }
    use rune::raw_window_handle::RawWindowHandle;
    let saved = window.with_raw_handle(|handle| match handle.as_raw() {
        // SAFETY: Rune lends this NSView only for the duration of `with_raw_handle`, on the
        // main thread, and AppKit copies the name.
        RawWindowHandle::AppKit(appkit) => unsafe {
            crate::platform::window::autosave_frame(appkit.ns_view, name)
        },
        _ => false,
    });
    if !matches!(saved, Ok(true)) {
        log::warn(&format!("couldn't remember where the {name} window was left"));
    }
}

#[cfg(target_os = "linux")]
fn remember_frame(_window: &rune::WindowHandle, _name: &str) {}

#[cfg(target_os = "macos")]
fn install_quick_look(
    window: &rune::WindowHandle,
    app: &rune::AppHandle<ui::Ui>,
    slot: &Rc<RefCell<Option<crate::platform::quick_look::Previewer>>>,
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
                crate::platform::quick_look::Previewer::attach(appkit.ns_view, move || {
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
