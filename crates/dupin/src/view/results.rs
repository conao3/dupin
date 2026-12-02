use dupin_core::{Item, Rows, View};
pub use dupin_panel::row_key;
pub(crate) use dupin_panel::visible_rows;
pub(super) use dupin_panel::{LIST_PAD, list_order, matched_text};
use dupin_panel::{results_box, windowed_results};
use rune::tok::type_;
use rune::{Align, Color, El, GrowthSpec, ScrollSpec, TextStyle, col, el, row, text};

use crate::ui::{ICON_SIZE, Ui};

use super::theme::ResolvedTheme;

pub const DEFAULT_LIST_BUDGET: f32 = 416.0;
const MAX_LIST_BUDGET: f32 = 2.0 * DEFAULT_LIST_BUDGET;
const LIST_MARGIN: f32 = 2.0 * LIST_PAD + 1.0 + 24.0;

const RECOMMENDED_SHARE: f32 = 0.75;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ListFit {
    pub budget: f32,
    pub recommended: u8,
}

pub fn list_fit(room: Option<f32>, rows: Rows, row_height: f32) -> ListFit {
    let space = room.map(|room| room - LIST_MARGIN);
    let (fewest, most) = (f32::from(Rows::MIN), f32::from(Rows::MAX));
    let recommended = (space.map_or(DEFAULT_LIST_BUDGET, |space| space * RECOMMENDED_SHARE) / row_height)
        .floor()
        .clamp(fewest, most);
    let budget = match rows {
        Rows::Auto => space.map_or(DEFAULT_LIST_BUDGET, |space| {
            space.clamp(DEFAULT_LIST_BUDGET, MAX_LIST_BUDGET)
        }),
        Rows::Count(count) => {
            let fits = space.map_or(most, |space| (space / row_height).floor());
            f32::from(count).min(fits).max(fewest) * row_height
        }
    };
    ListFit {
        budget,
        recommended: recommended as u8,
    }
}

pub(super) const SECTION_H: f32 = 30.0;

const CARDS_EXTRA_H: f32 = 24.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Layout {
    Windowed,
    Sectioned,
    Cards,
    WindowedCard,
}

fn layout(s: &Ui, items: &[Item]) -> Layout {
    let text_only = items.iter().all(|item| matches!(item.view, View::Text { .. }));
    let cards = !text_only || (0..items.len()).any(|index| s.session.detail(index).is_some());
    let headings = (0..items.len()).any(|index| s.session.section_start(index).is_some());
    let long = items.len() > 2 * visible_rows(s.list_budget, s.theme.row_height as f32);
    match (cards, headings) {
        (false, false) => Layout::Windowed,
        (false, true) => Layout::Sectioned,
        (true, false) if text_only && long && only_selected_shows_detail(s, items) => Layout::WindowedCard,
        (true, _) => Layout::Cards,
    }
}

fn only_selected_shows_detail(s: &Ui, items: &[Item]) -> bool {
    let selected = s.session.selected();
    (0..items.len()).all(|index| index == selected || s.session.detail(index).is_none())
}

pub fn wanted_rows(s: &Ui, in_view: std::ops::Range<usize>) -> Vec<usize> {
    let items = s.session.items();
    if !matches!(layout(s, items), Layout::Windowed | Layout::WindowedCard) {
        return (0..items.len()).collect();
    }
    let screen = visible_rows(s.list_budget, s.theme.row_height as f32);
    let around = |range: std::ops::Range<usize>| {
        range.start.saturating_sub(screen)..range.end.saturating_add(screen).min(items.len())
    };
    let selected = s.session.selected();
    let mut rows: Vec<usize> = around(in_view).chain(around(selected..selected + 1)).collect();
    rows.sort_unstable();
    rows.dedup();
    rows
}

pub(super) fn results(s: &Ui, items: &[Item], t: &ResolvedTheme, accent: Color) -> El {
    let gutter = items.iter().any(|item| item.icon.is_some());
    let layout = layout(s, items);
    if layout == Layout::WindowedCard {
        let selected = s.session.selected();
        let rows: Vec<El> = items
            .iter()
            .enumerate()
            .map(|(index, item)| {
                let on = index == selected;
                let row = match s.session.detail(index) {
                    Some(detail) => super::detail::detail_card(s, item, detail, index, on, t, accent),
                    None => result_row(s, item, index, on, gutter, t),
                };
                row.key(row_key(&s.session.layout_key(index)))
            })
            .collect();
        let list = col()
            .key("rows")
            .w_full()
            .growth(GrowthSpec::default())
            .no_scroll_anchor()
            .virtualize(s.theme.row_height as f32)
            .on_visible_rows(rows_in_view(s, rows.len()))
            .children(list_order(rows, s.grows_up()));
        return results_box(&s.session).child(
            col()
                .key("scroll")
                .w_full()
                .h(s.list_budget + CARDS_EXTRA_H)
                .scroll(list_scroll(s))
                .on_scroll_offset(report_offset(s))
                .instant_changes()
                .child(list),
        );
    }
    if layout == Layout::Cards {
        let rows = items
            .iter()
            .enumerate()
            .map(|(index, item)| {
                let on = index == s.session.selected();
                let row = if let Some(detail) = s.session.detail(index) {
                    super::detail::detail_card(s, item, detail, index, on, t, accent)
                } else {
                    match &item.view {
                        View::Text { .. } => result_row(s, item, index, on, gutter, t),
                        View::Detail { .. } | View::Pair { .. } => {
                            content_card(s, item, index, on, t, accent)
                        }
                    }
                };
                sectioned(s, index, row, t)
            })
            .collect::<Vec<_>>();
        let content = col()
            .key("content-rows")
            .w_full()
            .children(list_order(rows, s.grows_up()));
        return results_box(&s.session).child(
            col()
                .key("content-scroll")
                .w_full()
                .shrink()
                .max_h(s.list_budget + CARDS_EXTRA_H)
                .scroll(list_scroll(s))
                .on_scroll_offset(report_offset(s))
                .child(content),
        );
    }
    let row_height = s.theme.row_height as f32;
    let selected = s.session.selected();
    let rows: Vec<El> = items
        .iter()
        .enumerate()
        .map(|(i, item)| {
            let row = result_row(s, item, i, i == selected, gutter, t);
            sectioned(s, i, row, t)
        })
        .collect();
    if layout == Layout::Windowed {
        let visible = rows_in_view(s, rows.len());
        return windowed_results(
            &s.session,
            s.list_budget,
            row_height,
            s.grows_up(),
            rows,
            |list| list.on_visible_rows(visible),
            |scroll| scroll.on_scroll_offset(report_offset(s)),
        );
    }
    let headings = (0..items.len())
        .filter(|&index| s.session.section_start(index).is_some())
        .count();
    let full = items.len() as f32 * row_height + headings as f32 * SECTION_H;
    let height = full.min(visible_rows(s.list_budget, row_height) as f32 * row_height);
    let list = col()
        .key("rows")
        .w_full()
        .growth(GrowthSpec::default())
        .no_scroll_anchor();
    results_box(&s.session).child(
        col()
            .key("scroll")
            .w_full()
            .h(height)
            .scroll(list_scroll(s))
            .on_scroll_offset(report_offset(s))
            .instant_changes()
            .child(list.children(list_order(rows, s.grows_up()))),
    )
}

fn list_scroll(s: &Ui) -> ScrollSpec {
    ScrollSpec {
        stick_bottom: s.grows_up(),
    }
}

fn rows_in_view(s: &Ui, len: usize) -> impl Fn(&mut Ui, std::ops::Range<usize>) -> bool + 'static {
    let grows_up = s.grows_up();
    move |s, shown| s.rows_in_view(result_range(shown, len, grows_up))
}

fn result_range(shown: std::ops::Range<usize>, len: usize, grows_up: bool) -> std::ops::Range<usize> {
    if grows_up {
        len.saturating_sub(shown.end)..len.saturating_sub(shown.start)
    } else {
        shown
    }
}

fn report_offset(s: &Ui) -> impl Fn(rune::ScrollPos) + 'static {
    let offset = s.list_offset.clone();
    let grows_up = s.grows_up();
    move |at| {
        offset.set(if grows_up {
            (at.max[1] - at.offset[1]).max(0.0)
        } else {
            at.offset[1]
        });
    }
}

fn sectioned(s: &Ui, index: usize, result: El, t: &ResolvedTheme) -> El {
    let Some(section) = s.session.section_start(index) else {
        return result.key(row_key(&s.session.layout_key(index)));
    };
    let key = row_key(&s.session.layout_key(index));
    let heading = row()
        .key(format!("{key}-section"))
        .w_full()
        .h(SECTION_H)
        .px(LIST_PAD + 10.0)
        .center_y()
        .role("heading")
        .child(
            text(section)
                .font(t.font(type_::SECTION))
                .color(t.text_secondary)
                .truncate(),
        );
    let result = result.key(format!("{key}-row"));
    let section = col().key(key).w_full();
    if s.grows_up() {
        section.child(result).child(heading.pb(8.0))
    } else {
        section.child(heading.pt(8.0)).child(result)
    }
}

fn content_card(s: &Ui, item: &Item, index: usize, on: bool, t: &ResolvedTheme, accent: Color) -> El {
    let title = match &item.view {
        View::Detail { title, .. } => Some(title.as_str()),
        _ => None,
    };
    let body = match &item.view {
        View::Detail { body, .. } => col()
            .key(format!("{}-body", row_key(&s.session.layout_key(index))))
            .w_full()
            .shrink()
            .min_h(20.0)
            .max_h(340.0)
            .scroll(ScrollSpec { stick_bottom: false })
            .child(detail_body(&s.session.layout_key(index), body, t)),
        View::Pair { source, result } => row()
            .key(format!("{}-pair", row_key(&s.session.layout_key(index))))
            .w_full()
            .gap(16.0)
            .center_y()
            .selection_group(true)
            .child(pair_value(
                &s.session.layout_key(index),
                "source",
                source,
                "Source",
                t,
            ))
            .child(
                text("→")
                    .font(t.font(TextStyle::new(28.0, 400.0)))
                    .color(t.text_secondary),
            )
            .child(pair_value(
                &s.session.layout_key(index),
                "result",
                result,
                "Result",
                t,
            )),
        View::Text { .. } => unreachable!("text row"),
    };
    card_slot(card(s, item, index, on, title, t, accent).child(body))
}

pub(super) fn card_slot(card: El) -> El {
    col().w_full().px(LIST_PAD).py(LIST_PAD).child(card)
}

pub(super) fn card(
    s: &Ui,
    item: &Item,
    index: usize,
    on: bool,
    title: Option<&str>,
    t: &ResolvedTheme,
    accent: Color,
) -> El {
    let id = s.session.result_key(index);
    let mut card = col()
        .w_full()
        .px(22.0)
        .py(18.0)
        .gap(16.0)
        .radius(8.0)
        .fill(t.card)
        .border(1.0, if on { accent } else { Color::TRANSPARENT });
    let mut header = row().w_full().center_y().gap(12.0);
    header = match title {
        Some(title) => header.child(
            text(title)
                .font(t.font(TextStyle::new(24.0, 600.0)))
                .color(t.text)
                .grow(1.0)
                .min_w(0.0)
                .wrap(),
        ),
        None => header.child(el().grow(1.0)),
    };
    if item.has_actions() {
        header = header.child(
            text("→ Actions")
                .font(t.font(type_::BODY))
                .color(accent)
                .cursor(rune::Cursor::Pointer)
                .hover(t.hover)
                .on_press_tx(move |s: &mut Ui, tx| s.actions(&id, tx)),
        );
    }
    if title.is_some() || item.has_actions() {
        card = card.child(header);
    }
    card
}

fn pair_value(id: &str, part: &str, value: &str, label: &str, t: &ResolvedTheme) -> El {
    col()
        .grow(1.0)
        .min_w(0.0)
        .gap(6.0)
        .child(
            text(value)
                .key(format!("{}-{part}", row_key(id)))
                .w_full()
                .font(t.font(TextStyle::new(28.0, 600.0).lh(36.0)))
                .color(t.text)
                .align(Align::Center)
                .wrap()
                .selectable(true),
        )
        .child(
            text(label)
                .w_full()
                .font(t.font(type_::LABEL))
                .color(t.text_secondary)
                .align(Align::Center),
        )
}

fn detail_body(id: &str, body: &str, t: &ResolvedTheme) -> El {
    let boundaries: Vec<usize> = std::iter::once(0)
        .chain(
            body.match_indices('•')
                .map(|(index, _)| index)
                .filter(|&index| index > 0),
        )
        .chain(std::iter::once(body.len()))
        .collect();
    col()
        .key(format!("{}-selection", row_key(id)))
        .w_full()
        .gap(12.0)
        .selection_group(true)
        .children(
            boundaries
                .array_windows()
                .enumerate()
                .map(|(index, &[start, end])| {
                    text(body[start..end].trim_end())
                        .key(format!("{}-paragraph-{index}", row_key(id)))
                        .w_full()
                        .font(t.font(TextStyle::new(16.0, 400.0).lh(25.0)))
                        .color(t.text)
                        .wrap()
                        .selectable(true)
                }),
        )
}

fn result_row(s: &Ui, item: &Item, index: usize, on: bool, gutter: bool, t: &ResolvedTheme) -> El {
    let icon = item_icon(
        s,
        item.icon.as_ref(),
        gutter,
        if on { t.selected_text } else { t.text },
    );
    let id = s.session.result_key(index);
    dupin_panel::result_row(
        item,
        t,
        s.theme.row_height as f32,
        on,
        icon,
        s.session.accessories(index),
        || crate::extensions::Clock::launcher().now_ms(),
    )
    .on_press_tx(move |s: &mut Ui, tx| s.open(&id, tx))
}

pub(super) fn item_icon(s: &Ui, icon: Option<&dupin_core::Icon>, gutter: bool, ink: Color) -> Option<El> {
    if icon.is_none() && !gutter {
        return None;
    }
    let slot = el().size(ICON_SIZE, ICON_SIZE);
    if let Some(dupin_core::Icon::Symbol(name)) = icon {
        return Some(match crate::symbols::symbol(name, crate::symbols::ROW, ink) {
            Some(pixels) => slot.pixels(&pixels),
            None => slot,
        });
    }
    Some(match (icon, icon.and_then(|icon| s.icons.get(icon))) {
        (Some(dupin_core::Icon::Host(_)), Some(image)) => {
            slot.radius(4.0).pixels_fit(image.pixels(), rune::SurfaceFit::Fit)
        }
        (_, Some(image)) => slot.pixels(image.pixels()),
        (_, None) => slot,
    })
}

#[cfg(test)]
mod tests {
    use dupin_core::Rows;

    use super::{DEFAULT_LIST_BUDGET, MAX_LIST_BUDGET, list_fit, list_order, result_range, visible_rows};

    #[test]
    fn a_list_that_runs_upwards_puts_the_first_match_next_to_the_field() {
        assert_eq!(list_order(vec![0, 1, 2], false), [0, 1, 2]);
        assert_eq!(list_order(vec![0, 1, 2], true), [2, 1, 0]);
    }

    #[test]
    fn rows_in_view_are_reported_by_result_index() {
        assert_eq!(result_range(6..10, 10, true), 0..4);
        assert_eq!(result_range(0..3, 10, true), 7..10);
        assert_eq!(result_range(6..10, 10, false), 6..10);
        assert_eq!(result_range(0..0, 0, true), 0..0);
    }

    #[test]
    fn themed_lists_keep_the_original_height_budget() {
        assert_eq!(visible_rows(DEFAULT_LIST_BUDGET, 52.0), 8);
        for height in [44.0, 52.0, 64.0, 72.0, 92.0, 100.0] {
            let rows = visible_rows(DEFAULT_LIST_BUDGET, height);
            assert!(rows as f32 * height <= DEFAULT_LIST_BUDGET);
            assert!((rows + 1) as f32 * height > DEFAULT_LIST_BUDGET);
        }
        assert_eq!(visible_rows(DEFAULT_LIST_BUDGET, 1000.0), 1);
    }

    fn budget(room: Option<f32>, rows: Rows) -> f32 {
        list_fit(room, rows, 52.0).budget
    }

    fn recommended(room: Option<f32>, row_height: f32) -> u8 {
        list_fit(room, Rows::Auto, row_height).recommended
    }

    #[test]
    fn more_room_shows_more_rows_up_to_a_limit() {
        assert_eq!(budget(None, Rows::Auto), DEFAULT_LIST_BUDGET);
        assert_eq!(budget(Some(0.0), Rows::Auto), DEFAULT_LIST_BUDGET);
        assert_eq!(budget(Some(300.0), Rows::Auto), DEFAULT_LIST_BUDGET);
        let roomy = budget(Some(700.0), Rows::Auto);
        assert!(roomy > DEFAULT_LIST_BUDGET && roomy < 700.0);
        assert!(visible_rows(roomy, 52.0) > visible_rows(DEFAULT_LIST_BUDGET, 52.0));
        assert_eq!(budget(Some(5000.0), Rows::Auto), MAX_LIST_BUDGET);
        assert_eq!(visible_rows(MAX_LIST_BUDGET, 52.0), 16);
    }

    #[test]
    fn a_row_count_holds_where_it_fits_and_shrinks_to_the_display_where_it_does_not() {
        assert_eq!(budget(Some(600.0), Rows::Count(5)), 5.0 * 52.0);
        assert_eq!(budget(Some(600.0), Rows::Count(10)), 10.0 * 52.0);
        assert_eq!(budget(Some(600.0), Rows::Count(16)), 10.0 * 52.0);
        assert_eq!(budget(Some(5000.0), Rows::Count(16)), 16.0 * 52.0);
        assert_eq!(budget(Some(0.0), Rows::Count(8)), f32::from(Rows::MIN) * 52.0);
        assert_eq!(budget(None, Rows::Count(16)), 16.0 * 52.0);
        for count in [Rows::MIN, 9, Rows::MAX] {
            let fit = list_fit(Some(5000.0), Rows::Count(count), 72.0);
            assert_eq!(visible_rows(fit.budget, 72.0), usize::from(count));
        }
        assert_eq!(
            visible_rows(list_fit(Some(600.0), Rows::Count(16), 72.0).budget, 72.0),
            7
        );
    }

    #[test]
    fn the_recommendation_fills_three_quarters_of_the_room_in_whole_rows() {
        assert_eq!(recommended(Some(440.0), 52.0), 5);
        assert_eq!(recommended(Some(700.0), 52.0), 9);
        assert_eq!(recommended(Some(700.0), 72.0), 6);
        assert_eq!(recommended(Some(700.0), 100.0), 4);
        assert_eq!(recommended(Some(1171.0), 52.0), Rows::MAX);
        assert_eq!(recommended(Some(100.0), 52.0), Rows::MIN);
        assert_eq!(recommended(None, 52.0), 8);
        assert_eq!(recommended(None, 100.0), 4);
        for room in [400.0, 700.0, 1000.0] {
            for row_height in [52.0, 72.0, 100.0] {
                let count = recommended(Some(room), row_height);
                let fit = list_fit(Some(room), Rows::Count(count), row_height);
                assert_eq!(
                    visible_rows(fit.budget, row_height),
                    usize::from(count),
                    "the recommendation for {room} points of room fits it"
                );
            }
        }
    }
}
