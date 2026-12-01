//! Settings → Appearance over config.toml and the Mac: the page itself is `dupin-settings`'s,
//! which the website's demo draws too.

use dupin_core::Backdrop;
use dupin_core::config::Theme;
use dupin_settings::appearance::{BACKDROP, Host};
use rune::{Color, El, PopupItem, PopupMenu, Tx};

use super::Prefs;
use super::controls::{menu_anchor, tilde};
use crate::shader::EXAMPLES;

const FLOW: &str = "flow";
const OFF: &str = "off";
const EXAMPLE: &str = "example:";
const FILE: &str = "file:";

impl Host for Prefs {
    fn theme(&self) -> &Theme {
        &self.config.theme
    }

    fn set_theme(&mut self, change: impl FnOnce(&mut Theme)) {
        self.set(|c| change(&mut c.theme));
    }

    fn locked(&self, key: &str) -> bool {
        Prefs::locked(self, key)
    }

    fn lock_note(&self, locked: bool) -> Option<&'static str> {
        Prefs::lock_note(self, locked)
    }

    fn active_radius(&self) -> u16 {
        self.active_radius
    }

    fn preview_dark(&self) -> Option<bool> {
        self.preview_dark
    }

    fn set_preview_dark(&mut self, dark: Option<bool>) {
        self.preview_dark = dark;
    }

    fn preview(&self, theme: &Theme, dark: bool, avail_w: f32) -> El {
        crate::view::theme_preview(theme, dark, avail_w)
    }

    fn swatch(&self, palette: &Theme) -> (Color, Color) {
        let palette = crate::view::ResolvedTheme::new(palette, false);
        (palette.card, palette.accent)
    }

    fn font_families(&self) -> Vec<String> {
        dupin_mac::font::installed_families()
    }

    fn backdrop_title(&self) -> String {
        backdrop_title(&self.config.backdrop)
    }

    fn pick_backdrop(&mut self, tx: &mut Tx) {
        pick_backdrop(self, tx);
    }

    fn shaders_folder(&self) -> String {
        tilde(&crate::shader::shaders_dir().display().to_string())
    }

    fn open_shaders_folder(&self) -> Option<fn()> {
        Some(open_shaders_folder)
    }
}

/// The backdrop menu: the built-in shader, none, an example (copied beside config.toml to
/// be edited), a file in the shaders folder or a shader an installed package contributes. A
/// file elsewhere, or a package's shader no longer installed, that config.toml names shows
/// checked with them.
fn pick_backdrop(s: &mut Prefs, tx: &mut Tx) {
    let current = &s.config.backdrop;
    let id = |b: &Backdrop| match b {
        Backdrop::Flow => FLOW.to_owned(),
        Backdrop::Off => OFF.to_owned(),
        Backdrop::File(path) => match example_of(path) {
            Some(name) => format!("{EXAMPLE}{name}"),
            None => format!("{FILE}{path}"),
        },
        Backdrop::Package { .. } => String::from(b.clone()),
    };
    let selected = id(current);
    let titled = |b: Backdrop, title: String| {
        let id = id(&b);
        PopupItem::new(id.clone(), title).checked(id == selected)
    };
    let item = |b: Backdrop| {
        let title = backdrop_title(&b);
        titled(b, title)
    };
    let mut files = crate::shader::user_shaders();
    if let Backdrop::File(path) = current
        && example_of(path).is_none()
        && !files.contains(path)
    {
        files.push(path.clone());
    }
    let mut menu = PopupMenu::new()
        .item(item(Backdrop::Flow))
        .item(item(Backdrop::Off))
        .separator()
        .items(
            EXAMPLES
                .iter()
                .map(|(name, _, _)| item(Backdrop::File(crate::shader::example_pick(name)))),
        );
    if !files.is_empty() {
        menu = menu
            .separator()
            .items(files.into_iter().map(|f| item(Backdrop::File(f))));
    }
    let mut packages = crate::shader::package_picks();
    if let Backdrop::Package { .. } = current
        && !packages.iter().any(|(pick, _)| pick == current)
    {
        packages.push((current.clone(), backdrop_title(current)));
    }
    if !packages.is_empty() {
        menu = menu
            .separator()
            .items(packages.into_iter().map(|(pick, title)| titled(pick, title)));
    }
    tx.popup_menu(
        menu.selected(selected),
        menu_anchor(BACKDROP),
        |s: &mut Prefs, picked, _| {
            let Some(picked) = picked else { return };
            let next = if picked == FLOW {
                Backdrop::Flow
            } else if picked == OFF {
                Backdrop::Off
            } else if let Some(name) = picked.strip_prefix(EXAMPLE) {
                match crate::shader::install_example(name) {
                    Ok(next) => next,
                    Err(e) => return crate::log::warn(&format!("couldn't copy the {name} shader: {e}")),
                }
            } else if let Some(path) = picked.strip_prefix(FILE) {
                Backdrop::File(path.to_owned())
            } else if let pick @ Backdrop::Package { .. } = Backdrop::from(picked.to_owned()) {
                pick
            } else {
                return;
            };
            s.set(|c| c.backdrop = next);
        },
    );
}

fn open_shaders_folder() {
    std::thread::spawn(|| {
        let dir = crate::shader::shaders_dir();
        if let Err(e) = std::fs::create_dir_all(&dir) {
            crate::log::warn(&format!("couldn't create {}: {e}", dir.display()));
            return;
        }
        _ = dupin_mac::workspace::open(&dir);
    });
}

/// The example a `backdrop` path is Settings' copy of.
fn example_of(path: &str) -> Option<&'static str> {
    EXAMPLES
        .iter()
        .map(|(name, _, _)| *name)
        .find(|name| crate::shader::example_pick(name) == path)
}

fn backdrop_title(backdrop: &Backdrop) -> String {
    match backdrop {
        Backdrop::Flow => "Flow".to_owned(),
        Backdrop::Off => "Off".to_owned(),
        Backdrop::File(path) => match example_of(path) {
            Some(name) => EXAMPLES
                .iter()
                .find(|(n, _, _)| *n == name)
                .map(|(_, t, _)| (*t).to_owned())
                .unwrap_or_default(),
            None => {
                let name = path.rsplit('/').next().unwrap_or(path);
                name.trim_suffix(".wgsl").to_owned()
            }
        },
        Backdrop::Package { package, shader } => {
            crate::shader::package_title(package, shader).unwrap_or_else(|| format!("{shader} ({package})"))
        }
    }
}
