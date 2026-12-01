//! The website's Appearance demo: Settings → Appearance as the app draws it (`dupin-settings`),
//! over a theme and backdrop kept in memory instead of config.toml. Picking a backdrop runs the
//! app's own shader (`dupin-shader`, `dupin-backdrop`) in the preview.

mod preview;

use std::sync::Arc;

use dupin_backdrop::{Inputs, MARK, NO_KEYSTROKE, Scene};
use dupin_core::Backdrop;
use dupin_core::config::Theme;
use dupin_settings::appearance::{self, BACKDROP, Host, PREVIEW_W};
use dupin_settings::controls::menu_anchor;
use dupin_settings::{page_content, page_panel};
use rune::runtime::Runtime;
use rune::{AppSpec, Color, Cx, El, Key, KeyEvent, PopupItem, PopupMenu, Tx, row};

const FLOW: &str = "flow";
const OFF: &str = "off";
/// Where a Mac keeps the shaders folder, which a browser has none of.
const SHADERS_FOLDER: &str = "~/.config/dupin/shaders";
/// The families Rune's web build embeds, as the Font menu's installed ones.
const FAMILIES: [&str; 2] = ["Inter", "IBM Plex Mono"];
/// The first and last controls Tab reaches, past which it goes on to the page around the demo:
/// the preview's appearance, whose selected segment takes Tab, and the Backdrop menu.
const FIRST_STOP: &str = "preview-appearance";
const LAST_STOP: &str = "backdrop-trigger";

/// An example shader: the `backdrop` config.toml would name it by, its title and its module.
struct Example {
    pick: String,
    title: &'static str,
    module: Arc<str>,
}

struct Demo {
    theme: Theme,
    backdrop: Backdrop,
    preview_dark: Option<bool>,
    flow: Arc<str>,
    examples: Vec<Example>,
    /// When the backdrop was picked, which its shader's entrance plays from.
    shown_at: f64,
    /// Whether the page shows the demo. The backdrop animates only while it does, as the app's
    /// does only while its panel shows.
    on_screen: bool,
}

impl Default for Demo {
    fn default() -> Self {
        let examples = dupin_shader::EXAMPLES
            .iter()
            .filter_map(|(name, title, source)| {
                let module = dupin_shader::compile(source, dupin_shader::naga_only).ok()?;
                Some(Example {
                    // As the app's Settings names its copy of an example beside config.toml.
                    pick: format!("shaders/{name}.wgsl"),
                    title,
                    module,
                })
            })
            .collect();
        Demo {
            theme: Theme::default(),
            // The app starts with no backdrop; the page starts with one so there is one to see.
            backdrop: Backdrop::Flow,
            preview_dark: None,
            flow: dupin_shader::builtin(),
            examples,
            shown_at: 0.0,
            on_screen: true,
        }
    }
}

impl Demo {
    fn example(&self, pick: &str) -> Option<&Example> {
        self.examples.iter().find(|e| e.pick == pick)
    }

    /// The module the preview's backdrop draws, `None` for no backdrop.
    fn module(&self) -> Option<&Arc<str>> {
        match &self.backdrop {
            Backdrop::Flow => Some(&self.flow),
            Backdrop::File(pick) => self.example(pick).map(|e| &e.module),
            Backdrop::Off | Backdrop::Package { .. } => None,
        }
    }

    /// The Backdrop menu's answer: the id of the item picked, as `pick_backdrop` listed it.
    fn set_backdrop(&mut self, id: &str, tx: &mut Tx) {
        self.backdrop = match id {
            FLOW => Backdrop::Flow,
            OFF => Backdrop::Off,
            pick if self.example(pick).is_some() => Backdrop::File(pick.to_owned()),
            _ => return,
        };
        self.shown_at = tx.clock();
    }
}

impl Host for Demo {
    fn theme(&self) -> &Theme {
        &self.theme
    }

    fn set_theme(&mut self, change: impl FnOnce(&mut Theme)) {
        change(&mut self.theme);
    }

    fn locked(&self, _: &str) -> bool {
        false
    }

    fn lock_note(&self, _: bool) -> Option<&'static str> {
        None
    }

    /// The preview takes a new radius at once, so nothing waits for a relaunch.
    fn active_radius(&self) -> u16 {
        self.theme.corner_radius
    }

    fn preview_dark(&self) -> Option<bool> {
        self.preview_dark
    }

    fn set_preview_dark(&mut self, dark: Option<bool>) {
        self.preview_dark = dark;
    }

    fn preview(&self, theme: &Theme, dark: bool, avail_w: f32) -> El {
        preview::panel(theme, dark, avail_w, self.module().is_some())
    }

    fn swatch(&self, palette: &Theme) -> (Color, Color) {
        let palette = preview::Palette::new(palette, false);
        (palette.card, palette.accent)
    }

    fn font_families(&self) -> Vec<String> {
        FAMILIES.map(str::to_owned).into()
    }

    fn backdrop_title(&self) -> String {
        match &self.backdrop {
            Backdrop::Flow => "Flow",
            Backdrop::File(pick) => self.example(pick).map_or("", |e| e.title),
            Backdrop::Off | Backdrop::Package { .. } => "Off",
        }
        .to_owned()
    }

    /// The app's menu without what only a Mac has: files in the shaders folder and packages.
    fn pick_backdrop(&mut self, tx: &mut Tx) {
        let selected = match &self.backdrop {
            Backdrop::Flow => FLOW,
            Backdrop::File(pick) => pick,
            Backdrop::Off | Backdrop::Package { .. } => OFF,
        };
        let item = |id: &str, title: &str| PopupItem::new(id, title).checked(id == selected);
        let menu = PopupMenu::new()
            .item(item(FLOW, "Flow"))
            .item(item(OFF, "Off"))
            .separator()
            .items(self.examples.iter().map(|e| item(&e.pick, e.title)))
            .selected(selected);
        tx.popup_menu(menu, menu_anchor(BACKDROP), |s: &mut Demo, picked, tx| {
            if let Some(id) = picked {
                s.set_backdrop(id, tx);
            }
        });
    }

    fn shaders_folder(&self) -> String {
        SHADERS_FOLDER.to_owned()
    }

    fn open_shaders_folder(&self) -> Option<fn()> {
        None
    }
}

fn view(s: &Demo, cx: &mut Cx<Demo>) -> El {
    page(s, cx).on_key_preview(leave_on_tab)
}

fn page(s: &Demo, cx: &mut Cx<Demo>) -> El {
    // dupin.app is always dark, so Settings is too, whatever the visitor's system shows.
    let dark = true;
    let k = rune_theme_opencode::kit(dark);
    let hair = 1.0 / cx.env().scale;
    let body = page_content().children(appearance::page(s, k, dark));
    row()
        .key("prefs")
        .w_full()
        .fill(k.c.bg_deep)
        .child(page_panel(k, hair, "Appearance", None, None, body).ml(8.0))
}

/// Rune keeps Tab inside its app, wrapping from the last control to the first, so a keyboard
/// user who tabbed into the demo couldn't tab on down the page. Past either end, Tab is the
/// page's instead.
fn leave_on_tab(_: &mut Demo, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let mods = ev.mods;
    if ev.key != Key::Tab || mods.alt || mods.ctrl || mods.cmd || mods.logo {
        return false;
    }
    let end = if mods.shift { FIRST_STOP } else { LAST_STOP };
    if !tx.focus_within(end) {
        return false;
    }
    page::leave(mods.shift);
    true
}

/// The control Tab lands on as it comes into the demo: from above, the preview appearance's
/// selected segment, as Tab picks within a group; with `back` (Shift+Tab from below), the last
/// stop. rune-kit keys a control's segments `segment<n>`, and the preview's is the page's first.
#[cfg(any(test, target_arch = "wasm32"))]
fn entry_stop(s: &Demo, back: bool) -> String {
    if back {
        return LAST_STOP.to_owned();
    }
    let selected = match s.preview_dark {
        Some(false) => 0,
        Some(true) => 1,
        None => 2,
    };
    format!("segment{selected}")
}

fn scene(rt: &Runtime<Demo>, still: bool) -> Option<Scene> {
    let s = &rt.state;
    let module = s.module()?.clone();
    let inputs = Inputs {
        time: if still {
            10.0
        } else {
            (rt.clock - s.shown_at) as f32
        },
        keystroke: NO_KEYSTROKE,
        query: preview::QUERY.chars().count() as f32,
        searching: 0.0,
        mode: 0.0,
        field: preview::field_height(&s.theme, PREVIEW_W),
    };
    Some(Scene {
        module,
        inputs,
        live: s.on_screen,
    })
}

/// The effect slot the backdrop shader draws into, behind the preview panel's content.
fn backdrop_slot(accent: Color, dark: bool) -> El {
    rune::effect(MARK)
        .key("backdrop")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .effect_data([accent.r, accent.g, accent.b, if dark { 1.0 } else { 0.0 }])
}

#[cfg(target_arch = "wasm32")]
mod page {
    use std::cell::RefCell;

    use rune::AppHandle;
    use wasm_bindgen::prelude::*;

    use super::{Demo, entry_stop};

    /// The canvas the page mounts the demo on.
    pub(super) const CANVAS: &str = "dupin-appearance";

    thread_local! {
        static APP: RefCell<Option<AppHandle<Demo>>> = const { RefCell::new(None) };
    }

    pub(super) fn started(app: AppHandle<Demo>) {
        APP.with(|slot| *slot.borrow_mut() = Some(app));
    }

    #[wasm_bindgen(
        inline_js = "export function leave(canvas, back) { document.getElementById(canvas)?.dispatchEvent(new CustomEvent('dupinleave', { detail: { back } })); }"
    )]
    extern "C" {
        #[wasm_bindgen(js_name = leave)]
        fn leave_canvas(canvas: &str, back: bool);
    }

    /// Tell the page Tab went past the demo's last control, or with `back` before its first.
    pub(super) fn leave(back: bool) {
        leave_canvas(CANVAS, back);
    }

    /// The page calls this when Tab brings focus onto the canvas, with `back` for Shift+Tab from
    /// below: Rune's own focus is still wherever it was left.
    #[wasm_bindgen]
    pub fn enter(back: bool) {
        APP.with(|slot| {
            if let Some(app) = slot.borrow().as_ref() {
                app.update(move |s, tx| tx.focus(entry_stop(s, back), true));
            }
        });
    }

    /// Tells the demo whether the page shows it, so its backdrop stops drawing frames while it is
    /// scrolled away.
    #[wasm_bindgen]
    pub fn set_on_screen(on_screen: bool) {
        APP.with(|slot| {
            if let Some(app) = slot.borrow().as_ref() {
                app.update_if(move |s, _| std::mem::replace(&mut s.on_screen, on_screen) != on_screen);
            }
        });
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod page {
    pub(super) fn leave(_: bool) {}
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen(start))]
pub fn start() {
    let spec = AppSpec::new("Dupin Appearance settings", (720.0, 760.0), Demo::default, view);
    let app = rune::App::new(spec).compositor(dupin_backdrop::Backdrop::new(scene));
    #[cfg(target_arch = "wasm32")]
    let app = {
        page::started(app.handle());
        app.canvas_id(page::CANVAS).fit_content_height()
    };
    if let Err(e) = app.try_run() {
        eprintln!("{e}");
    }
}

#[cfg(test)]
mod tests;
