mod action_screen;
mod calendar;
mod clipboard;
mod control;
mod effects;
mod extensions;
mod files;
mod form;
mod hotkeys;
mod keys;
mod lifecycle;
mod notices;
mod placement;
mod query;
mod reload;
mod restart;
mod scripts;
mod search;
mod selection;
mod snapshots;
mod snippets;
mod thumbnails;
mod usage;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, RwLock};

use crate::platform::{AppsProvider, AppsWatcher, quick_look::Previewer, window::DisplayNotice};
use dupin_core::{
    Backdrop, CommandId, Config, DisplaySelection, History, InputSource, Position, Rows, Searcher, Session,
};
use rune::{AppHandle, Image, ImageCache, TextEdit, Tx};

pub use self::placement::PanelScreen;
use crate::scripts::catalog::Catalog;

pub use action_screen::{ActionStage, ApplicationState, Found, SEND_TO};
pub use control::pick_indices;
pub use restart::Busy;
pub use search::ICON_SIZE;
pub use thumbnails::{PREVIEW_HEIGHT, Preview};

use action_screen::ActionScreen;
use control::{CallerHold, Picker};
pub(crate) use extensions::Extensions;
pub(crate) use form::{Draft, Entry, field_key};
use notices::Notices;
use reload::backdrop_source;
use restart::Restart;
use search::spawn_searcher;
use selection::SelectionRequest;
use snippets::{RowText, SnippetRun};

enum PendingPaste {
    Snippet(SnippetRun),
    Clipboard {
        permit: dupin_extension_bridge::Permit,
    },
    Extension {
        text: RowText,
        permit: dupin_extension_bridge::Permit,
    },
}

pub struct Windows {
    pub panel: AppHandle<Ui>,
    pub prefs: AppHandle<crate::prefs::Prefs>,
    pub scripts: AppHandle<crate::scripts::output::Output>,
}

type BoundAgainst = (
    std::collections::BTreeMap<String, dupin_core::config::HotkeyTarget>,
    Vec<String>,
    bool,
    bool,
    Vec<String>,
);

pub struct Configuration {
    pub values: Rc<RefCell<Config>>,
    pub locked_keys: crate::settings::LockedKeys,
    pub hotkey: Arc<crate::hotkey::Binding>,
    pub files: Arc<crate::settings::Service>,
}

pub struct Ui {
    pub picker: Option<Picker>,
    caller_hold: CallerHold,
    control_save: Option<(u64, crate::control::Call)>,
    pub theme: dupin_core::config::Theme,
    pub active_radius: f32,
    pub script_entry: Option<crate::scripts::entry::Entry>,
    pub script_card: Option<Arc<crate::scripts::runner::Snapshot>>,
    scripts: Arc<RwLock<Catalog>>,
    scripts_catalog_ready: bool,
    runner: crate::scripts::runner::Runner,
    _scripts_watcher: Option<crate::catalog_watch::Watch>,
    pub action_screen: Option<ActionScreen>,
    forms: Vec<form::Draft>,
    form_scratch: TextEdit,
    showing_form: bool,
    next_lookup: u64,
    notices: Notices,
    pub session: Session,
    pub query: TextEdit,
    pub config_problem: Option<String>,
    pub hotkey_problem: Option<String>,
    pub registration_notice: Option<String>,
    pub selection_permission_required: bool,
    selection_request: SelectionRequest,
    configuration: Configuration,
    quick_look: Rc<RefCell<Option<Previewer>>>,
    acknowledged_config: Config,
    bindings_applied: bool,
    bound_against: Option<BoundAgainst>,
    bound_waiting: Option<hotkeys::Waiting>,
    pub icons: HashMap<dupin_core::Icon, Image>,
    pub(crate) thumbnails: thumbnails::Thumbnails,
    visible_rows: std::ops::Range<usize>,
    pub(crate) list_offset: Rc<Cell<f32>>,
    pub list_budget: f32,
    screen: Option<placement::PanelScreen>,
    rows: Rows,
    pub shown: bool,
    #[cfg(target_os = "linux")]
    focus_lost_until: Option<f64>,
    #[cfg(target_os = "linux")]
    focus_wanted_until: Option<f64>,
    entered: dupin_core::CommandId,
    entering: bool,
    entered_at: f64,
    pub shown_at: f64,
    pub typed_at: f64,
    pub backdrop: crate::shader::Source,
    backdrop_pick: Backdrop,
    icon_cache: Option<ImageCache>,
    searchers: HashMap<CommandId, Searcher>,
    pub(crate) currency: crate::calculator::Currency,
    pub(crate) web: Arc<RwLock<crate::web::WebSearches>>,
    paste_after_close: Option<PendingPaste>,
    notice_after_close: Option<String>,
    show_after_close: bool,
    sharing: crate::platform::sharing::Picker,
    kinds: dupin_core::kind::Kinds,
    composition: crate::composition::Composition,
    panel_window: Option<rune::WindowHandle>,
    pub(crate) file_demotions: Arc<RwLock<Vec<String>>>,
    pub(crate) system_provider: Arc<crate::platform::system_commands::SystemProvider>,
    deadlines: HashMap<CommandId, (u64, f64)>,
    headless_acting: usize,
    extensions: Extensions,
    prompts: crate::platform::privacy::Prompts,
    _apps_watcher: Option<AppsWatcher>,
    pub(crate) clipboard: crate::clipboard::Clipboard,
    apps_provider: Arc<AppsProvider>,
    pins_shown: bool,
    sync: crate::sync::SyncService,
    position: Position,
    display: DisplaySelection,
    pub display_notice: Option<DisplayNotice>,
    input_source: InputSource,
    restore_input: Option<crate::platform::input_source::Previous>,
    relaunch: Option<Restart>,
    settings_after_close: bool,
    snapshots_after_close: bool,
    accessibility_after_close: bool,
    front: Arc<crate::platform::window_management::Front>,
    system_runner: crate::platform::system_commands::Runner,
    running: Arc<AtomicUsize>,
    file_transfers: crate::platform::file_ops::FileTransfers,
    updater: crate::update::Updater,
    me: AppHandle<Ui>,
    prefs: AppHandle<crate::prefs::Prefs>,
    script_output: AppHandle<crate::scripts::output::Output>,
    script_output_after_close: Option<crate::scripts::runner::RunId>,
}

impl Ui {
    pub(crate) fn set_app_pinned(&self, path: std::path::PathBuf, pinned: bool) {
        self.prefs
            .update(move |settings, _| settings.set_app_pinned(path, pinned));
    }

    pub fn new(
        windows: Windows,
        updater: crate::update::Updater,
        configuration: Configuration,
        history: History,
        prompts: crate::platform::privacy::Prompts,
        quick_look: Rc<RefCell<Option<Previewer>>>,
        running: Arc<AtomicUsize>,
    ) -> Ui {
        let Windows {
            panel: me,
            prefs,
            scripts: script_output,
        } = windows;
        let config = configuration.values.borrow().clone();
        let screen = PanelScreen::current(config.display);
        let composition = crate::composition::Composition::native(crate::platform::kinds::native());
        composition.apply(&config.advanced);
        let kinds = composition.kinds().clone();
        let app_rows = composition.rows(crate::features::apps::SOURCE);
        let apps_provider = Arc::new(match crate::features::apps::headless_roots() {
            Some(roots) => AppsProvider::with_roots(roots, app_rows),
            None => AppsProvider::standard(app_rows),
        });
        apps_provider.set_pinned(config.pinned_apps.iter().map(std::path::PathBuf::from).collect());
        let currency = crate::calculator::Currency::start({
            let me = me.clone();
            move || {
                me.update(|s, tx| {
                    if s.currency.enabled() && !s.session.query().trim().is_empty() {
                        s.refresh_default(tx);
                    }
                })
            }
        });
        currency.set_enabled(config.calculator && config.calculator_currency);
        let clipboard = crate::clipboard::Clipboard::new(&config.clipboard);
        let registration = crate::commands::register(
            &config,
            apps_provider.clone(),
            &composition,
            history,
            (!rune::tooling::is_headless()).then(|| prompts.clone()),
        )
        .expect("built-in command registration is valid");
        let runner = crate::scripts::runner::Runner::new(
            std::env::var_os("HOME")
                .map(std::path::PathBuf::from)
                .unwrap_or_default(),
            Arc::new({
                let me = me.clone();
                move |id, finished| me.update_if(move |s, tx| s.script_changed(id, finished, tx))
            }),
        );
        let scripts_watcher = crate::scripts::watch(me.clone());
        let front = Arc::new(crate::platform::window_management::Front::default());
        let bridge = crate::extensions::access::open(crate::extensions::access::Platform {
            scripts: registration.scripts.clone(),
            runner: runner.clone(),
            #[cfg(target_os = "macos")]
            prompts: prompts.clone(),
            #[cfg(target_os = "macos")]
            clipboard: clipboard.settings(),
            #[cfg(target_os = "macos")]
            front: front.clone(),
            calculator: currency.calculator(),
        });
        composition.guests().set_bridge(bridge.clone());
        clipboard.start(&bridge);
        bridge.set_listener({
            let me = me.clone();
            move |notice| me.update(move |ui, tx| ui.extension_access_changed(notice, tx))
        });
        crate::extensions::access::refresh_os_access(&bridge, &prompts);
        crate::snippets::library().on_change({
            let (me, prefs) = (me.clone(), prefs.clone());
            move || {
                me.update(Ui::snippets_changed);
                prefs.update(|prefs, _| prefs.reflect_snippets());
            }
        });
        std::thread::Builder::new()
            .name("dupin-snippets".into())
            .spawn(|| crate::snippets::library().load())
            .expect("spawn the snippets reader");
        let apps_watcher = watch_and_scan_apps(&apps_provider, &me);

        let backdrop = backdrop_source(&config.backdrop);
        let searchers = registration
            .providers
            .into_iter()
            .map(|(id, provider)| (id.clone(), spawn_searcher(me.clone(), id, provider)))
            .collect();
        let sources = registration.session.command_ids();
        let entered = registration.session.command_id().clone();
        prefs.update(move |prefs, _| prefs.snapshots.set_sources(sources));
        me.update(|s, tx| s.refresh_default(tx));
        let mut query = TextEdit::new("");
        query.focused = true;
        let mut ui = Ui {
            script_output,
            script_output_after_close: None,
            script_entry: None,
            script_card: None,
            scripts: registration.scripts,
            scripts_catalog_ready: scripts_watcher.is_none(),
            runner,
            _scripts_watcher: scripts_watcher,
            picker: None,
            control_save: None,
            theme: config.theme.clone(),
            active_radius: config.theme.corner_radius as f32,
            action_screen: None,
            forms: Vec::new(),
            form_scratch: TextEdit::new(""),
            showing_form: false,
            next_lookup: 0,
            notices: Notices::default(),
            acknowledged_config: config.clone(),
            bindings_applied: false,
            bound_against: None,
            bound_waiting: None,
            session: registration.session,
            query,
            config_problem: None,
            hotkey_problem: None,
            registration_notice: registration.notice,
            selection_permission_required: false,
            selection_request: SelectionRequest::Idle,
            icons: HashMap::new(),
            thumbnails: thumbnails::Thumbnails::new(),
            visible_rows: 0..0,
            list_offset: Rc::default(),
            list_budget: crate::view::list_fit(
                screen.map(|screen| screen.list_room(config.theme.panel_width, config.position)),
                config.rows,
                f32::from(config.theme.row_height),
            )
            .budget,
            screen,
            rows: config.rows,
            shown: false,
            #[cfg(target_os = "linux")]
            focus_lost_until: None,
            #[cfg(target_os = "linux")]
            focus_wanted_until: None,
            entered,
            entering: false,
            entered_at: f64::NEG_INFINITY,
            shown_at: 0.0,
            caller_hold: CallerHold::default(),
            typed_at: f64::NEG_INFINITY,
            backdrop,
            backdrop_pick: config.backdrop.clone(),
            icon_cache: None,
            searchers,
            currency,
            web: registration.web,
            paste_after_close: None,
            notice_after_close: None,
            show_after_close: false,
            sharing: crate::platform::sharing::Picker::default(),
            kinds,
            composition,
            panel_window: None,
            file_demotions: registration.file_demotions,
            system_provider: registration.system_provider,
            deadlines: HashMap::new(),
            headless_acting: 0,
            extensions: Extensions::new(bridge, registration.ports),
            prompts,
            _apps_watcher: apps_watcher,
            clipboard,
            apps_provider,
            pins_shown: config.show_recent,
            sync: match rune::tooling::is_headless() {
                true => crate::sync::SyncService::disabled(),
                false => crate::sync::SyncService::start(&config.sync, {
                    let me = me.clone();
                    move |update| me.update(move |ui, _| ui.usage_changed(update))
                }),
            },
            position: config.position,
            display: config.display,
            display_notice: None,
            input_source: config.input_source.clone(),
            configuration,
            restore_input: None,
            relaunch: None,
            settings_after_close: false,
            snapshots_after_close: false,
            accessibility_after_close: false,
            front,
            system_runner: if cfg!(test) || rune::tooling::is_headless() {
                |_| Err("System commands are unavailable in headless runs.".into())
            } else {
                crate::platform::system_commands::run
            },
            running,
            file_transfers: crate::platform::file_ops::FileTransfers::default(),
            updater,
            quick_look,
            me,
            prefs,
        };
        ui.watch_extensions(config.extensions);
        ui
    }

    pub(crate) fn grows_up(&self) -> bool {
        self.position.grows_up()
    }

    pub fn poll(&mut self, clock: f64, tx: &mut Tx) -> bool {
        crate::extensions::play_headless_copies(clock);
        self.poll_picker(clock, tx);
        #[cfg(target_os = "linux")]
        self.poll_focus(clock, tx);
        let notice_expired = self.notices.expire(clock);
        self.poll_searches(clock, tx) || notice_expired
    }
}

fn watch_and_scan_apps(apps: &Arc<AppsProvider>, me: &AppHandle<Ui>) -> Option<AppsWatcher> {
    let watcher = apps.watch({
        let me = me.clone();
        move || me.update(|s, tx| s.refresh_default(tx))
    });
    let watcher = match watcher {
        Ok(watcher) => Some(watcher),
        Err(error) => {
            crate::log::warn(&format!("couldn't watch installed apps: {error}"));
            None
        }
    };
    let warm = apps.clone();
    std::thread::spawn(move || warm.warm());
    watcher
}
