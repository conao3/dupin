//! What the panel hands the backdrop compositor each frame: the panel state's module and the
//! uniforms read from the session, live only while the panel shows.

use dupin_backdrop::{Backdrop, Inputs, NO_KEYSTROKE, Scene};
use dupin_core::session::Results;
use rune::runtime::Runtime;

use crate::ui::Ui;

pub use dupin_backdrop::MARK;

pub fn compositor() -> Backdrop<Ui> {
    Backdrop::new(scene)
}

fn scene(rt: &Runtime<Ui>, still: bool) -> Option<Scene> {
    let s = &rt.state;
    let module = s.backdrop.module()?.clone();
    let clock = rt.clock;
    let inputs = Inputs {
        // Seconds since the panel showed, so a shader can play an entrance and the value
        // stays small enough for f32. Under Reduce Motion, a frame well past any entrance
        // with no keystroke or search to react to.
        time: if still { 10.0 } else { (clock - s.shown_at) as f32 },
        keystroke: if still {
            NO_KEYSTROKE
        } else {
            ((clock - s.typed_at) as f32).min(NO_KEYSTROKE)
        },
        query: s.query.text.chars().count() as f32,
        searching: (!still && matches!(s.session.results(), Results::Searching { .. })) as u8 as f32,
        mode: s.session.command().presentation.backdrop,
        field: crate::view::HEADER_H,
    };
    Some(Scene {
        module,
        inputs,
        live: s.shown,
    })
}
