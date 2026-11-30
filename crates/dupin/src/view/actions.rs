use dupin_core::View;
use rune::tok::type_;
use rune::{Color, El, ScrollSpec, col, row, text};

use crate::ui::{ActionStage, ApplicationState, Found, SEND_TO, Ui};

use super::header::{HEADER_H, mode_chip, query_field};
use super::results::{LIST_PAD, item_icon, list_order, matched_text, visible_rows};
use super::theme::ResolvedTheme;

pub(super) fn action_header(s: &Ui, t: &ResolvedTheme, accent: Color) -> El {
    let screen = s.action_screen.as_ref().unwrap();
    let (placeholder, back) = match &screen.stage {
        ActionStage::List => ("Filter actions", "← Search"),
        ActionStage::Applications { .. } => ("Filter apps", "← Actions"),
        ActionStage::Receivers { .. } => (SEND_TO, "← Actions"),
        ActionStage::Confirm { .. } => return confirmation_header(s, t),
    };
    let icon = item_icon(s, screen.item.icon.as_ref(), false, t.text);
    row()
        .key("header")
        .w_full()
        .h(HEADER_H)
        .px(18.0)
        .gap(12.0)
        .center_y()
        .children(icon)
        .child(
            mode_chip(screen.item.display_title(), None, t, accent)
                .max_w((s.theme.panel_width as f32 * 0.3).min(280.0)),
        )
        .child(query_field(s, placeholder, t, accent))
        .child(back_label(back, t))
}

/// A confirmation takes nothing typed, so its header names the row in the field's place.
fn confirmation_header(s: &Ui, t: &ResolvedTheme) -> El {
    let screen = s.action_screen.as_ref().unwrap();
    let icon = item_icon(s, screen.item.icon.as_ref(), false, t.text);
    let subtitle = match &screen.item.view {
        View::Text { subtitle, .. } if !subtitle.is_empty() => subtitle.as_str(),
        _ => "Actions",
    };
    row()
        .key("action-context")
        .w_full()
        .h(HEADER_H)
        .px(18.0)
        .gap(12.0)
        .center_y()
        .children(icon)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(screen.item.display_title())
                        .font(t.font(type_::TITLE))
                        .color(t.text)
                        .truncate(),
                )
                .child(
                    text(subtitle)
                        .font(t.font(type_::LABEL))
                        .color(t.text_secondary)
                        .truncate(),
                ),
        )
        .child(back_label("← Actions", t))
}

fn back_label(label: &'static str, t: &ResolvedTheme) -> El {
    text(label)
        .font(t.font(type_::LABEL))
        .color(t.text_secondary)
        .on_press_tx(|s: &mut Ui, tx| {
            s.action_back(tx);
        })
}

fn application_locations(apps: &[dupin_mac::workspace::Application]) -> Vec<Option<String>> {
    let names: Vec<_> = apps.iter().map(|app| app.name.to_lowercase()).collect();
    let mut counts = std::collections::HashMap::new();
    for name in &names {
        *counts.entry(name).or_insert(0) += 1;
    }
    apps.iter()
        .zip(&names)
        .map(|(app, name)| {
            if counts[name] > 1 {
                app.path
                    .parent()
                    .map(|parent| dupin_core::item::tilde(&parent.to_string_lossy()))
            } else {
                None
            }
        })
        .collect()
}

pub(super) fn action_list(s: &Ui, t: &ResolvedTheme, accent: Color) -> El {
    let screen = s.action_screen.as_ref().unwrap();
    let row_height = s.theme.row_height as f32 - 8.0;
    let found = screen.found();
    let filter_selected = screen.filter().map_or(0, |filter| filter.selected);
    match &screen.stage {
        ActionStage::Applications { state, .. } => {
            let mut list = col().key("applications").w_full().py(LIST_PAD);
            match state {
                ApplicationState::Loading => {
                    list = list.child(text("Finding apps…").color(t.text_secondary).padding(16.0))
                }
                ApplicationState::Failed(error) => {
                    list = list.child(text(error).color(t.text_secondary).padding(16.0).wrap())
                }
                ApplicationState::Ready(apps) if apps.is_empty() => {
                    list = list.child(
                        text("No apps can open this item")
                            .color(t.text_secondary)
                            .padding(16.0),
                    )
                }
                ApplicationState::Ready(_) if found.is_empty() => {
                    list = list.child(text("No matching apps").color(t.text_secondary).padding(16.0))
                }
                ApplicationState::Ready(apps) => {
                    let locations = application_locations(apps);
                    list = list.child(
                        col()
                            .w_full()
                            .max_h(s.list_budget)
                            .scroll(ScrollSpec {
                                stick_bottom: s.grows_up(),
                            })
                            .children(list_order(
                                found
                                    .iter()
                                    .enumerate()
                                    .map(|(place, found)| {
                                        let index = found.index;
                                        let app = &apps[index];
                                        let on = place == filter_selected;
                                        let ink = if on { t.selected_text } else { t.text };
                                        let icon = item_icon(
                                            s,
                                            Some(&dupin_core::Icon::File(app.path.clone())),
                                            true,
                                            ink,
                                        );
                                        row()
                                            .key(format!("action-{place}"))
                                            .w_full()
                                            .h(44.0)
                                            .px(12.0)
                                            .gap(12.0)
                                            .center_y()
                                            .radius(8.0)
                                            .fill(if on { accent } else { Color::TRANSPARENT })
                                            .hover(if on { accent } else { t.hover })
                                            .children(icon)
                                            .child(
                                                col()
                                                    .grow(1.0)
                                                    .min_w(0.0)
                                                    .child(
                                                        matched_title(&app.name, found, on, t, accent)
                                                            .font(t.font(type_::BODY))
                                                            .color(ink)
                                                            .truncate(),
                                                    )
                                                    .children(locations[index].as_deref().map(|location| {
                                                        text(location)
                                                            .font(t.font(type_::LABEL))
                                                            .color(if on {
                                                                t.selected_text
                                                            } else {
                                                                t.text_secondary
                                                            })
                                                            .truncate()
                                                    })),
                                            )
                                            .child(
                                                text(if app.default { "Default" } else { "" })
                                                    .font(t.font(type_::LABEL))
                                                    .color(t.text_secondary),
                                            )
                                            .on_press_tx(move |s: &mut Ui, tx| s.pick_application(index, tx))
                                    })
                                    .collect(),
                                s.grows_up(),
                            )),
                    );
                }
            }
            return list;
        }
        ActionStage::Receivers { actions, .. } => {
            return action_options(
                "receivers",
                s,
                row_height,
                t,
                found
                    .iter()
                    .enumerate()
                    .map(|(place, found)| {
                        let index = found.index;
                        let title =
                            matched_title(&actions[index].title, found, place == filter_selected, t, accent);
                        action_row(title, place, filter_selected, row_height, false, t, accent)
                            .on_press_tx(move |s: &mut Ui, tx| s.pick_receiver(index, tx))
                    })
                    .collect(),
            );
        }
        ActionStage::Confirm {
            action_id, selected, ..
        } => {
            let action = screen.item.item_action(action_id).unwrap();
            let confirmation = action.confirmation().unwrap();
            let path = match screen.item.action(action_id) {
                Some(dupin_core::Action::Trash(path)) => Some(path.to_string_lossy()),
                _ => None,
            };
            let prompt = std::iter::once(
                col()
                    .padding(16.0)
                    .gap(6.0)
                    .child(
                        text(&confirmation.prompt)
                            .font(t.font(type_::BODY))
                            .color(t.text)
                            .wrap(),
                    )
                    .children(path.as_deref().map(|path| {
                        text(path)
                            .font(t.font(type_::LABEL))
                            .color(t.text_secondary)
                            .wrap()
                    })),
            );
            let buttons = ["Cancel", confirmation.button.as_str()]
                .into_iter()
                .enumerate()
                .map(|(index, title)| {
                    let on = index == *selected;
                    let red = t.destructive;
                    row()
                        .key(format!("action-{index}"))
                        .w_full()
                        .h(44.0)
                        .px(12.0)
                        .center_y()
                        .radius(8.0)
                        .fill(if on {
                            if index == 1 { red } else { accent }
                        } else {
                            Color::TRANSPARENT
                        })
                        .child(text(title).font(t.font(type_::BODY)).color(if on {
                            t.selected_text
                        } else if index == 1 {
                            red
                        } else {
                            t.text
                        }))
                        .on_press_tx(move |s: &mut Ui, tx| s.select_confirmation(index, tx))
                });
            return col()
                .key("confirmation")
                .w_full()
                .py(LIST_PAD)
                .children(list_order(prompt.chain(buttons).collect(), s.grows_up()));
        }
        ActionStage::List => {}
    }
    let rows = found
        .iter()
        .enumerate()
        .map(|(place, found)| {
            let on = place == filter_selected;
            let row = |title: &str, destructive| {
                let title = matched_title(title, found, on, t, accent);
                action_row(title, place, filter_selected, row_height, destructive, t, accent)
            };
            let Some(action) = screen.item.actions.get(found.index) else {
                return row(SEND_TO, false).on_press_tx(Ui::show_receivers);
            };
            let key = screen.key.clone();
            let id = action.id.clone();
            row(&action.title, action.confirmation().is_some())
                .on_press_tx(move |s: &mut Ui, tx| s.pick_action(&key, &id, tx))
        })
        .collect();
    action_options("actions", s, row_height, t, rows)
}

fn action_options(key: &str, s: &Ui, row_height: f32, t: &ResolvedTheme, rows: Vec<El>) -> El {
    let list = col().key(key).w_full().py(LIST_PAD);
    if rows.is_empty() {
        return list.child(text("No matching actions").color(t.text_secondary).padding(16.0));
    }
    list.max_h(row_height * visible_rows(s.list_budget, row_height) as f32 + 2.0 * LIST_PAD)
        .scroll(ScrollSpec {
            stick_bottom: s.grows_up(),
        })
        .children(list_order(rows, s.grows_up()))
}

fn matched_title(title: &str, found: &Found, on: bool, t: &ResolvedTheme, accent: Color) -> El {
    matched_text(title, &found.matched, if on { t.selected_text } else { accent })
}

fn action_row(
    title: El,
    index: usize,
    selected: usize,
    height: f32,
    destructive: bool,
    t: &ResolvedTheme,
    accent: Color,
) -> El {
    let on = index == selected;
    row()
        .key(format!("action-{index}"))
        .w_full()
        .h(height)
        .px(LIST_PAD)
        .child(
            row()
                .w_full()
                .h_full()
                .px(12.0)
                .gap(12.0)
                .center_y()
                .radius(8.0)
                .fill(if on { accent } else { Color::TRANSPARENT })
                .hover(if on { accent } else { t.hover })
                .child(
                    title
                        .font(t.font(type_::BODY))
                        .color(if on {
                            t.selected_text
                        } else if destructive {
                            t.destructive
                        } else {
                            t.text
                        })
                        .grow(1.0)
                        .min_w(0.0)
                        .truncate(),
                )
                .child(
                    text(if on { "↩" } else { "" })
                        .font(t.font(type_::LABEL))
                        .color(t.selected_text.alpha(0.78)),
                ),
        )
}

#[cfg(test)]
mod tests {
    use super::application_locations;

    #[test]
    fn duplicate_application_names_include_their_locations() {
        let home = std::env::var("HOME").unwrap_or_default();
        let user_applications = std::path::Path::new(&home).join("Applications");
        let apps = vec![
            dupin_mac::workspace::Application {
                path: "/Applications/Viewer.app".into(),
                name: "Viewer".into(),
                default: false,
            },
            dupin_mac::workspace::Application {
                path: user_applications.join("Viewer.app"),
                name: "viewer".into(),
                default: false,
            },
            dupin_mac::workspace::Application {
                path: "/Applications/Other.app".into(),
                name: "Other".into(),
                default: true,
            },
        ];
        assert_eq!(
            application_locations(&apps),
            vec![
                Some("/Applications".into()),
                Some(if home.is_empty() {
                    "Applications".into()
                } else {
                    "~/Applications".into()
                }),
                None,
            ]
        );
    }
}
