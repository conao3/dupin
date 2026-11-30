pub use dupin_panel::HEADER_H;
pub(super) use dupin_panel::mode_chip;
use rune::{Color, El};

use crate::ui::Ui;

use super::theme::ResolvedTheme;

pub(super) fn header(s: &Ui, t: &ResolvedTheme) -> El {
    dupin_panel::header(
        &s.session,
        t,
        &s.query_display(),
        s.form_draft().map(|draft| draft.form.title.as_str()),
        crate::symbols::PANEL,
        |field| {
            field
                .on_edit(Ui::query_edit)
                .on_input_key(Ui::key)
                .on_input_change(Ui::edited)
        },
    )
}

/// The panel's input: the search, or the open action screen's filter.
pub(super) fn query_field(s: &Ui, placeholder: &str, t: &ResolvedTheme, accent: Color) -> El {
    dupin_panel::query_field(&s.query_display(), placeholder, t, accent)
        .on_edit(Ui::query_edit)
        .on_input_key(Ui::key)
        .on_input_change(Ui::edited)
}

pub(super) fn query_problem(s: &Ui) -> Option<&'static str> {
    let query = s.session.query();
    if s.session.destination().is_some()
        && dupin_core::file_query::FileQuery::parse(query).is_ok_and(|query| {
            query
                .kind
                .is_some_and(|kind| kind != dupin_core::file_query::FileKind::Folder)
        })
    {
        return Some("Choose a folder. Use kind:folder or remove the kind filter.");
    }
    crate::features::files::query_problem(s.session.command_id(), query)
}
