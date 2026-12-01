//! The parts of the settings window the website draws too: a page's frame, the rows its cards
//! are made of, and the Appearance page. The app's Settings (`crates/dupin/src/prefs`) fills
//! them from config.toml; the website's demo (`crates/dupin-web-appearance`) fills them from
//! memory, so what dupin.app shows is the page the app draws.

pub mod appearance;
pub mod controls;
pub mod icons;

use rune::{El, col, el, row, text};
use rune_kit::Kit;

use self::controls::ROW_PX;

/// The page title's band, level with the traffic lights.
pub const TITLE_HEIGHT: f32 = 52.0;
/// Text on a page lines up this far in; cards reach `ROW_PX` past it.
pub const GUTTER: f32 = 32.0;

/// The column a page's cards go in, under its title.
pub fn page_content() -> El {
    col()
        .key("page-content")
        .w_full()
        .min_h(0.0)
        .px(GUTTER - ROW_PX)
        .py(12.0)
        .gap(12.0)
}

/// A page: its title, `tag` beside it and `accessory` at the trailing edge, over `body`, on the
/// raised panel that fills the window beside the sidebar. `hair` is one device pixel in points.
pub fn page_panel(
    k: &Kit,
    hair: f32,
    title: &'static str,
    tag: Option<El>,
    accessory: Option<El>,
    body: El,
) -> El {
    col()
        .key("panel")
        .role("main")
        .grow(1.0)
        .min_w(0.0)
        .mt(8.0)
        .mr(8.0)
        .mb(8.0)
        .radius(k.radius.lg)
        .fill(k.c.bg_base)
        .border(hair, k.c.border_weak)
        .padding(hair)
        .child(
            row()
                .key("page-title")
                .w_full()
                .h(TITLE_HEIGHT)
                .px(GUTTER)
                .center_y()
                .window_drag()
                .child(
                    text(title)
                        .role("heading")
                        .font(k.ty.body_medium)
                        .color(k.c.text_base),
                )
                .children(tag)
                .children(accessory.map(|accessory| row().grow(1.0).child(el().grow(1.0)).child(accessory))),
        )
        .child(body)
}
