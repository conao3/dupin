//! A stand-in for the miniature panel the app's Settings previews a theme with
//! (`crates/dupin/src/view/theme.rs`). That one is still in the app's crate; until it moves
//! beside the launcher's header and rows in `dupin-panel`, this draws the same geometry and
//! colours by hand, at the miniature's size. Unlike the app's it runs the backdrop inside the
//! panel, since the page has a compositor and nothing to keep idle.

use dupin_core::config::{FontFamily, Theme};
use dupin_settings::icons;
use rune::tok::{self, type_};
use rune::{Color, El, TextStyle, col, el, icon, row, text};

/// What the miniature's field holds.
pub(crate) const QUERY: &str = "gh dupin";
const TITLES: [&str; 3] = ["dupin", "dupin-core", "dupin-mac"];
const SUBTITLE: &str = "Repository · → Actions";

/// The panel's own measures, in its points.
const HEADER_H: f32 = 64.0;
const LIST_PAD: f32 = 6.0;
const ICON_SIZE: f32 = 32.0;
/// How much of the card colour covers the desk behind the miniature, as its glass does in the app.
const GLASS_TINT: f32 = 0.6;

/// The theme's colours for one appearance: `[theme.light]` or `[theme.dark]` over Rune's own.
pub(crate) struct Palette {
    pub(crate) card: Color,
    pub(crate) accent: Color,
    text: Color,
    secondary: Color,
    separator: Color,
    selected_text: Color,
    font_scale: f32,
    family: tok::Family,
}

impl Palette {
    pub(crate) fn new(theme: &Theme, dark: bool) -> Palette {
        let colors = if dark { &theme.dark } else { &theme.light };
        let base = tok::theme(dark);
        let color = |value: &Option<String>, fallback: Color| {
            value.as_deref().and_then(rune::color::hex).unwrap_or(fallback)
        };
        Palette {
            card: color(&colors.background, base.card),
            accent: color(&colors.accent, tok::accent(0, dark)),
            text: color(&colors.text, base.text),
            secondary: color(&colors.secondary, base.text_secondary),
            separator: color(&colors.separator, base.separator),
            selected_text: color(&colors.selected_text, Color::WHITE),
            font_scale: theme.font_size as f32 / 15.0,
            family: match &theme.font_family {
                FontFamily::System => tok::Family::Sans,
                FontFamily::Monospace => tok::Family::SystemMono,
                // The Font menu offers only the families the browser build embeds.
                FontFamily::Named(name) if name == super::FAMILIES[1] => tok::Family::Mono,
                FontFamily::Named(_) => tok::Family::Sans,
            },
        }
    }

    /// `style` in the theme's font, at `zoom` of its size in the panel.
    fn font(&self, mut style: TextStyle, zoom: f32) -> TextStyle {
        style.size *= self.font_scale * zoom;
        style.line_height *= self.font_scale * zoom;
        style.family = self.family;
        style
    }
}

/// The panel's width and height in its own points, how far the miniature shrinks them to fit
/// `avail_w` and the well's height, and how many rows it shows.
fn geometry(theme: &Theme, avail_w: f32) -> (f32, f32, f32, usize) {
    let rows = if theme.row_height <= 72 { 3 } else { 2 };
    let h = HEADER_H + 1.0 + 2.0 * LIST_PAD + rows as f32 * theme.row_height as f32;
    let w = theme.panel_width as f32;
    let zoom = (avail_w / w).min(104.0 / h).min(0.5);
    (w, h, zoom, rows)
}

/// The miniature field's height, which the backdrop shader reads.
pub(crate) fn field_height(theme: &Theme, avail_w: f32) -> f32 {
    HEADER_H * geometry(theme, avail_w).2
}

/// The miniature panel on a small desk of colour. The desk spans the width it is given; the
/// caller sizes its height, rounds and clips it.
pub(crate) fn panel(theme: &Theme, dark: bool, avail_w: f32, backdrop: bool) -> El {
    let t = Palette::new(theme, dark);
    let (w, h, z, rows) = geometry(theme, avail_w);
    let radius = theme.corner_radius as f32 * z;
    let ink = if dark { Color::WHITE } else { Color::BLACK };
    let header = row()
        .w_full()
        .h(HEADER_H * z)
        .px(18.0 * z)
        .gap(12.0 * z)
        .center_y()
        .child(icon(&icons::SEARCH, 24.0 * t.font_scale * z).color(t.secondary))
        .child(
            text(QUERY)
                .font(t.font(TextStyle::new(22.0, 400.0).lh(30.0), z))
                .color(t.text),
        )
        .child(el().size(2.0 * z, 26.0 * z).fill(t.accent));
    let list = col()
        .w_full()
        .py(LIST_PAD * z)
        .children((0..rows).map(|i| result(&t, theme.row_height as f32, i == 0, TITLES[i], z)));
    let mut miniature = col()
        .w((w * z).round())
        .h((h * z).round())
        .radius(radius)
        .continuous_corners()
        .clip_rounded(radius)
        .fill(t.card.alpha(GLASS_TINT))
        .border_gradient(
            1.0,
            Color::WHITE.alpha(if dark { 0.22 } else { 0.7 }),
            ink.alpha(0.08),
        )
        .shadow(
            10.0 * z,
            32.0 * z,
            Color::BLACK.alpha(if dark { 0.35 } else { 0.16 }),
        );
    if backdrop {
        miniature = miniature.child(super::backdrop_slot(t.accent, dark));
    }
    desk(&t, dark).a11y_hidden().child(
        miniature
            .child(header)
            .child(el().h(1.0).w_full().fill(t.separator))
            .child(list),
    )
}

/// One result row: an icon's place, a title and a subtitle, the selected one on the accent.
fn result(t: &Palette, height: f32, on: bool, title: &'static str, z: f32) -> El {
    let labels = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0 * z)
        .child(
            text(title)
                .font(t.font(TextStyle::new(15.0, 500.0).lh(20.0), z))
                .color(if on { t.selected_text } else { t.text })
                .truncate(),
        )
        .child(
            text(SUBTITLE)
                .font(t.font(type_::LABEL, z))
                .color(if on {
                    t.selected_text.alpha(0.78)
                } else {
                    t.secondary
                })
                .truncate(),
        );
    row().w_full().h(height * z).px(LIST_PAD * z).child(
        row()
            .w_full()
            .h_full()
            .px(10.0 * z)
            .gap(12.0 * z)
            .radius(8.0 * z)
            .center_y()
            .fill(if on { t.accent } else { Color::TRANSPARENT })
            .child(
                el().size(ICON_SIZE * z, ICON_SIZE * z)
                    .radius(4.0 * z)
                    .fill(t.secondary.alpha(0.25)),
            )
            .child(labels),
    )
}

/// A soft wallpaper of the theme's accent and two fixed hues, as the app's preview has.
fn desk(t: &Palette, dark: bool) -> El {
    let (l, top, bottom) = if dark {
        (
            0.55,
            rune::oklch(0.27, 0.04, 265.0),
            rune::oklch(0.22, 0.05, 320.0),
        )
    } else {
        (0.8, rune::oklch(0.94, 0.03, 250.0), rune::oklch(0.9, 0.04, 330.0))
    };
    let blob = |center: [f32; 2], radius: [f32; 2], color: Color| {
        el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .radial_gradient(center, radius, [(0.0, color), (1.0, color.alpha(0.0))])
    };
    el().w_full()
        .center()
        .gradient(top, bottom)
        .child(blob([0.22, 0.8], [190.0, 110.0], t.accent.alpha(0.85)))
        .child(blob([0.8, 0.15], [170.0, 100.0], rune::oklch(l, 0.14, 45.0)))
        .child(blob(
            [0.62, 1.0],
            [150.0, 80.0],
            rune::oklch(l - 0.05, 0.16, 300.0),
        ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_miniature_fits_the_well_for_every_width_and_row_height() {
        for width in [400, 680, 900, 1200] {
            for height in [52, 72, 100] {
                let theme = Theme {
                    panel_width: width,
                    row_height: height,
                    ..Theme::default()
                };
                let (w, h, zoom, _) = geometry(&theme, 414.0);
                assert!(w * zoom <= 414.01 && h * zoom <= 104.01 && zoom <= 0.5);
            }
        }
    }
}
