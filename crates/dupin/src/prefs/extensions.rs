//! Settings → Extensions: the extensions folder's switch above a search over the loaded packages,
//! bundled or the user's, listed on the left; the selected one's switch, its declared capabilities
//! and where each stands, with Allow, Revoke, Request Access and, for storage, Delete Data, on the
//! right. Opening the page only reads; macOS is asked only when the user presses Request Access.

use dupin_extension_bridge::{
    Bridge, ConsentReason, ConsentRequest, ConsentState, GrantSource, OsAccess, OsPermission, PackageId,
    Scope, ScopeEntry,
};
use rune::{El, Icon, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col, el, icon, row, text, text_input};
use rune_kit::{Badge, BadgeVariant, Button, ButtonVariant, Kit, Switch};

use super::Prefs;
use super::controls::{DESCRIPTION, ROW_PX, card, note, searchable_setting_with_lock, setting, tilde};
use crate::extensions::packages::{Kind, Listed};
use crate::icons;

/// How wide the list of extensions is, beside the selected one.
const LIST_WIDTH: f32 = 240.0;

/// The page's search and which extension it shows, kept while Dupin runs.
pub(super) struct Browser {
    pub(super) query: TextEdit,
    pub(super) selected: Option<PackageId>,
}

impl Browser {
    pub(super) fn new() -> Self {
        Self {
            query: TextEdit::new(""),
            selected: None,
        }
    }
}

/// The keywords that reach `extension`: its own, or those config.toml gives the built-in
/// command it answers.
fn keywords(s: &Prefs, extension: &Listed) -> Vec<String> {
    if !extension.built_in {
        return extension.keyword.iter().cloned().collect();
    }
    let name = extension
        .package
        .as_str()
        .trim_start_matches(crate::extensions::BUNDLED_PREFIX);
    crate::features::ported_command(name)
        .map(|command| s.keywords.command_keywords(command))
        .unwrap_or_default()
}

pub(super) fn search_keywords(s: &Prefs, extension: &Listed) -> String {
    keywords(s, extension).join(" ")
}

/// Whether `query` finds `extension` by its name, keywords or package.
fn matches(s: &Prefs, extension: &Listed, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    query.is_empty()
        || [extension.title.as_str(), extension.package.as_str()]
            .into_iter()
            .map(str::to_owned)
            .chain(keywords(s, extension))
            .any(|field| field.to_lowercase().contains(&query))
}

/// The extensions the search finds, each with its place in the full list, which keys its rows.
fn shown(s: &Prefs) -> Vec<(usize, &Listed)> {
    s.extensions
        .0
        .iter()
        .enumerate()
        .filter(|(_, extension)| matches(s, extension, &s.extension_browser.query.text))
        .collect()
}

/// The extension the detail shows: the one picked while the search still finds it, else the
/// first found.
fn selected<'a>(s: &Prefs, shown: &[(usize, &'a Listed)]) -> Option<(usize, &'a Listed)> {
    let picked = s.extension_browser.selected.as_ref();
    shown
        .iter()
        .find(|(_, extension)| Some(&extension.package) == picked)
        .or_else(|| shown.first())
        .copied()
}

pub(super) fn page(s: &Prefs, k: &Kit, narrow: bool) -> Vec<El> {
    let folder = card(k, vec![folder_setting(s, k)]);
    let Some(bridge) = &s.access else {
        return std::iter::once(folder).chain(skipped(s, k)).collect();
    };
    // Reports of any length scroll with the detail, so they never squeeze the panes.
    let mut notices: Vec<El> = skipped(s, k).into_iter().collect();
    for problem in bridge.problems() {
        notices.push(note(k, &problem));
    }
    let pending = bridge.pending(None);
    let shown = shown(s);
    if narrow {
        let mut rows = vec![folder, search(s, k, false)];
        if !pending.is_empty() {
            rows.push(heading(k, "waiting", "Waiting for you"));
            rows.push(
                card(
                    k,
                    pending
                        .iter()
                        .enumerate()
                        .map(|(index, request)| pending_row(s, k, index, request))
                        .collect(),
                )
                .key("pending-card"),
            );
        }
        for &(index, extension) in &shown {
            rows.push(
                row()
                    .key(format!("extension-{index}-heading"))
                    .gap(6.0)
                    .center_y()
                    .mx(ROW_PX)
                    .mt(8.0)
                    .child(extension_icon(k, format!("extension-{index}-icon"), extension))
                    .child(
                        text(&extension.title)
                            .key(format!("extension-{index}"))
                            .role("heading")
                            .font(k.ty.ui_medium)
                            .color(k.c.text_base)
                            .grow(1.0)
                            .min_w(0.0)
                            .wrap(),
                    ),
            );
            rows.push(
                card(k, package_rows(bridge, k, index, extension)).key(format!("extension-{index}-card")),
            );
        }
        if shown.is_empty() {
            rows.push(note(
                k,
                if s.extension_browser.query.text.trim().is_empty() {
                    "No extensions are loaded."
                } else {
                    "No matches for this search."
                },
            ));
        } else {
            rows.extend(explanations(k));
        }
        rows.extend(notices);
        return rows;
    }
    let listed = &s.extensions.0;
    let orphans: Vec<_> = pending
        .iter()
        .enumerate()
        .filter(|(_, request)| {
            !listed
                .iter()
                .any(|extension| extension.package == request.package)
        })
        .collect();
    if !orphans.is_empty() {
        notices.push(heading(k, "waiting-other", "Waiting for you"));
        notices.push(
            card(
                k,
                orphans
                    .into_iter()
                    .map(|(index, request)| pending_row(s, k, index, request))
                    .collect(),
            )
            .key("waiting-other-card"),
        );
    }
    let current = selected(s, &shown);
    vec![
        folder,
        row()
            .key("extensions")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .mt(4.0)
            .gap(20.0)
            .child(list(
                s,
                k,
                bridge,
                &shown,
                current.map(|(index, _)| index),
                &pending,
            ))
            .child(detail(s, k, bridge, current, &pending, notices)),
    ]
}

/// How many extensions are loaded and how many wait for the user, for the page's title band.
pub(super) fn count(s: &Prefs, k: &Kit) -> Option<El> {
    let bridge = s.access.as_ref()?;
    let loaded = s.extensions.0.len();
    let pending = bridge.pending(None);
    let waiting = s
        .extensions
        .0
        .iter()
        .filter(|extension| pending.iter().any(|request| request.package == extension.package))
        .count();
    let mut words = format!("{loaded} loaded");
    if waiting > 0 {
        words.push_str(&format!(" · {waiting} waiting"));
    }
    Some(
        text(words)
            .key("extension-count")
            .font(k.ty.small)
            .color(k.c.text_muted),
    )
}

fn list(
    s: &Prefs,
    k: &Kit,
    bridge: &Bridge,
    shown: &[(usize, &Listed)],
    current: Option<usize>,
    pending: &[ConsentRequest],
) -> El {
    let c = &k.c;
    let mut list = col()
        .key("extension-list")
        .role("list")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(2.0)
        .scroll(ScrollSpec { stick_bottom: false });
    for &(index, extension) in shown {
        let on = current == Some(index);
        let id = extension.package.clone();
        let waiting = pending.iter().any(|request| request.package == extension.package);
        let state = if bridge.is_turned_off(&extension.package) || !bridge.is_enabled(&extension.package) {
            "Off"
        } else {
            "On"
        };
        list = list.child(
            col()
                .key(format!("extension-{index}"))
                .role("listitem")
                .label(&extension.title)
                .focusable(true)
                .focus_selected(on)
                .focus_ring(2.0, 0.0, c.border_focus)
                .w_full()
                .px(10.0)
                .py(8.0)
                .gap(2.0)
                .radius(k.radius.sm)
                .hover(c.hover)
                .press(c.pressed)
                .fill(if on { c.layer_02 } else { c.bg_base })
                .on_press(move |p: &mut Prefs| p.extension_browser.selected = Some(id.clone()))
                .child(
                    row()
                        .w_full()
                        .gap(6.0)
                        .center_y()
                        .child(extension_icon(k, format!("extension-{index}-icon"), extension))
                        .child(
                            text(&extension.title)
                                .font(k.ty.ui_medium)
                                .color(c.text_base)
                                .truncate(),
                        )
                        .child(el().grow(1.0))
                        .children(waiting.then(|| {
                            Badge::new("Waiting")
                                .variant(BadgeVariant::Accent)
                                .build(k)
                                .key(format!("extension-{index}-waiting"))
                        })),
                )
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .child(
                            text(trigger(s, extension))
                                .font(k.ty.small)
                                .color(c.text_muted)
                                .truncate(),
                        )
                        .child(el().grow(1.0))
                        .child(text(state).font(k.ty.small).color(c.text_muted)),
                ),
        );
    }
    if shown.is_empty() {
        let words = if s.extension_browser.query.text.trim().is_empty() {
            "No extensions are loaded."
        } else {
            "No matches for this search."
        };
        list = list.child(
            text(words)
                .px(10.0)
                .py(8.0)
                .font(k.ty.small)
                .color(c.text_muted)
                .wrap(),
        );
    }
    let sidebar = col()
        .key("extension-sidebar")
        .gap(8.0)
        .child(search(s, k, true))
        .child(list);
    sidebar.w(LIST_WIDTH).h_full()
}

fn search(s: &Prefs, k: &Kit, selection_shown: bool) -> El {
    text_input(&s.extension_browser.query, k.ty.ui)
        .key("extension-search")
        .label("Search extensions")
        .single_line()
        .placeholder("Search extensions", k.c.text_muted)
        .color(k.c.text_base)
        .px(8.0)
        .py(6.0)
        .radius(k.radius.sm)
        .fill(k.c.layer_02)
        .on_edit(|p: &mut Prefs| &mut p.extension_browser.query)
        .on_input_change(move |p: &mut Prefs, tx: &mut Tx| p.reveal_extension(tx, selection_shown))
        .on_input_key(move |p: &mut Prefs, ev: &KeyEvent, tx: &mut Tx| {
            p.extensions_key(ev, tx, selection_shown)
        })
}

/// What reaches an extension: its keywords, or that it answers a built-in command that has none.
fn trigger(s: &Prefs, extension: &Listed) -> String {
    let keywords = keywords(s, extension);
    let reached = if keywords.is_empty() {
        "Built-in command".into()
    } else {
        keywords.join(", ")
    };
    if extension.main_search {
        format!("{reached} · main search")
    } else {
        reached
    }
}

fn detail(
    s: &Prefs,
    k: &Kit,
    bridge: &Bridge,
    current: Option<(usize, &Listed)>,
    pending: &[ConsentRequest],
    notices: Vec<El>,
) -> El {
    let c = &k.c;
    // Keyed by the selection, so each extension opens at its top, not where the last was left.
    let detail = col()
        .key(match current {
            Some((_, extension)) => format!("extension-detail-{}", extension.package),
            None => "extension-detail".into(),
        })
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .gap(12.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(
            col()
                .key("extension-detail-notices")
                .w_full()
                .py(8.0)
                .gap(12.0)
                .children(notices),
        );
    let Some((index, extension)) = current else {
        return detail.child(
            col()
                .key("extension-empty")
                .w_full()
                .grow(1.0)
                .center()
                .gap(6.0)
                .child(
                    text("Select an extension.")
                        .font(k.ty.small)
                        .color(c.text_muted)
                        .wrap(),
                ),
        );
    };
    let waiting: Vec<_> = pending
        .iter()
        .enumerate()
        .filter(|(_, request)| request.package == extension.package)
        .collect();
    let waiting = (!waiting.is_empty()).then(|| {
        [
            heading(k, "waiting", "Waiting for you"),
            card(
                k,
                waiting
                    .into_iter()
                    .map(|(position, request)| pending_row(s, k, position, request))
                    .collect(),
            )
            .key("waiting-card"),
        ]
    });
    detail
        .child(
            row()
                .key(format!("extension-{index}-heading"))
                .gap(8.0)
                .center_y()
                .mx(ROW_PX)
                .child(extension_icon(
                    k,
                    format!("extension-{index}-detail-icon"),
                    extension,
                ))
                .child(
                    text(&extension.title)
                        .key(format!("extension-{index}-title"))
                        .role("heading")
                        .font(rune::TextStyle {
                            size: 20.0,
                            ..k.ty.ui_medium
                        })
                        .color(c.text_base)
                        .wrap(),
                ),
        )
        .child(
            text(
                if extension.keyword.as_deref() == Some(extension.package.as_str()) {
                    trigger(s, extension)
                } else {
                    format!("{} · {}", trigger(s, extension), extension.package)
                },
            )
            .font(k.ty.small)
            .color(c.text_muted)
            .mx(ROW_PX)
            .wrap()
            .selectable(true),
        )
        .children(waiting.into_iter().flatten())
        .child(card(k, package_rows(bridge, k, index, extension)).key("extension-card"))
        .children(explanations(k))
}

/// Information about extension permissions and bundled extensions, shared by both layouts.
fn explanations(k: &Kit) -> [El; 2] {
    [
        note(
            k,
            "An extension can use only what it declares and you allow here or when it asks. \
             Allowing runs nothing it asked for before. Revoking takes effect at once and drops \
             work it was doing.",
        ),
        note(
            k,
            "Bundled extensions ship with Dupin and are on until you turn them off, except Window \
             Management, which waits for you to turn it on. \
             One that answers a built-in command needs both that command's setting and its switch \
             here on. Run dupin ext eject NAME to copy one into the extensions folder and edit it \
             there; delete the copy to go back to the bundled one.",
        ),
    ]
}

/// An extension's own icon, or the puzzle piece when it has none, so names line up.
fn extension_icon(k: &Kit, key: String, extension: &Listed) -> El {
    let size = crate::symbols::INLINE;
    extension
        .icon
        .as_ref()
        .and_then(|icon| crate::symbols::icon(icon, size, k.c.text_base))
        .map_or_else(
            || icon(&icons::PUZZLE, size.square).color(k.c.icon_muted),
            |pixels| el().size(size.square, size.square).pixels(&pixels),
        )
        .key(key)
}

fn folder_setting(s: &Prefs, k: &Kit) -> El {
    let locked = s.locked("extensions");
    let enabled = s.config.extensions;
    let switch = Switch::new(enabled)
        .label("Extensions folder")
        .hide_label()
        .disabled(locked)
        .on_toggle(move |s: &mut Prefs| s.set(|c| c.extensions = !enabled))
        .build(k);
    let folder = crate::extensions::directory()
        .map(|path| tilde(&path.to_string_lossy()))
        .unwrap_or_else(|| "the extensions folder".into());
    let status = if enabled {
        format!("Extensions in {folder} answer their keywords")
    } else {
        format!("Off. Extensions in {folder} are third-party code; when on, they answer their keywords")
    };
    searchable_setting_with_lock(
        k,
        &icons::FOLDER,
        "Extensions folder",
        Some(&status),
        switch,
        s.lock_note(locked),
    )
}

/// Each folder that was skipped, with why.
fn skipped(s: &Prefs, k: &Kit) -> Option<El> {
    let (_, problems) = &s.extensions;
    (!problems.is_empty()).then(|| {
        col()
            .key("extension-problems")
            .w_full()
            .px(ROW_PX)
            .gap(4.0)
            .child(text("Skipped extensions").font(k.ty.ui).color(k.c.text_base))
            .children(problems.iter().map(|problem| {
                text(problem.clone())
                    .font(DESCRIPTION)
                    .color(k.c.text_muted)
                    .wrap()
                    .w_full()
            }))
    })
}

fn heading(k: &Kit, key: &str, title: &str) -> El {
    text(title.to_owned())
        .key(key)
        .role("heading")
        .font(k.ty.ui_medium)
        .color(k.c.text_base)
        .mx(ROW_PX)
        .mt(8.0)
}

fn name_of(s: &Prefs, id: &PackageId) -> String {
    s.extensions
        .0
        .iter()
        .find(|extension| extension.package == *id)
        .map_or_else(|| id.to_string(), |extension| extension.title.clone())
}

fn pending_row(s: &Prefs, k: &Kit, index: usize, request: &ConsentRequest) -> El {
    let (id, revision, scope) = (
        request.package.clone(),
        request.revision.clone(),
        request.scope.clone(),
    );
    let title = format!(
        "{} wants to {}",
        name_of(s, &request.package),
        request.description
    );
    let detail = match request.reason {
        ConsentReason::OsAccess(permission) => {
            format!("macOS hasn't allowed Dupin {} yet.", permission.name())
        }
        ConsentReason::Changed => "An update changed what it asks for.".into(),
        ConsentReason::NotGranted => request.key().to_string(),
    };
    let allow = if let ConsentReason::OsAccess(permission) = request.reason {
        request_access_button(k, &format!("pending-{index}-request"), permission)
    } else {
        Button::new(if scope.needs_pick() { "Choose…" } else { "Allow" })
            .variant(ButtonVariant::Submit)
            .on_press(move |s: &mut Prefs| s.allow(&id, &revision, &scope))
            .build(k)
            .key(format!("pending-{index}-allow"))
    };
    let (deny_id, key) = (request.package.clone(), request.key());
    let deny = Button::new("Deny")
        .variant(ButtonVariant::Outline)
        .on_press(move |s: &mut Prefs| s.revoke(&deny_id, &key))
        .build(k)
        .key(format!("pending-{index}-deny"));
    stacked(
        k,
        glyph(&request.scope),
        &title,
        &detail,
        row().gap(8.0).center_y().child(deny).child(allow),
    )
}

fn package_rows(bridge: &Bridge, k: &Kit, index: usize, extension: &Listed) -> Vec<El> {
    let enabled = bridge.is_enabled(&extension.package);
    let runs = !bridge.is_turned_off(&extension.package);
    let id = extension.package.clone();
    let switch = Switch::new(enabled)
        .label(extension.title.clone())
        .hide_label()
        .on_toggle(move |s: &mut Prefs| s.set_extension_enabled(&id, !enabled))
        .build(k)
        .key(format!("extension-{index}-enabled"));
    let status = status(extension, enabled, runs);
    let mut rows = vec![setting(k, &icons::PUZZLE, "On", Some(&status), switch)];
    let scopes = bridge.scopes(&extension.package);
    if scopes.is_empty() {
        rows.push(setting(
            k,
            &icons::INFO,
            "Declares nothing",
            Some("It runs on what you type alone."),
            row(),
        ));
    }
    for (position, entry) in scopes.into_iter().enumerate() {
        rows.push(scope_row(
            bridge,
            k,
            &format!("extension-{index}-scope-{position}"),
            extension,
            entry,
        ));
    }
    rows
}

fn scope_row(bridge: &Bridge, k: &Kit, key: &str, extension: &Listed, entry: ScopeEntry) -> El {
    let ScopeEntry {
        scope,
        state,
        description,
        permission,
    } = entry;
    let (label, variant) = match state {
        ConsentState::Granted(GrantSource::Local) => ("Allowed", BadgeVariant::Accent),
        ConsentState::Granted(GrantSource::Base) => ("Allowed by config", BadgeVariant::Accent),
        ConsentState::Granted(GrantSource::Bundled) => ("Built in", BadgeVariant::Accent),
        ConsentState::Revoked => ("Revoked", BadgeVariant::Neutral),
        ConsentState::DeniedByBase => ("Denied by config", BadgeVariant::Neutral),
        ConsentState::Changed => ("Changed", BadgeVariant::Neutral),
        ConsentState::Undecided => ("Not allowed", BadgeVariant::Neutral),
    };
    let badge = Badge::new(label)
        .variant(variant)
        .build(k)
        .key(format!("{key}-state"));
    let mut controls = row().gap(8.0).center_y().child(badge);
    let id = extension.package.clone();
    let granted = matches!(state, ConsentState::Granted(_));
    if granted {
        let scope_key = scope.key();
        controls = controls.child(
            Button::new("Revoke")
                .variant(ButtonVariant::Outline)
                .on_press(move |s: &mut Prefs| s.revoke(&id, &scope_key))
                .build(k)
                .key(format!("{key}-revoke")),
        );
        if let Some(permission) = permission
            && bridge.os_access(permission) != OsAccess::Allowed
        {
            controls = controls.child(request_access_button(k, &format!("{key}-request"), permission));
        }
    } else if state != ConsentState::DeniedByBase
        && let Some(revision) = bridge.revision(&extension.package)
    {
        let scope_for_allow = scope.clone();
        controls = controls.child(
            Button::new(if scope.needs_pick() { "Choose…" } else { "Allow" })
                .on_press(move |s: &mut Prefs| s.allow(&id, &revision, &scope_for_allow))
                .build(k)
                .key(format!("{key}-allow")),
        );
    }
    if matches!(scope, Scope::Storage { .. }) {
        let id = extension.package.clone();
        controls = controls.child(
            Button::new("Delete Data")
                .variant(ButtonVariant::Outline)
                .on_press(move |s: &mut Prefs| s.delete_extension_data(&id))
                .build(k)
                .key(format!("{key}-delete-data")),
        );
    }
    let mut detail = scope.key().to_string();
    if let Some(permission) = permission {
        detail.push_str(&format!(" · Also needs macOS {} access", permission.name()));
    }
    for input in dupin_extension_bridge::exec_inputs(&scope) {
        detail.push_str(&format!(" · input {{{input}}} is one line of text"));
    }
    stacked(k, glyph(&scope), &capitalized(&description), &detail, controls)
}

/// A row whose controls sit under its words, since a badge and two buttons don't fit beside
/// them in the detail pane of the narrowest window.
fn stacked(k: &Kit, glyph: &'static Icon, label: &str, detail: &str, controls: El) -> El {
    row()
        .w_full()
        .px(ROW_PX)
        .py(10.0)
        .gap(12.0)
        .label(label)
        .child(icon(glyph, 16.0).color(k.c.icon_base).mt(2.0))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(text(label.to_owned()).font(k.ty.ui).color(k.c.text_base).wrap())
                .child(
                    text(detail.to_owned())
                        .font(DESCRIPTION)
                        .color(k.c.text_muted)
                        .wrap(),
                )
                .child(controls.mt(6.0).flex_wrap()),
        )
}

/// Where the extension came from, and whether its keyword reaches it and what it may use.
fn status(extension: &Listed, enabled: bool, runs: bool) -> String {
    let origin = match extension.kind {
        Kind::Bundled => "Bundled with Dupin",
        Kind::Copy => "Your copy of a bundled extension, unchanged",
        Kind::Modified => "Replaces a bundled extension of the same name, without its grants",
        Kind::User => "From the extensions folder",
    };
    let Some(keyword) = extension.keyword.as_deref().filter(|_| !extension.built_in) else {
        return match (runs, extension.registered, enabled) {
            (false, ..) => format!("{origin}. Off, so its built-in command isn't available."),
            (true, false, _) => format!("{origin}. Not answering: its built-in command is off in Settings."),
            (true, true, true) => {
                format!("{origin}. Answers its built-in command; it can use what you allow below.")
            }
            (true, true, false) => format!(
                "{origin}. Answers its built-in command; it can use nothing below until you turn it on."
            ),
        };
    };
    match (runs, extension.registered, enabled) {
        (false, ..) => format!("{origin}. Off."),
        (true, false, _) => format!("{origin}. Not answering: another command already uses {keyword}."),
        (true, true, true) => {
            format!("{origin}. Type {keyword} then Space; it can use what you allow below.")
        }
        (true, true, false) => {
            format!("{origin}. Type {keyword} then Space; it can use nothing below until you turn it on.")
        }
    }
}

fn request_access_button(k: &Kit, key: &str, permission: OsPermission) -> El {
    Button::new("Request Access")
        .on_press(move |s: &mut Prefs| s.request_os_access(permission))
        .build(k)
        .key(key.to_owned())
}

fn glyph(scope: &Scope) -> &'static Icon {
    match scope {
        Scope::Http { .. } => &icons::SEARCH,
        Scope::Files { .. } => &icons::FOLDER,
        Scope::Exec { .. } | Scope::Script { .. } => &icons::KEYBOARD,
        Scope::Storage { .. } => &icons::FILES,
        Scope::StorageSync => &icons::CLOUD,
        Scope::Clipboard { .. } => &icons::CLIPBOARD,
        Scope::Dictionary => &icons::LANGUAGES,
        Scope::Calculator => &icons::CALCULATOR,
        Scope::Snippets => &icons::QUOTE,
        Scope::Calendar { .. } => &icons::CALENDAR,
        Scope::Contacts { .. } => &icons::CONTACTS,
        Scope::Windows { .. } | Scope::Context { .. } | Scope::Apps { .. } | Scope::Audio { .. } => {
            &icons::PANEL
        }
        Scope::Bluetooth { .. } => &icons::BLUETOOTH,
        Scope::Rows { .. } | Scope::Query => &icons::SEARCH,
    }
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// What Settings shows for a path a scope is bound to.
pub(super) fn shown_path(path: &std::path::Path) -> String {
    tilde(&path.to_string_lossy())
}

impl Prefs {
    /// The page's keys: ⌘F to search, ⎋ to clear it, and, while the list shows a selection,
    /// ↑ and ↓ through the extensions found.
    pub(super) fn extensions_key(&mut self, ev: &KeyEvent, tx: &mut Tx, selection_shown: bool) -> bool {
        match ev.key {
            Key::Command('f') => tx.focus("extension-search", false),
            Key::Escape if !self.extension_browser.query.text.is_empty() => {
                self.extension_browser.query = TextEdit::new("");
                self.extension_browser.query.focused = true;
                self.reveal_extension(tx, selection_shown);
            }
            Key::Down | Key::Up if selection_shown => {
                let shown = shown(self);
                if shown.is_empty() {
                    return true;
                }
                let at =
                    selected(self, &shown).and_then(|(index, _)| shown.iter().position(|&(i, _)| i == index));
                let next = match (ev.key == Key::Down, at) {
                    (true, Some(i)) => (i + 1).min(shown.len() - 1),
                    (false, Some(i)) => i.saturating_sub(1),
                    _ => 0,
                };
                let (index, extension) = shown[next];
                self.extension_browser.selected = Some(extension.package.clone());
                tx.scroll_into_view(format!("extension-{index}"));
            }
            _ => return false,
        }
        true
    }

    /// After the search changes, keeps the selection while the search still finds it, else
    /// selects the first it finds, so clearing the search doesn't move the detail elsewhere, and
    /// scrolls the list to it.
    fn reveal_extension(&mut self, tx: &mut Tx, scroll_selection_into_view: bool) {
        let Some((index, extension)) = selected(self, &shown(self)) else {
            return;
        };
        self.extension_browser.selected = Some(extension.package.clone());
        if scroll_selection_into_view {
            tx.scroll_into_view(format!("extension-{index}"));
        }
    }

    pub fn reflect_extension_access(&mut self, bridge: Bridge) {
        self.access = Some(bridge);
    }

    /// The installed extensions that declare a scope needing `permission`, for its row in
    /// Settings → Permissions: each by name, marked when it holds no grant to use it.
    pub(super) fn extension_consumers(&self, permission: dupin_mac::privacy::Permission) -> Vec<String> {
        let mut names: Vec<String> = self
            .consumers(permission)
            .into_iter()
            .map(|consumer| {
                let name = name_of(self, &consumer.package);
                if consumer.granted && consumer.enabled {
                    name
                } else {
                    format!("{name} (not allowed)")
                }
            })
            .collect();
        names.sort();
        names.dedup();
        names
    }

    /// How the listed extensions use `permission`, whatever the extensions folder's switch says,
    /// since a bundled package runs without it.
    pub(super) fn extension_use(&self, permission: dupin_mac::privacy::Permission) -> ExtensionUse {
        let consumers = self.consumers(permission);
        if consumers
            .iter()
            .any(|consumer| consumer.enabled && consumer.granted)
        {
            ExtensionUse::InUse
        } else if consumers.iter().any(|consumer| consumer.enabled) {
            ExtensionUse::NotAllowed
        } else {
            ExtensionUse::Off
        }
    }

    /// The scopes needing `permission` that the extensions listed now declare. The broker also
    /// holds packages that are no longer listed, such as a user's once the extensions folder is
    /// turned off, until Dupin restarts.
    fn consumers(
        &self,
        permission: dupin_mac::privacy::Permission,
    ) -> Vec<dupin_extension_bridge::OsConsumer> {
        let Some(bridge) = &self.access else {
            return Vec::new();
        };
        bridge
            .os_consumers()
            .into_iter()
            .filter(|consumer| dupin_mac::privacy::Permission::of(consumer.permission) == permission)
            .filter(|consumer| {
                self.extensions
                    .0
                    .iter()
                    .any(|listed| listed.package == consumer.package)
            })
            .collect()
    }

    /// Opens Settings on Extensions with `id` selected, as a consent row's Open Settings does,
    /// clearing a search that would hide it.
    pub fn show_extensions(&mut self, id: PackageId, tx: &mut Tx) {
        self.show(super::Page::Extensions);
        if let Some(extension) = self.extensions.0.iter().find(|extension| extension.package == id) {
            if !matches(self, extension, &self.extension_browser.query.text) {
                self.extension_browser.query = TextEdit::new("");
            }
            self.extension_browser.selected = Some(id.clone());
            self.reveal_extension(tx, true);
        }
        // Show what it asks for, wherever the detail was scrolled to: the row of its first
        // waiting request, which an unlisted package's sits among the notices, or its switch
        // when the request was to turn it on.
        let waiting = self.access.as_ref().and_then(|bridge| {
            bridge
                .pending(None)
                .iter()
                .position(|request| request.package == id)
        });
        match waiting {
            Some(index) => tx.scroll_into_view(format!("pending-{index}-deny")),
            None => {
                if let Some((index, _)) = selected(self, &shown(self)) {
                    tx.scroll_into_view(format!("extension-{index}-enabled"));
                }
            }
        }
    }

    fn allow(&mut self, id: &PackageId, revision: &dupin_extension_bridge::Revision, scope: &Scope) {
        let Some(bridge) = self.access.clone() else { return };
        let binding = match scope {
            _ if !scope.needs_pick() => None,
            Scope::Files { name, kind, .. } => {
                let kind = match kind {
                    dupin_extension_bridge::FilesKind::File => dupin_mac::pick::Kind::File,
                    dupin_extension_bridge::FilesKind::Directory => dupin_mac::pick::Kind::Folder,
                };
                match pick(kind, &format!("Choose what “{name}” may read")) {
                    Some(path) => Some(path),
                    None => return,
                }
            }
            Scope::Exec { name, .. } => match pick(
                dupin_mac::pick::Kind::Program,
                &format!("Choose the program “{name}” runs"),
            ) {
                Some(path) => Some(path),
                None => return,
            },
            _ => None,
        };
        let picked = binding.as_deref().map(shown_path);
        let result = bridge.allow(id, revision, scope, binding);
        self.extension_problem = match result {
            Ok(()) => picked.map(|path| format!("Allowed {path}.")),
            Err(error) => Some(error.to_string()),
        };
    }

    fn revoke(&mut self, id: &PackageId, key: &dupin_extension_bridge::ScopeKey) {
        let Some(bridge) = self.access.clone() else { return };
        self.extension_problem = match bridge.revoke(id, key) {
            Ok(()) if *key == dupin_extension_bridge::ScopeKey::Storage => Some(format!(
                "Revoked. {}'s stored data is kept until you delete it or remove the extension.",
                name_of(self, id)
            )),
            Ok(()) => None,
            Err(error) => Some(error.to_string()),
        };
    }

    /// Deletes what the package stored, off the UI thread, since it removes files.
    fn delete_extension_data(&mut self, id: &PackageId) {
        let Some(bridge) = self.access.clone() else { return };
        let (id, origin) = (id.clone(), bridge.origin(id));
        self.extension_problem = Some(format!("Deleting {}'s stored data.", name_of(self, &id)));
        std::thread::spawn(move || {
            if let Err(failure) = bridge.delete_data(&id, origin) {
                crate::log::warn(&format!("couldn't delete {id}'s stored data: {failure}"));
            }
        });
    }

    /// Turning on a bundled package that ships off is turning on its feature, so it may ask
    /// macOS for what its scopes need, as turning on a built-in feature does.
    fn set_extension_enabled(&mut self, id: &PackageId, enabled: bool) {
        let Some(bridge) = self.access.clone() else { return };
        self.extension_problem = bridge
            .set_enabled(id, enabled)
            .err()
            .map(|error| error.to_string());
        if enabled && self.extension_problem.is_none() {
            for permission in os_access_to_request(&bridge, id) {
                self.request_os_access(permission);
            }
        }
    }

    /// The deliberate press that may ask macOS, never anything Settings does on its own.
    fn request_os_access(&mut self, permission: OsPermission) {
        if cfg!(test) || rune::tooling::is_headless() {
            return;
        }
        match permission {
            OsPermission::Calendars | OsPermission::Contacts => {
                self.prompts
                    .request(dupin_mac::privacy::Permission::of(permission));
            }
            OsPermission::Pasteboard => {
                std::thread::spawn(dupin_mac::clipboard::request_access);
            }
            OsPermission::Accessibility => crate::extensions::access::request_accessibility(),
            OsPermission::Bluetooth => crate::extensions::access::request_bluetooth(),
        }
        self.refresh_permissions();
    }
}

/// How the extensions listed in Settings use a macOS permission.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ExtensionUse {
    /// One that is on holds the scope that needs it.
    InUse,
    /// One that is on declares such a scope, but it isn't allowed.
    NotAllowed,
    /// None that uses it is on.
    Off,
}

/// The macOS access that turning `id` on asks for: what its granted scopes need that macOS hasn't
/// been asked for yet, only for a package whose switch is its feature's. A built-in command's
/// setting asks for its own package, and any other extension asks only through Request Access.
fn os_access_to_request(bridge: &Bridge, id: &PackageId) -> Vec<OsPermission> {
    if !bridge.ships_off(id) {
        return Vec::new();
    }
    let mut permissions: Vec<_> = bridge
        .scopes(id)
        .into_iter()
        .filter(|entry| matches!(entry.state, ConsentState::Granted(_)))
        .filter_map(|entry| entry.permission)
        .filter(|permission| bridge.os_access(*permission) == OsAccess::NotDetermined)
        .collect();
    permissions.sort();
    permissions.dedup();
    permissions
}

pub(super) fn pick(kind: dupin_mac::pick::Kind, message: &str) -> Option<std::path::PathBuf> {
    if cfg!(test) || rune::tooling::is_headless() {
        return None;
    }
    dupin_mac::pick::choose(kind, message)
}

pub(super) fn problem(s: &Prefs, k: &Kit) -> Option<El> {
    s.extension_problem.as_deref().map(|problem| {
        col().key("extension-problem").w_full().px(ROW_PX).child(
            text(problem.to_owned())
                .font(DESCRIPTION)
                .color(k.c.text_base)
                .wrap(),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_says_whether_its_keyword_reaches_it_and_what_it_may_use() {
        let listed = |registered| Listed {
            package: PackageId::new("help").unwrap(),
            title: "Help".into(),
            keyword: Some("help".into()),
            icon: None,
            kind: Kind::User,
            registered,
            main_search: false,
            built_in: false,
        };
        assert_eq!(
            status(&listed(true), true, true),
            "From the extensions folder. Type help then Space; it can use what you allow below."
        );
        assert_eq!(
            status(&listed(true), false, true),
            "From the extensions folder. Type help then Space; it can use nothing below until you turn it on."
        );
        assert_eq!(
            status(&listed(false), true, true),
            "From the extensions folder. Not answering: another command already uses help."
        );
        assert_eq!(
            status(&listed(false), false, false),
            "From the extensions folder. Off."
        );
    }

    #[test]
    fn only_turning_on_a_package_that_ships_off_asks_macos_for_what_its_grants_need() {
        let bridge = Bridge::new(
            dupin_extension_bridge::Broker::new(Default::default(), Default::default()),
            None,
            dupin_extension_bridge::Services::none(),
        );
        let capabilities = |value| dupin_extension_bridge::Capabilities::parse(&value).unwrap();
        let revision = dupin_extension_bridge::Revision::new("blake3:fixture").unwrap();
        let bundled = PackageId::new("bundled:windows").unwrap();
        bridge.set_bundled(&bundled, revision.clone(), false);
        bridge.install(
            &bundled,
            revision.clone(),
            capabilities(serde_json::json!({ "windows": ["read", "arrange"], "dictionary": ["lookup"] })),
        );
        let calendar = PackageId::new("bundled:calendar").unwrap();
        bridge.set_bundled(&calendar, revision.clone(), true);
        bridge.install(
            &calendar,
            revision.clone(),
            capabilities(
                serde_json::json!({ "calendar": { "access": ["read"], "pastDays": 1, "futureDays": 1 } }),
            ),
        );
        let user = PackageId::new("arranger").unwrap();
        bridge.install(
            &user,
            revision.clone(),
            capabilities(serde_json::json!({ "windows": ["arrange"] })),
        );
        let granted = PackageId::new("reader").unwrap();
        bridge.install(
            &granted,
            revision.clone(),
            capabilities(
                serde_json::json!({ "calendar": { "access": ["read"], "pastDays": 1, "futureDays": 1 } }),
            ),
        );
        for entry in bridge.scopes(&granted) {
            bridge.allow(&granted, &revision, &entry.scope, None).unwrap();
        }
        assert_eq!(
            os_access_to_request(&bridge, &bundled),
            [OsPermission::Accessibility]
        );
        assert!(
            os_access_to_request(&bridge, &user).is_empty(),
            "an extension that holds no grant asks for nothing"
        );
        assert!(
            os_access_to_request(&bridge, &calendar).is_empty(),
            "a built-in command's own setting asks for its package"
        );
        assert!(
            os_access_to_request(&bridge, &granted).is_empty(),
            "any other extension asks through Request Access"
        );
        bridge.set_os_access(OsPermission::Accessibility, OsAccess::Denied);
        assert!(
            os_access_to_request(&bridge, &bundled).is_empty(),
            "a decision macOS already holds is changed in System Settings"
        );
    }

    #[test]
    fn a_built_in_row_says_its_command_is_what_answers() {
        let listed = |kind, registered| Listed {
            package: PackageId::new("bundled:calendar").unwrap(),
            title: "Calendar".into(),
            keyword: Some("cal".into()),
            icon: None,
            kind,
            registered,
            main_search: false,
            built_in: true,
        };
        assert_eq!(
            status(&listed(Kind::Bundled, true), true, true),
            "Bundled with Dupin. Answers its built-in command; it can use what you allow below."
        );
        assert_eq!(
            status(&listed(Kind::Copy, false), true, true),
            "Your copy of a bundled extension, unchanged. Not answering: its built-in command is off in Settings."
        );
        assert_eq!(
            status(&listed(Kind::Modified, true), false, true),
            "Replaces a bundled extension of the same name, without its grants. Answers its built-in command; it can use nothing below until you turn it on."
        );
        assert_eq!(
            status(&listed(Kind::Bundled, true), true, false),
            "Bundled with Dupin. Off, so its built-in command isn't available."
        );
    }
}
