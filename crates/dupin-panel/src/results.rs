use std::hash::{DefaultHasher, Hash, Hasher};

use dupin_core::{Accessory, Item, RowState, Session, View};
use rune::tok::type_;
use rune::{Color, El, GrowthSpec, ScrollSpec, Span, TextStyle, col, rich, row, text};

use super::ResolvedTheme;

pub const LIST_PAD: f32 = 6.0;

pub fn visible_rows(budget: f32, row_height: f32) -> usize {
    ((budget / row_height).floor() as usize).max(1)
}

pub fn list_order<T>(mut rows: Vec<T>, grows_up: bool) -> Vec<T> {
    if grows_up {
        rows.reverse();
    }
    rows
}

pub fn results_box(session: &Session) -> El {
    col()
        .key(format!("results-{}", session.command_id()))
        .transition_motion(rune::tok::motion::SETTLE, rune::Anim::INSTANT)
        .w_full()
        .py(LIST_PAD)
}

pub fn windowed_results(
    session: &Session,
    budget: f32,
    row_height: f32,
    grows_up: bool,
    rows: Vec<El>,
    configure_list: impl FnOnce(El) -> El,
    configure_scroll: impl FnOnce(El) -> El,
) -> El {
    let height = rows.len().min(visible_rows(budget, row_height)) as f32 * row_height;
    let list = col()
        .key("rows")
        .w_full()
        .growth(GrowthSpec::default())
        .no_scroll_anchor()
        .virtualize(row_height)
        .children(list_order(rows, grows_up));
    let scroll = col()
        .key("scroll")
        .w_full()
        .h(height)
        .scroll(ScrollSpec {
            stick_bottom: grows_up,
        })
        .instant_changes()
        .child(configure_list(list));
    results_box(session).child(configure_scroll(scroll))
}

pub fn result_row(
    item: &Item,
    t: &ResolvedTheme,
    height: f32,
    selected: bool,
    icon: Option<El>,
    accessories: &[Accessory],
    now_ms: fn() -> u64,
) -> El {
    let View::Text { subtitle, .. } = &item.view else {
        unreachable!("text row")
    };
    let ink = if selected { t.selected_text } else { t.text };
    let highlight = if selected { t.selected_text } else { t.accent };
    text_row(
        t,
        t.accent,
        height,
        selected,
        icon,
        RowLabels {
            title: title(item, ink, highlight, t),
            subtitle,
            accessories,
            now_ms,
        },
    )
}

pub struct RowLabels<'a> {
    pub title: El,
    pub subtitle: &'a str,
    pub accessories: &'a [Accessory],
    pub now_ms: fn() -> u64,
}

pub fn text_row(
    t: &ResolvedTheme,
    accent: Color,
    height: f32,
    on: bool,
    icon: Option<El>,
    labels: RowLabels<'_>,
) -> El {
    let RowLabels {
        title,
        subtitle,
        accessories,
        now_ms,
    } = labels;
    let ink = if on { t.selected_text } else { t.text_secondary };
    let label = |text: &str, colour: Color| {
        row()
            .h(22.0)
            .px(8.0)
            .radius(6.0)
            .center_y()
            .fill(if on {
                t.selected_text.alpha(0.2)
            } else {
                colour.alpha(0.16)
            })
            .child(
                rune::text(text)
                    .font(t.font(type_::LABEL))
                    .color(if on { t.selected_text } else { colour })
                    .truncate(),
            )
    };
    let accessories = accessories.iter().map(|accessory| match accessory {
        Accessory::Text(text) => rune::text(text).font(t.font(type_::LABEL)).color(ink).truncate(),
        Accessory::Freshness(time) => {
            let now = now_ms();
            rune::text(dupin_core::ago_ms(now, *time))
                .font(t.font(type_::LABEL))
                .color(ink)
                .truncate()
        }
        Accessory::Tag(tag) => label(tag, accent),
        Accessory::State(state) => label(
            state.label(),
            match state {
                RowState::Offline => t.destructive,
                RowState::Stale => t.warning,
            },
        ),
    });
    row().w_full().h(height).px(LIST_PAD).child(
        row()
            .w_full()
            .h_full()
            .px(10.0)
            .gap(12.0)
            .radius(8.0)
            .center_y()
            .fill(if on { accent } else { Color::TRANSPARENT })
            .hover(if on { accent } else { t.hover })
            .children(icon)
            .child(
                col().grow(1.0).min_w(0.0).gap(2.0).child(title).child(
                    text(subtitle)
                        .font(t.font(type_::LABEL))
                        .color(if on {
                            t.selected_text.alpha(0.78)
                        } else {
                            t.text_secondary
                        })
                        .truncate(),
                ),
            )
            .children(accessories),
    )
}

fn title(item: &Item, ink: Color, highlight: Color, t: &ResolvedTheme) -> El {
    matched_text(item.display_title(), &item.matched, highlight)
        .font(t.font(TextStyle::new(15.0, 500.0).lh(20.0)))
        .color(ink)
        .truncate()
}

pub fn matched_text(content: &str, matched: &[usize], highlight: Color) -> El {
    let byte_of: Vec<usize> = content
        .char_indices()
        .map(|(b, _)| b)
        .chain([content.len()])
        .collect();
    let spans = matched
        .iter()
        .filter(|&&c| c + 1 < byte_of.len())
        .map(|&c| Span::new(byte_of[c], byte_of[c + 1]).bold().color(highlight))
        .collect();
    rich(content, spans)
}

pub fn row_key(id: &str) -> String {
    let mut h = DefaultHasher::new();
    id.hash(&mut h);
    format!("row-{:016x}", h.finish())
}
