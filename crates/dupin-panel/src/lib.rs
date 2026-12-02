mod header;
mod results;
mod theme;

use rune::{Color, El, SystemMaterial, col, effect};

pub use header::{HEADER_H, header, hint_row, mode_chip, query_field};
pub use results::{
    LIST_PAD, RowLabels, list_order, matched_text, result_row, results_box, row_key, text_row, visible_rows,
    windowed_results,
};
pub use theme::{INLINE, Icons, ResolvedTheme, SymbolSize, divider};

const FROST: f32 = 0.45;

pub fn panel(radius: f32, theme: &ResolvedTheme, content: El) -> El {
    col().w_full().child(
        col()
            .key("panel")
            .w_full()
            .radius(radius)
            .continuous_corners()
            .fill(theme.card)
            .system_material(SystemMaterial::Glass)
            .child(content),
    )
}

pub fn launcher(radius: f32, theme: &ResolvedTheme, dark: bool, backdrop: Option<u32>, parts: Vec<El>) -> El {
    let ink = if dark { Color::WHITE } else { Color::BLACK };
    let mut panel = col()
        .key("frost")
        .w_full()
        .radius(radius)
        .continuous_corners()
        .clip_rounded(radius)
        .fill(theme.card.alpha(FROST))
        .border(1.0, ink.alpha(0.08));
    if let Some(mark) = backdrop {
        let accent = theme.accent;
        panel = panel.child(
            effect(mark)
                .key("backdrop")
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .effect_data([accent.r, accent.g, accent.b, if dark { 1.0 } else { 0.0 }]),
        );
    }
    panel.children(parts)
}
