use dupin_core::Icon;
use rune::tok;
use rune::{Color, El, Pixels, TextStyle, el, row, text};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SymbolSize {
    pub square: f32,
    pub glyph: f32,
}

pub const INLINE: SymbolSize = SymbolSize {
    square: 16.0,
    glyph: 14.0,
};

const FIELD: SymbolSize = SymbolSize {
    square: 24.0,
    glyph: 20.0,
};

#[derive(Clone, Copy)]
pub struct Icons {
    pub symbol: fn(&str, SymbolSize, Color) -> Option<Pixels>,
    pub icon: fn(&Icon, SymbolSize, Color) -> Option<Pixels>,
}

/// The search icon on a system without the default symbol.
const FALLBACK_SEARCH_GLYPH: &str = "⌕";

pub struct ResolvedTheme {
    palette: tok::Theme,
    pub accent: Color,
    pub selected_text: Color,
    pub destructive: Color,
    pub(crate) warning: Color,
    scale: f32,
    family: tok::Family,
    search_icon: dupin_core::config::SearchIcon,
}
impl std::ops::Deref for ResolvedTheme {
    type Target = tok::Theme;
    fn deref(&self) -> &Self::Target {
        &self.palette
    }
}
impl ResolvedTheme {
    pub fn new(theme: &dupin_core::config::Theme, dark: bool) -> Self {
        let c = if dark { &theme.dark } else { &theme.light };
        let mut palette = tok::theme(dark);
        fn color(value: &Option<String>, fallback: Color) -> Color {
            value
                .as_ref()
                .and_then(|v| rune::color::hex(v))
                .unwrap_or(fallback)
        }
        palette.card = color(&c.background, palette.card);
        palette.text = color(&c.text, palette.text);
        palette.text_secondary = color(&c.secondary, palette.text_secondary);
        palette.hover = color(&c.hover, palette.hover);
        palette.separator = color(&c.separator, palette.separator);
        Self {
            palette,
            accent: color(&c.accent, tok::accent(0, dark)),
            selected_text: color(&c.selected_text, Color::WHITE),
            destructive: rune::color::hex(if dark { "#FF453A" } else { "#FF3B30" }).unwrap(),
            warning: rune::color::hex(if dark { "#FF9F0A" } else { "#C93400" }).unwrap(),
            scale: theme.font_size as f32 / 15.0,
            family: match &theme.font_family {
                dupin_core::config::FontFamily::System => tok::Family::Sans,
                dupin_core::config::FontFamily::Monospace => tok::Family::SystemMono,
                dupin_core::config::FontFamily::Named(name) => tok::Family::Named(intern(name)),
            },
            search_icon: theme.search_icon.clone(),
        }
    }
    /// What stands before the query field while no command's chip does, in a slot as wide as a
    /// symbol's square so the field starts at the same place whatever the icon. Text is centred
    /// in it and may widen it rather than be cut. A symbol the system lacks falls back to the
    /// default symbol, and text stands in only when the system lacks that too.
    pub fn search_icon(&self, icons: Icons) -> El {
        let size = SymbolSize {
            square: FIELD.square * self.scale,
            glyph: FIELD.glyph * self.scale,
        };
        let glyph = match &self.search_icon {
            dupin_core::config::SearchIcon::Symbol(name) => {
                let pixels = (icons.symbol)(name, size, self.text_secondary).or_else(|| {
                    (icons.symbol)(
                        dupin_core::config::DEFAULT_SEARCH_SYMBOL,
                        size,
                        self.text_secondary,
                    )
                });
                match pixels {
                    Some(pixels) => {
                        return el()
                            .key("search-icon")
                            .size(size.square, size.square)
                            .pixels(&pixels);
                    }
                    None => FALLBACK_SEARCH_GLYPH,
                }
            }
            dupin_core::config::SearchIcon::Text(glyph) => glyph,
        };
        row().key("search-icon").min_w(size.square).center().child(
            text(glyph)
                .font(self.font(TextStyle::new(24.0, 400.0).lh(30.0)))
                .color(self.text_secondary),
        )
    }
    pub fn font(&self, mut style: TextStyle) -> TextStyle {
        style.size *= self.scale;
        style.line_height *= self.scale;
        style.family = self.family;
        style
    }
}

/// `tok::Family::Named` holds a `&'static str`: leak each distinct configured name once.
fn intern(name: &str) -> &'static str {
    static NAMES: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());
    let mut names = NAMES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(n) = names.iter().find(|n| **n == name) {
        return n;
    }
    let n: &'static str = Box::leak(name.into());
    names.push(n);
    n
}

pub fn divider(t: &ResolvedTheme) -> El {
    el().h(1.0).w_full().fill(t.separator)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_mode_overrides_resolve_independently() {
        let mut theme = dupin_core::config::Theme::default();
        assert_eq!(ResolvedTheme::new(&theme, false).text, tok::theme(false).text);
        assert_eq!(ResolvedTheme::new(&theme, true).card, tok::theme(true).card);
        theme.light.text = Some("#123456".into());
        assert_ne!(ResolvedTheme::new(&theme, false).text, tok::theme(false).text);
        assert_eq!(ResolvedTheme::new(&theme, true).text, tok::theme(true).text);
        theme.font_size = 18;
        theme.font_family = dupin_core::config::FontFamily::Monospace;
        let font = ResolvedTheme::new(&theme, false).font(TextStyle::new(15.0, 400.0).lh(20.0));
        assert_eq!(font.size, 18.0);
        assert_eq!(font.line_height, 24.0);
        assert_eq!(font.family, tok::Family::SystemMono);
        theme.font_family = dupin_core::config::FontFamily::Named("Menlo".into());
        let font = ResolvedTheme::new(&theme, false).font(TextStyle::new(15.0, 400.0).lh(20.0));
        assert_eq!(font.family, tok::Family::Named("Menlo"));
    }
}
