//! Browser host for the launcher panel. Fixture catalogues answer the session's searches on
//! the browser thread, and it simulates app launches in memory.

mod fixtures;

use std::convert::identity;

use dupin_backdrop::{Backdrop, Inputs, MARK, NO_KEYSTROKE, Scene};
use dupin_core::catalogue::Catalogue;
use dupin_core::config::Theme;
use dupin_core::{
    Action, CommandId, CommandRegistry, CommandSpec, Delivery, Effect, History, Intent, QueryEligibility,
    QueryPresentation, Session,
};
use dupin_panel::{HEADER_H, Icons, ResolvedTheme, divider, header, hint_row, result_row, row_key};
use rune::runtime::Runtime;
use rune::tok::type_;
use rune::{AppSpec, Cx, El, Key, KeyEvent, LiveRegion, TextEdit, Tx, col, text};

use fixtures::Shader;

const APPS: &str = "apps.search";
const SHADERS: &str = "demo.shaders";
const ROWS: usize = 5;
const APP_LIMIT: usize = 50;
const ICONS: Icons = Icons {
    symbol: |_, _, _| None,
    icon: |_, _, _| None,
};

struct Demo {
    query: TextEdit,
    session: Session,
    apps: Catalogue,
    shader_rows: Catalogue,
    shaders: Vec<Shader>,
    theme: Theme,
    launched: Option<String>,
    // Whether the page shows the panel. The shader animates only while it does, as the app's
    // does only while its panel shows.
    on_screen: bool,
    shown_at: f64,
    typed_at: f64,
}

fn presentation(placeholder: &str, chip: Option<&str>) -> QueryPresentation {
    QueryPresentation {
        placeholder: placeholder.into(),
        chip: chip.map(str::to_owned),
        empty_hint: None,
        no_results_hint: Some("No matches".into()),
        show_searching: false,
        backdrop: 0.0,
    }
}

fn clock() -> u64 {
    // Picks are held only during the tour, and the fixture does not age.
    0
}

impl Demo {
    fn new(backdrops: bool) -> Self {
        let apps = CommandId::new(APPS).unwrap();
        let shaders = CommandId::new(SHADERS).unwrap();
        let mut commands = CommandRegistry::new(if backdrops { shaders.clone() } else { apps.clone() }, None);
        commands
            .register(CommandSpec::new(
                apps.clone(),
                APP_LIMIT,
                presentation("Search apps", None),
            ))
            .unwrap();
        commands.add_keyword(&apps, "app").unwrap();
        commands
            .register(
                CommandSpec::new(
                    shaders.clone(),
                    1 + dupin_shader::EXAMPLES.len(),
                    presentation("Search shaders", Some("Backdrop")),
                )
                .with_query_eligibility(QueryEligibility::Any),
            )
            .unwrap();
        commands.add_keyword(&shaders, "shader").unwrap();

        let shaders = fixtures::shaders();
        let mut demo = Self {
            query: TextEdit::new(""),
            session: Session::with_clock(History::default(), commands, clock).unwrap(),
            apps: fixtures::apps(),
            shader_rows: fixtures::shader_rows(&shaders),
            shaders,
            theme: Theme::default(),
            launched: None,
            on_screen: true,
            shown_at: 0.0,
            typed_at: f64::NEG_INFINITY,
        };
        if backdrops {
            let shader_command = CommandId::new(SHADERS).unwrap();
            let effects = demo.session.enter_command(&shader_command, "").unwrap();
            demo.apply(effects, &mut Tx::default());
        }
        demo
    }

    fn current_shader(&self) -> Option<&Shader> {
        if self.session.command_id().as_str() == SHADERS
            && let Some(item) = self.session.selected_item()
            && let Some(shader) = self
                .shaders
                .iter()
                .find(|shader| shader.title == item.display_title())
        {
            return Some(shader);
        }
        self.shaders.first()
    }

    fn search(&mut self, command: CommandId, generation: u64, query: &str) {
        let spec = self.session.provider_spec(&command).expect("registered command");
        let catalogue = if command.as_str() == SHADERS {
            &self.shader_rows
        } else {
            &self.apps
        };
        for batch in catalogue.search(query, spec.candidate_limit(), clock()) {
            self.session
                .deliver_from(command.clone(), Delivery::Presented { generation, batch });
        }
        self.session.deliver_from(command, Delivery::Done { generation });
    }

    fn apply(&mut self, effects: Vec<Effect>, tx: &mut Tx) {
        for effect in effects {
            match effect {
                Effect::Search {
                    command,
                    generation,
                    query,
                    ..
                } => self.search(command, generation, &query),
                Effect::ClearQuery | Effect::Hide => self.query.clear(),
                Effect::ReplaceQuery(text) => self.query.replace_text(text),
                Effect::SelectQuery(range) => self.query.set_selection(range.start, range.end),
                Effect::RevealSelection if self.session.selected_item().is_some() => {
                    tx.scroll_into_view(row_key(&self.session.layout_key(self.session.selected())));
                }
                Effect::Run(Action::Open(_)) if self.session.command_id().as_str() == SHADERS => {
                    self.shown_at = tx.clock();
                }
                Effect::Run(Action::Open(path)) => {
                    self.launched = path.file_stem().map(|name| name.to_string_lossy().into_owned());
                    self.shown_at = tx.clock();
                }
                _ => {}
            }
        }
    }

    fn edited(&mut self, tx: &mut Tx) {
        self.typed_at = tx.clock();
        self.launched = None;
        let effects = self.session.set_query(&self.query.text);
        self.apply(effects, tx);
    }

    fn key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        if self.query.is_composing() || ev.mods.cmd || ev.mods.ctrl || ev.mods.alt {
            return false;
        }
        let intent = match &ev.key {
            Key::Text(text) if text == " " && !ev.mods.shift && self.query.anchor == self.query.focus => {
                Intent::Space
            }
            Key::Backspace => Intent::Backspace,
            Key::Up => Intent::Up,
            Key::Down => Intent::Down,
            Key::Enter if tx.key_repeat() => return true,
            Key::Enter => Intent::Open,
            Key::Escape => {
                self.launched = None;
                Intent::Dismiss
            }
            _ => return false,
        };
        let Some(effects) = self.session.intent(intent) else {
            return false;
        };
        self.apply(effects, tx);
        true
    }

    fn open(&mut self, id: &str, tx: &mut Tx) {
        if self.session.select_key(id)
            && let Some(effects) = self.session.intent(Intent::Open)
        {
            self.apply(effects, tx);
            tx.focus("query", false);
        }
    }
}

fn view(s: &Demo, _: &mut Cx<Demo>) -> El {
    let dark = true;
    let t = ResolvedTheme::new(&s.theme, dark);
    let session = &s.session;
    let mut parts = vec![header(session, &t, &s.query, None, ICONS, |field| {
        field
            .on_edit(|s: &mut Demo| &mut s.query)
            .on_input_change(Demo::edited)
            .on_input_key(Demo::key)
    })];

    let row_height = s.theme.row_height as f32;
    let items = session.items();
    if !items.is_empty() {
        let rows = items
            .iter()
            .enumerate()
            .map(|(index, item)| {
                let id = session.result_key(index);
                result_row(
                    item,
                    &t,
                    row_height,
                    index == session.selected(),
                    None,
                    session.accessories(index),
                    clock,
                )
                .key(row_key(&session.layout_key(index)))
                .on_press_tx(move |s: &mut Demo, tx| s.open(&id, tx))
            })
            .collect();
        parts.extend([
            divider(&t),
            dupin_panel::windowed_results(
                session,
                row_height * ROWS as f32,
                row_height,
                false,
                rows,
                identity,
                identity,
            ),
        ]);
    } else if let Some(hint) = hint_row(session, None, &t) {
        parts.extend([divider(&t), hint]);
    }

    let radius = s.theme.corner_radius as f32;
    let panel = dupin_panel::panel(
        radius,
        &t,
        dupin_panel::launcher(radius, &t, dark, s.current_shader().map(|_| MARK), parts),
    );
    // The live region is there from the first frame, so a screen reader announces what Return
    // would open; until then it takes no height, so the canvas ends where the panel does.
    let status = text(
        s.launched
            .as_ref()
            .map_or_else(String::new, |name| format!("Would open {name}")),
    )
    .key("launch-status")
    .live_region(LiveRegion::Polite)
    .font(t.font(type_::LABEL))
    .color(t.text_secondary);
    let status = if s.launched.is_some() {
        status
    } else {
        status.h(0.0)
    };
    col().w_full().child(panel).child(status)
}

fn scene(rt: &Runtime<Demo>, still: bool) -> Option<Scene> {
    let s = &rt.state;
    let module = s.current_shader()?.module.clone();
    let clock = rt.clock;
    let inputs = Inputs {
        time: if still { 10.0 } else { (clock - s.shown_at) as f32 },
        keystroke: if still {
            NO_KEYSTROKE
        } else {
            ((clock - s.typed_at) as f32).min(NO_KEYSTROKE)
        },
        query: s.query.text.chars().count() as f32,
        searching: 0.0,
        mode: s.session.command().presentation.backdrop,
        field: HEADER_H,
    };
    Some(Scene {
        module,
        inputs,
        live: s.on_screen,
    })
}

thread_local! {
    static APP: std::cell::RefCell<Option<rune::AppHandle<Demo>>> = const { std::cell::RefCell::new(None) };
}

/// Tells the panel whether the page shows it, so its shader stops drawing frames while it is
/// scrolled away or behind another tab.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
pub fn set_on_screen(on_screen: bool) {
    APP.with_borrow(|app| {
        if let Some(app) = app {
            app.update_if(move |s, _| std::mem::replace(&mut s.on_screen, on_screen) != on_screen);
        }
    });
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
pub fn mount(backdrops: bool) -> Result<(), String> {
    let width = Theme::default().panel_width as f32;
    let init: fn() -> Demo = if backdrops {
        || Demo::new(true)
    } else {
        || Demo::new(false)
    };
    let spec = AppSpec::new("Dupin", (width, HEADER_H), init, view);
    let app = rune::App::new(spec).compositor(Backdrop::new(scene));
    APP.set(Some(app.handle()));
    #[cfg(target_arch = "wasm32")]
    let app = app.canvas_id("dupin-demo").fit_content_height();
    app.try_run().map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_bundled_shader_can_be_selected_and_replayed() {
        let mut demo = Demo::new(true);
        let mut tx = Tx::default();
        assert_eq!(demo.session.items().len(), 1 + dupin_shader::EXAMPLES.len());
        demo.query.replace_text("snow");
        demo.edited(&mut tx);
        assert_eq!(demo.session.items().len(), 1);
        assert_eq!(demo.current_shader().map(|shader| shader.title), Some("Snow"));
        let effects = demo.session.intent(Intent::Open).unwrap();
        demo.apply(effects, &mut tx);
        assert_eq!(demo.query.text, "snow");
        demo.query.replace_text("zzz");
        demo.edited(&mut tx);
        assert!(demo.session.items().is_empty());
        assert_eq!(demo.current_shader().map(|shader| shader.title), Some("Flow"));
    }

    #[test]
    fn the_try_it_caption_query_puts_its_app_first() {
        let mut demo = Demo::new(false);
        let mut tx = Tx::default();
        demo.query.replace_text("map");
        demo.edited(&mut tx);
        assert_eq!(demo.session.selected_item().unwrap().display_title(), "Maps");
    }

    #[test]
    fn fixture_app_search_opens_the_selected_app_and_resets_the_panel() {
        let mut demo = Demo::new(false);
        let mut tx = Tx::default();
        demo.query.replace_text("ma");
        demo.edited(&mut tx);
        assert_eq!(demo.session.selected_item().unwrap().display_title(), "Mail");
        let effects = demo.session.intent(Intent::Down).unwrap();
        demo.apply(effects, &mut tx);
        assert_eq!(demo.session.selected_item().unwrap().display_title(), "Maps");
        let effects = demo.session.intent(Intent::Open).unwrap();
        demo.apply(effects, &mut tx);
        assert_eq!(demo.launched.as_deref(), Some("Maps"));
        assert!(demo.query.text.is_empty());
    }

    #[test]
    fn the_session_lists_keywords_and_enters_the_selected_command() {
        let mut demo = Demo::new(false);
        let mut tx = Tx::default();
        demo.query.replace_text("?");
        demo.edited(&mut tx);
        let titles: Vec<_> = demo
            .session
            .items()
            .iter()
            .map(|item| item.display_title())
            .collect();
        assert!(titles.contains(&"Backdrop"));
        let effects = demo.session.set_query("shader ");
        demo.apply(effects, &mut tx);
        assert_eq!(demo.session.command_id().as_str(), SHADERS);
        assert_eq!(demo.session.items().len(), 1 + dupin_shader::EXAMPLES.len());
    }
}
