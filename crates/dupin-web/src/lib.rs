//! The website's backdrop demo: a panel-shaped card over a backdrop shader, which a visitor types
//! into. The shaders are the app's own, compiled by `dupin-shader` and drawn by `dupin-backdrop`,
//! so the page shows what the app draws. Like the panel, everything is reached from the keyboard:
//! typing filters the shaders, ↑ and ↓ pick one, and ↩ shows it again from its entrance. On the
//! web a click on a row does what ↩ does too, since a visitor arrives with the mouse in hand.

use std::sync::Arc;

use dupin_backdrop::{Backdrop, Inputs, MARK, NO_KEYSTROKE, Scene};
use rune::runtime::Runtime;
use rune::tok::{self, type_};
use rune::{
    AppSpec, Color, Cursor, Cx, El, Key, KeyEvent, TextEdit, TextStyle, Tx, col, effect, row, text,
    text_input,
};

/// The app's default panel: `[theme]`'s width and row height, its field and list padding.
const PANEL_W: f32 = 680.0;
const FIELD_H: f32 = 64.0;
const ROW_H: f32 = 52.0;
const LIST_PAD: f32 = 6.0;
const RADIUS: f32 = 14.0;
/// How much of the theme's card colour covers the backdrop, as over the app's glass.
const FROST: f32 = 0.45;

struct Shader {
    title: &'static str,
    module: Arc<str>,
}

struct Demo {
    query: TextEdit,
    shaders: Vec<Shader>,
    /// Which of the matching shaders is selected.
    selected: usize,
    shown_at: f64,
    typed_at: f64,
}

impl Default for Demo {
    fn default() -> Self {
        let examples = dupin_shader::EXAMPLES
            .iter()
            .map(|(_, title, source)| (*title, *source));
        let shaders = std::iter::once(("Flow", dupin_shader::FLOW))
            .chain(examples)
            .filter_map(|(title, source)| {
                let module = dupin_shader::compile(source, dupin_shader::naga_only).ok()?;
                Some(Shader { title, module })
            })
            .collect();
        Demo {
            query: TextEdit::new(""),
            shaders,
            selected: 0,
            shown_at: 0.0,
            typed_at: f64::NEG_INFINITY,
        }
    }
}

impl Demo {
    /// The shaders whose title contains the query, ignoring case, in their order.
    fn matches(&self) -> Vec<&Shader> {
        let query = self.query.text.trim().to_lowercase();
        self.shaders
            .iter()
            .filter(|s| s.title.to_lowercase().contains(&query))
            .collect()
    }

    /// The selected match, or the first shader while nothing matches, so the backdrop never goes
    /// blank as a visitor types.
    fn current(&self) -> Option<&Shader> {
        self.matches()
            .get(self.selected)
            .copied()
            .or(self.shaders.first())
    }

    fn edited(&mut self, tx: &mut Tx) {
        self.typed_at = tx.clock();
        self.selected = 0;
    }

    /// What a click on a row does, as ↩ on it would: select it and play its entrance.
    fn pick(&mut self, i: usize, tx: &mut Tx) {
        self.selected = i;
        self.shown_at = tx.clock();
    }

    fn key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        let count = self.matches().len();
        match ev.key {
            Key::Down if count > 0 => self.selected = (self.selected + 1) % count,
            Key::Up if count > 0 => self.selected = (self.selected + count - 1) % count,
            Key::Enter => self.shown_at = tx.clock(),
            _ => return false,
        }
        true
    }
}

fn view(s: &Demo, _: &mut Cx<Demo>) -> El {
    // dupin.app is always dark, so the panel is too, whatever the visitor's system shows.
    let dark = true;
    let t = tok::theme(dark);
    let accent = tok::accent(0, dark);
    let ink = if dark { Color::WHITE } else { Color::BLACK };
    let field = text_input(&s.query, TextStyle::new(22.0, 400.0).lh(30.0))
        .key("query")
        .label("Search backdrops")
        .single_line()
        .autofocus()
        .grow(1.0)
        .min_w(0.0)
        .color(t.text)
        .pill_colors(accent.alpha(0.16), Some(accent))
        .placeholder("Search shaders", t.text_secondary)
        .on_edit(|s: &mut Demo| &mut s.query)
        .on_input_key(|s: &mut Demo, ev, tx| s.key(ev, tx))
        .on_input_change(|s: &mut Demo, tx| s.edited(tx));
    let header = row()
        .key("header")
        .w_full()
        .h(FIELD_H)
        .px(18.0)
        .gap(12.0)
        .center_y()
        .child(chip(accent))
        .child(field);
    let matches = s.matches();
    let mut list = col().key("results").w_full().py(LIST_PAD);
    if matches.is_empty() {
        list = list.child(
            row()
                .w_full()
                .h(ROW_H)
                .px(LIST_PAD + 10.0)
                .center_y()
                .child(text("No matches").font(type_::BODY).color(t.text_secondary)),
        );
    }
    for (i, shader) in matches.iter().enumerate() {
        let on = i == s.selected;
        list = list.child(
            row()
                .key(format!("row-{}", shader.title))
                .w_full()
                .h(ROW_H)
                .px(LIST_PAD)
                .on_press_tx(move |s: &mut Demo, tx| s.pick(i, tx))
                .child(
                    row()
                        .w_full()
                        .h_full()
                        .px(10.0)
                        .radius(8.0)
                        .center_y()
                        .fill(if on { accent } else { Color::TRANSPARENT })
                        .hover(if on { accent } else { t.hover })
                        .cursor(Cursor::Pointer)
                        .child(
                            text(shader.title)
                                .font(type_::BODY)
                                .color(if on { Color::WHITE } else { t.text })
                                .truncate(),
                        ),
                ),
        );
    }
    let panel = col()
        .key("frost")
        .w_full()
        .radius(RADIUS)
        .continuous_corners()
        .clip_rounded(RADIUS)
        .fill(t.card.alpha(FROST))
        .border(1.0, ink.alpha(0.08))
        .child(
            effect(MARK)
                .key("backdrop")
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .effect_data([accent.r, accent.g, accent.b, if dark { 1.0 } else { 0.0 }]),
        )
        .child(header)
        .child(row().w_full().h(1.0).fill(t.separator))
        .child(list);
    col().key("panel").w_full().center().child(
        col()
            .w_full()
            .max_w(PANEL_W)
            .radius(RADIUS)
            .continuous_corners()
            .fill(t.card)
            .child(panel),
    )
}

/// The command chip the app's header shows before the field once a keyword picks a command, as
/// `Shaders` would. The app adds the command's SF Symbol, which a browser doesn't have.
fn chip(accent: Color) -> El {
    row()
        .key("mode")
        .h(28.0)
        .px(10.0)
        .radius(7.0)
        .center_y()
        .fill(accent.alpha(0.16))
        .child(text("Shaders").font(type_::TITLE).color(accent))
}

fn scene(rt: &Runtime<Demo>, still: bool) -> Option<Scene> {
    let s = &rt.state;
    let module = s.current()?.module.clone();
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
        mode: 0.0,
        field: FIELD_H,
    };
    Some(Scene {
        module,
        inputs,
        live: true,
    })
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen(start))]
pub fn start() {
    let spec = AppSpec::new("Dupin backdrops", (PANEL_W, 400.0), Demo::default, view);
    let app = rune::App::new(spec).compositor(Backdrop::new(scene));
    #[cfg(target_arch = "wasm32")]
    let app = app.canvas_id("dupin-backdrops").fit_content_height();
    if let Err(e) = app.try_run() {
        eprintln!("{e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_bundled_shader_compiles_for_the_page() {
        let demo = Demo::default();
        assert_eq!(demo.shaders.len(), 1 + dupin_shader::EXAMPLES.len());
    }

    #[test]
    fn typing_filters_and_nothing_matching_keeps_a_backdrop() {
        let mut demo = Demo {
            query: TextEdit::new("snow"),
            ..Demo::default()
        };
        assert_eq!(demo.matches().len(), 1);
        demo.query = TextEdit::new("zzz");
        assert!(demo.matches().is_empty());
        assert_eq!(demo.current().map(|s| s.title), Some("Flow"));
    }
}
