use dupin_core::Session;
use dupin_core::item::Page;
use dupin_core::session::Results;
use rune::tok::type_;
use rune::{Color, El, TextEdit, TextStyle, el, row, text, text_input};

use super::{INLINE, Icons, ResolvedTheme};

pub const HEADER_H: f32 = 64.0;

pub fn header(
    session: &Session,
    t: &ResolvedTheme,
    query: &TextEdit,
    form_title: Option<&str>,
    icons: Icons,
    bind_field: impl FnOnce(El) -> El,
) -> El {
    let accent = t.accent;
    let presentation = &session.command().presentation;
    let renaming = session.renaming().is_some();
    let destination = session.destination();
    let page = session.page();
    let placeholder = if renaming {
        "Name"
    } else if destination.is_some() {
        "Search folders"
    } else if page.is_some() {
        "Filter"
    } else {
        presentation.placeholder.as_str()
    };
    let field = query_field(query, placeholder, t, accent);
    // A form takes what is typed into its fields, so the field shows the form's title.
    let field = match form_title {
        Some(title) => text(title)
            .key("form-title")
            .grow(1.0)
            .min_w(0.0)
            .font(t.font(TextStyle::new(22.0, 400.0).lh(30.0)))
            .color(t.text)
            .truncate(),
        None => bind_field(field),
    };
    let mut bar = row()
        .key("header")
        .w_full()
        .h(HEADER_H)
        .px(18.0)
        .gap(12.0)
        .center_y();
    let destination_chip = destination.map(|picker| {
        let operation = match picker.transfer() {
            dupin_core::item::Transfer::Move => "Move to",
            dupin_core::item::Transfer::Copy => "Copy to",
        };
        let name = picker.path().file_name().unwrap_or(picker.path().as_os_str());
        format!("{operation} · {}", name.display())
    });
    let folder = session
        .folder()
        .map(|folder| folder.file_name().unwrap_or(folder.as_os_str()).to_string_lossy());
    let page_chip = page.map(|page| page_chip(page, presentation.chip.as_deref()));
    // The command's icon shows only beside the command's own name.
    let (chip, icon) = if let Some(chip) = destination_chip.as_deref() {
        (Some(chip), None)
    } else if renaming {
        (Some("Rename"), None)
    } else if let Some(folder) = folder.as_deref() {
        (Some(folder), None)
    } else {
        let chip = page_chip.as_deref().or(presentation.chip.as_deref());
        (chip, chip.and(session.command().icon()))
    };
    bar = if let Some(chip) = chip {
        let icon = icon
            .and_then(|icon| (icons.icon)(icon, INLINE, accent))
            .map(|pixels| {
                el().key("mode-icon")
                    .size(INLINE.square, INLINE.square)
                    .pixels(&pixels)
            });
        bar.child(mode_chip(chip, icon, t, accent))
    } else {
        bar.child(t.search_icon(icons))
    };
    bar = bar.child(field);
    if !renaming && presentation.show_searching && matches!(session.results(), Results::Searching { .. }) {
        bar = bar.child(
            text("Searching…")
                .font(t.font(type_::LABEL))
                .color(t.text_secondary),
        );
    }
    bar
}

/// The panel's input: the search, or the open action screen's filter. The host binds its
/// handlers.
pub fn query_field(query: &TextEdit, placeholder: &str, t: &ResolvedTheme, accent: Color) -> El {
    text_input(query, t.font(TextStyle::new(22.0, 400.0).lh(30.0)))
        .key("query")
        .label(placeholder)
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .color(t.text)
        .pill_colors(accent.alpha(0.16), Some(accent))
        .placeholder(placeholder, t.text_secondary)
}

/// What the field is for, beside it.
pub fn mode_chip(chip: &str, icon: Option<El>, t: &ResolvedTheme, accent: Color) -> El {
    row()
        .key("mode")
        .max_w(280.0)
        .h(28.0)
        .px(10.0)
        .gap(6.0)
        .radius(7.0)
        .center_y()
        .fill(accent.alpha(0.16))
        .children(icon)
        .child(text(chip).font(t.font(type_::TITLE)).color(accent).truncate())
}

pub fn hint_row(session: &Session, problem: Option<&str>, t: &ResolvedTheme) -> Option<El> {
    let hint = hint(session, problem)?;
    Some(
        row()
            .key("hint")
            .w_full()
            .h(44.0)
            .px(20.0)
            .center_y()
            .child(text(hint).font(t.font(type_::BODY)).color(t.text_secondary)),
    )
}

fn hint<'a>(session: &'a Session, problem: Option<&'a str>) -> Option<&'a str> {
    if let Some(problem) = problem {
        return Some(problem);
    }
    if session.destination().is_some() {
        return (session.results() == Results::Done && session.failures().next().is_none())
            .then_some("No matching folders");
    }
    let presentation = &session.command().presentation;
    let empty = session.query().trim().is_empty() && session.folder().is_none() && session.page().is_none();
    match session.results() {
        Results::Idle if empty => presentation.empty_hint.as_deref(),
        Results::Done if session.failures().next().is_none() => {
            if let Some(text) = session.empty_text() {
                Some(text)
            } else if empty {
                presentation.empty_hint.as_deref()
            } else {
                presentation.no_results_hint.as_deref()
            }
        }
        _ => None,
    }
}

fn page_chip(page: &Page, chip: Option<&str>) -> String {
    let mut title: String = page.title.chars().take(40).collect();
    if page.title.chars().count() > 40 {
        title.pop();
        title.push('…');
    }
    match chip {
        Some(chip) => format!("{chip} › {title}"),
        None => title,
    }
}
