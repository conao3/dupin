//! The panel: a query field over a virtualised result list.

mod actions;
mod detail;
mod files;
mod form;
mod header;
mod notices;
mod picker;
mod results;
mod scripts;
mod theme;

use rune::{Color, Cx, El};

use crate::ui::Ui;

use theme::divider;

pub use header::HEADER_H;
pub(crate) use results::visible_rows;
pub use results::{list_fit, row_key, wanted_rows};
pub use theme::{ResolvedTheme, theme_preview};

pub fn view(s: &Ui, cx: &mut Cx<Ui>) -> El {
    if s.grows_up() {
        // Rune moves a fitting window's frame on a spring and lays its content out from the
        // top; a panel held at its bottom edge would show the field sliding while both move.
        // Jumping lands the frame and the layout in the same frame.
        cx.reduced_motion(true);
    }
    let dark = cx.system_dark();
    let t = ResolvedTheme::new(&s.theme, dark);
    let content = if let Some(picker) = &s.picker {
        picker::view(s, &picker.values, picker.selected)
    } else {
        launcher(s, &t, dark)
    };
    dupin_panel::panel(s.active_radius, &t, content)
}

/// `parts`, listed from the field outwards, in the order they stack from the panel's top.
fn from_field(s: &Ui, mut parts: Vec<El>) -> Vec<El> {
    if s.grows_up() {
        parts.reverse();
    }
    parts
}

fn launcher(s: &Ui, t: &ResolvedTheme, dark: bool) -> El {
    dupin_panel::launcher(
        s.active_radius,
        t,
        dark,
        s.backdrop.module().map(|_| crate::backdrop::MARK),
        from_field(s, launcher_parts(s, t, t.accent)),
    )
}

/// What the panel shows, from the field outwards.
fn launcher_parts(s: &Ui, t: &ResolvedTheme, accent: Color) -> Vec<El> {
    if let Some(entry) = &s.script_entry {
        return scripts::script_arguments(s, entry, t).into();
    }
    let mut parts = vec![if s.action_screen.is_some() {
        actions::action_header(s, t, accent)
    } else {
        header::header(s, t)
    }];
    notices::panel_notices(&mut parts, s, t, accent);
    if let Some(card) = &s.script_card {
        parts.extend([divider(t), scripts::script_inline(card, t)]);
        return parts;
    }
    notices::search_notices(&mut parts, s, t);
    let items = s.session.items();
    if let Some(draft) = s.form_draft() {
        parts.extend([
            divider(t),
            form::form(draft, s.list_budget, s.grows_up(), t, accent),
        ]);
    } else if let Some(renaming) = s.session.renaming() {
        parts.extend([divider(t), files::rename_status(s, renaming, t)]);
    } else if s.action_screen.is_some() {
        parts.extend([divider(t), actions::action_list(s, t, accent)]);
    } else {
        let problem = header::query_problem(s);
        if !items.is_empty() && problem.is_none() {
            parts.extend([divider(t), results::results(s, items, t, accent)]);
        } else if let Some(hint) = dupin_panel::hint_row(&s.session, problem, t) {
            parts.extend([divider(t), hint]);
        }
    }
    if s.session.destination().is_some() {
        parts.extend([divider(t), files::destination_hint(t)]);
    }
    parts
}
