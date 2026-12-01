//! Settings → Appearance: the theme card over a preview of the panel, then the backdrop.

use dupin_core::config::{Colors, FontFamily, Theme};
use rune::{Color, El, PopupItem, PopupMenu, TextStyle, Tx, col, el, icon, row, text};
use rune_kit::{Kit, SegmentedControl, State};

use crate::controls::{
    ROW_PX, card, lock_note, menu_anchor, menu_value, row_anchor, searchable_setting,
    searchable_setting_with_lock, value_button,
};
use crate::icons;

/// The Backdrop row's key, which its menu opens over (`controls::menu_anchor`).
pub const BACKDROP: &str = "backdrop";
/// The widest the preview's miniature panel may be: the well's width in the narrowest window.
pub const PREVIEW_W: f32 = 414.0;
const SYS: &str = "system";
const MONO: &str = "monospace";
const FAMILY: &str = "family:";

/// What the page shows and changes. The app's Settings answers from config.toml and the Mac;
/// the website's demo answers from memory.
pub trait Host: Sized + 'static {
    fn theme(&self) -> &Theme;
    fn set_theme(&mut self, change: impl FnOnce(&mut Theme));
    /// Whether a read-only config.toml sets `key`, which dims its controls.
    fn locked(&self, key: &str) -> bool;
    /// What stands beside a locked control.
    fn lock_note(&self, locked: bool) -> Option<&'static str>;
    /// The corner radius the panel has now: a new one applies after a relaunch.
    fn active_radius(&self) -> u16;
    /// The appearance the preview shows, `None` to follow the system's.
    fn preview_dark(&self) -> Option<bool>;
    fn set_preview_dark(&mut self, dark: Option<bool>);
    /// The miniature panel in `theme`, as wide as `avail_w` at most. The page sizes its height,
    /// rounds and clips it.
    fn preview(&self, theme: &Theme, dark: bool, avail_w: f32) -> El;
    /// The card and accent colours a palette's swatch shows, as the light panel resolves them.
    fn swatch(&self, palette: &Theme) -> (Color, Color);
    /// The families the Font menu offers after System and Monospace.
    fn font_families(&self) -> Vec<String>;
    fn backdrop_title(&self) -> String;
    /// Opens the Backdrop menu over `menu_anchor(BACKDROP)`.
    fn pick_backdrop(&mut self, tx: &mut Tx);
    /// The shaders folder as its row names it.
    fn shaders_folder(&self) -> String;
    /// What the row's Open does, or `None` where there is no folder to open, which dims it.
    fn open_shaders_folder(&self) -> Option<fn()>;
}

pub fn page<S: Host>(s: &S, k: &Kit, dark: bool) -> Vec<El> {
    // The menu lists the shaders folder as it stands when it opens, so the trigger shows only
    // the current choice.
    let locked = s.locked("backdrop");
    let backdrop = menu_value(
        locked,
        k,
        BACKDROP,
        "Backdrop",
        &s.backdrop_title(),
        S::pick_backdrop,
    );
    let folder = s.shaders_folder();
    let open = value_button(
        k,
        "open-shaders",
        "Open",
        &rune_theme_opencode::icons::CHEVRON_RIGHT,
    );
    let open = match s.open_shaders_folder() {
        Some(open_folder) => open.on_press(move |_: &mut S| open_folder()),
        None => open.focusable(false).disabled(true).layer_opacity(0.5),
    };
    vec![
        theme_card(s, k, dark),
        card(
            k,
            vec![
                searchable_setting_with_lock(
                    k,
                    &icons::SPARKLES,
                    "Backdrop",
                    Some("The shader that animates behind the panel"),
                    backdrop,
                    s.lock_note(locked),
                ),
                searchable_setting(
                    k,
                    &icons::FOLDER,
                    "Shaders folder",
                    Some(&format!("Put .wgsl files in {folder} to pick them above")),
                    open,
                ),
            ],
        ),
    ]
}

fn family_title(family: &FontFamily) -> String {
    match family {
        FontFamily::System => "System".to_owned(),
        FontFamily::Monospace => "Monospace".to_owned(),
        FontFamily::Named(name) => name.clone(),
    }
}

/// The font menu: the two built-ins, then every installed family, Font Book's order. A
/// configured name the system no longer has — or a CSS list — stays, checked.
fn pick_family<S: Host>(s: &mut S, tx: &mut Tx) {
    let current = &s.theme().font_family;
    let id = |f: &FontFamily| match f {
        FontFamily::System => SYS.to_owned(),
        FontFamily::Monospace => MONO.to_owned(),
        FontFamily::Named(name) => format!("{FAMILY}{name}"),
    };
    let selected = id(current);
    let item = |f: FontFamily, title: String| {
        let id = id(&f);
        PopupItem::new(id.clone(), title).checked(id == selected)
    };
    let families = s.font_families();
    let mut menu = PopupMenu::new()
        .item(item(FontFamily::System, "System".to_owned()))
        .item(item(FontFamily::Monospace, "Monospace".to_owned()))
        .separator()
        .items(
            families
                .iter()
                .map(|f| item(FontFamily::Named(f.clone()), f.clone())),
        );
    if let FontFamily::Named(name) = current
        && !families.contains(name)
    {
        menu = menu.separator().item(item(current.clone(), name.clone()));
    }
    tx.popup_menu(
        menu.selected(selected),
        menu_anchor("theme-font"),
        |s: &mut S, picked, _| {
            let Some(picked) = picked else { return };
            let next = match picked {
                SYS => FontFamily::System,
                MONO => FontFamily::Monospace,
                _ => match picked.strip_prefix(FAMILY) {
                    Some(name) => FontFamily::Named(name.to_owned()),
                    None => return,
                },
            };
            s.set_theme(move |t| t.font_family = next);
        },
    );
}

type Palette = (&'static str, &'static str, &'static str);

const PRESETS: [(&str, Option<Palette>); 3] = [
    ("Default", None),
    ("Ocean", Some(("#E9F4FA", "#142734", "#176EA6"))),
    ("Rose", Some(("#FFF0F5", "#30202A", "#A52D61"))),
];

fn preset_colors(i: usize) -> (Colors, Colors) {
    let Some((light, dark, accent)) = PRESETS[i].1 else {
        return (Colors::default(), Colors::default());
    };
    let colors = |bg: &str| Colors {
        background: Some(bg.into()),
        accent: Some(accent.into()),
        ..Colors::default()
    };
    (colors(light), colors(dark))
}

fn color_preset(t: &Theme) -> Option<usize> {
    (0..PRESETS.len()).find(|&i| {
        let (light, dark) = preset_colors(i);
        t.light == light && t.dark == dark
    })
}

fn set_font(t: &mut Theme, size: u16) {
    t.font_size = size;
    if size == 18 {
        t.row_height = t.row_height.max(61);
    }
}

fn set_rows(t: &mut Theme, height: u16) {
    t.row_height = height;
    if height == 52 {
        t.font_size = t.font_size.min(15);
    }
}

fn segments<S: Host>(
    locked: bool,
    k: &Kit,
    key: &'static str,
    label: &'static str,
    labels: &[&str],
    selected: Option<usize>,
    apply: impl Fn(&mut Theme, usize) + Clone + 'static,
) -> El {
    let mut control = SegmentedControl::new(labels, selected).label(label).fit();
    if locked {
        for i in 0..labels.len() {
            control = control.segment_state(i, State::Disabled);
        }
    } else {
        control = control.on_pick(move |s: &mut S, i, _| {
            let apply = apply.clone();
            s.set_theme(move |t| apply(t, i));
        });
    }
    control.build(k).key(key)
}

fn theme_row<S: Host>(s: &S, k: &Kit, name: &str, controls: El, locked: bool) -> El {
    row()
        .key(row_anchor(name))
        .w_full()
        .h(40.0)
        .px(ROW_PX)
        .center_y()
        .gap(12.0)
        .child(text(name).font(k.ty.small).color(k.c.text_base).grow(1.0))
        .children(s.lock_note(locked).map(|note| lock_note(k, note)))
        .child(controls)
}

fn theme_card<S: Host>(s: &S, k: &Kit, dark: bool) -> El {
    let locked = s.locked("theme");
    let t = s.theme();
    let selected = color_preset(t);
    let mut swatches = row()
        .role("radiogroup")
        .label("Palette")
        .focus_group()
        .gap(12.0)
        .center_y();
    for (i, (name, _)) in PRESETS.iter().enumerate() {
        let (light, dark) = preset_colors(i);
        let sample = Theme {
            light,
            dark,
            ..Theme::default()
        };
        let (card, accent) = s.swatch(&sample);
        let mut swatch = el()
            .key(format!("color-{i}"))
            .label(*name)
            .role("radio")
            .focusable(!locked)
            .focus_selected(selected == Some(i))
            .checked(selected == Some(i))
            .position_in_set(i + 1, PRESETS.len())
            .size(26.0, 26.0)
            .radius(13.0)
            .padding(3.0)
            .border(
                2.0,
                if selected == Some(i) {
                    k.c.border_focus
                } else {
                    rune::Color::TRANSPARENT
                },
            )
            .child(
                el().size(20.0, 20.0)
                    .radius(10.0)
                    .fill(card)
                    .center()
                    .child(el().size(9.0, 9.0).radius(4.5).fill(accent)),
            );
        if locked {
            swatch = swatch.disabled(true).layer_opacity(0.5);
        } else {
            swatch = swatch
                .focus_ring(2.0, 2.0, k.c.border_focus)
                .on_press(move |s: &mut S| s.set_theme(|t| (t.light, t.dark) = preset_colors(i)));
        }
        swatches = swatches.child(swatch);
    }
    if selected.is_none() {
        swatches = swatches.child(
            text("Custom")
                .font(k.ty.small)
                .color(k.c.text_muted)
                .px(8.0)
                .py(4.0)
                .radius(6.0)
                .border(1.0, k.c.border_muted),
        );
    }
    let toggle = SegmentedControl::new(
        &["Light", "Dark", "System"],
        Some(match s.preview_dark() {
            Some(false) => 0,
            Some(true) => 1,
            None => 2,
        }),
    )
    .label("Preview appearance")
    .fit()
    .on_pick(|s: &mut S, i, _| {
        s.set_preview_dark(match i {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        })
    })
    .build(k)
    .key("preview-appearance");
    let well = col()
        .w_full()
        .h(176.0)
        .padding(10.0)
        .gap(6.0)
        .radius(k.radius.md)
        .fill(k.c.layer_01)
        .child(
            row()
                .w_full()
                .h(28.0)
                .center_y()
                .child(
                    text(format!(
                        "{} × {} · {} pt · {} pt corners",
                        t.panel_width, t.row_height, t.font_size, t.corner_radius
                    ))
                    .font(k.ty.small)
                    .color(k.c.text_muted)
                    .grow(1.0),
                )
                .child(toggle),
        )
        .child(
            s.preview(t, s.preview_dark().unwrap_or(dark), PREVIEW_W)
                .grow(1.0)
                .radius(k.radius.sm)
                .clip_rounded(k.radius.sm),
        );
    let mut reset = value_button(k, "reset-theme", "Reset", &icons::REFRESH);
    if locked || *t == Theme::default() {
        reset = reset.disabled(true).layer_opacity(0.5);
    } else {
        reset = reset.on_press(|s: &mut S| s.set_theme(|t| *t = Theme::default()));
    }
    let mut corners = row().gap(10.0).center_y();
    if t.corner_radius != s.active_radius() {
        corners = corners.child(
            text("Relaunch to apply")
                .font(TextStyle::new(11.0, 440.0))
                .color(k.c.text_muted),
        );
    }
    corners = corners.child(segments::<S>(
        locked,
        k,
        "theme-corners",
        "Corners",
        &["Square", "14", "28"],
        [0, 14, 28].iter().position(|&v| v == t.corner_radius),
        |t, i| t.corner_radius = [0, 14, 28][i],
    ));
    card(
        k,
        vec![
            row()
                .w_full()
                .h(40.0)
                .px(ROW_PX)
                .gap(8.0)
                .center_y()
                .child(icon(&icons::SPARKLES, 16.0).color(k.c.text_muted))
                .child(text("Theme").font(k.ty.small).color(k.c.text_base).grow(1.0)),
            el().w_full().px(ROW_PX).mb(4.0).child(well),
            theme_row(s, k, "Palette", swatches, locked),
            theme_row(
                s,
                k,
                "Font",
                row()
                    .gap(8.0)
                    .child(menu_value(
                        locked,
                        k,
                        "theme-font",
                        "Font",
                        &family_title(&t.font_family),
                        pick_family::<S>,
                    ))
                    .child(segments::<S>(
                        locked,
                        k,
                        "theme-size",
                        "Font size",
                        &["15", "18"],
                        [15, 18].iter().position(|&v| v == t.font_size),
                        |t, i| set_font(t, [15, 18][i]),
                    )),
                locked,
            ),
            theme_row(
                s,
                k,
                "Width",
                segments::<S>(
                    locked,
                    k,
                    "theme-width",
                    "Width",
                    &["Narrow", "Regular", "Wide"],
                    [400, 680, 900].iter().position(|&v| v == t.panel_width),
                    |t, i| t.panel_width = [400, 680, 900][i],
                ),
                locked,
            ),
            theme_row(
                s,
                k,
                "Rows",
                segments::<S>(
                    locked,
                    k,
                    "theme-rows",
                    "Rows",
                    &["Compact", "Comfy", "Spacious"],
                    [52, 72, 100].iter().position(|&v| v == t.row_height),
                    |t, i| set_rows(t, [52, 72, 100][i]),
                ),
                locked,
            ),
            theme_row(s, k, "Corners", corners, locked),
        ],
    )
    .child(reset.pin(None, Some(6.0), Some(ROW_PX), None))
}

#[cfg(test)]
mod theme_control_tests {
    use super::*;

    #[test]
    fn presets_match_only_complete_color_overrides() {
        let mut theme = Theme::default();
        assert_eq!(color_preset(&theme), Some(0));
        (theme.light, theme.dark) = preset_colors(1);
        theme.panel_width = 1200;
        assert_eq!(color_preset(&theme), Some(1));
        theme.dark.text = Some("#FFFFFF".into());
        assert_eq!(color_preset(&theme), None);
        theme = Theme::default();
        theme.light.background = Some("#123456".into());
        assert_eq!(color_preset(&theme), None);
    }

    #[test]
    fn compact_rows_and_large_fonts_remain_compatible() {
        let mut theme = Theme::default();
        set_font(&mut theme, 18);
        assert_eq!(theme.row_height, 61);
        set_rows(&mut theme, 52);
        assert_eq!(theme.font_size, 15);
        theme.row_height = 100;
        set_font(&mut theme, 18);
        assert_eq!(theme.row_height, 100);
    }
}
