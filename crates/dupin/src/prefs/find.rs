//! Search across settings pages, without invoking the matched controls.
use std::{ops::Range, sync::OnceLock};

use rune::{El, Key, KeyEvent, TextEdit, TextHighlight, Tx, col, icon, row, text, text_input};
use rune_kit::Kit;
use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;

use super::controls::row_anchor;
use super::{Page, Prefs, permissions};
use crate::icons;

const FIELD: &str = "settings-search";

pub(super) struct Find {
    query: TextEdit,
    selected: usize,
    pub(super) revealed: Option<String>,
}

impl Default for Find {
    fn default() -> Self {
        Self {
            query: TextEdit::new(""),
            selected: 0,
            revealed: None,
        }
    }
}

pub(super) struct ResultRow {
    page: Page,
    title: String,
    target: Destination,
    matched_aliases: Vec<String>,
}

enum Destination {
    Page,
    Row(String),
    Extension(dupin_extension_bridge::PackageId),
}

const SETTINGS: &[(Page, &str, &str)] = &[
    (
        Page::General,
        "Hotkey",
        "shortcut keyboard show dupin launcher ショートカット",
    ),
    (
        Page::General,
        "Selection hotkey",
        "shortcut keyboard search selected text",
    ),
    (Page::General, "Display", "screen monitor active ディスプレイ"),
    (Page::General, "Position", "center top placement 位置"),
    (Page::General, "Rows", "result count number limit 表示件数"),
    (
        Page::General,
        "Input source",
        "keyboard language IME ASCII Roman 日本語 入力",
    ),
    (
        Page::General,
        "Launch at login",
        "startup start automatically 起動",
    ),
    (
        Page::General,
        "Up key",
        "keyboard move up the list navigation previous 上へ",
    ),
    (
        Page::General,
        "Down key",
        "keyboard move down the list navigation next 下へ",
    ),
    (Page::Search, "Calculator", "math units convert 計算 電卓"),
    (
        Page::Search,
        "Currency conversion",
        "exchange rate money 為替 通貨",
    ),
    (Page::Search, "Show recent items", "frequent apps files 履歴"),
    (Page::Search, "Files shown", "Spotlight result limit ファイル"),
    (Page::Search, "Calendar search", "events meetings カレンダー"),
    (
        Page::Search,
        "Clipboard history",
        "copy paste clip クリップボード 履歴",
    ),
    (
        Page::Search,
        "Keep copies for",
        "clipboard history retention duration expiry 保存期間",
    ),
    (
        Page::Search,
        "Clipboard images",
        "screenshots PNG 画像 クリップボード",
    ),
    (
        Page::Search,
        "Clipboard files",
        "Finder locations ファイル クリップボード",
    ),
    (
        Page::Search,
        "Paste snippets",
        "text expansion snippet スニペット",
    ),
    (
        Page::Search,
        "Clipboard exclusions",
        "ignore exclude apps password manager privacy 除外 クリップボード",
    ),
    (
        Page::Extensions,
        "Extensions folder",
        "toggle enable plugins directory 拡張機能 フォルダ",
    ),
    (Page::Keywords, "Dictionary keywords", "dictionary shortcuts 辞書"),
    (Page::Keywords, "Snippet keywords", "snippet shortcuts スニペット"),
    (
        Page::Snippets,
        "Manage snippets",
        "add snippet edit delete templates 定型文",
    ),
    (
        Page::Appearance,
        "Palette",
        "theme color dark light 外観 色 テーマ",
    ),
    (
        Page::Appearance,
        "Font",
        "typeface family text size typography フォント フォントサイズ 書体 文字",
    ),
    (Page::Appearance, "Width", "panel size narrow wide 幅"),
    (
        Page::Appearance,
        "Rows",
        "height density compact comfy spacious 行 高さ",
    ),
    (Page::Appearance, "Corners", "corner radius rounded 角丸"),
    (
        Page::Appearance,
        "Backdrop",
        "background wallpaper animation shader 背景",
    ),
    (Page::Appearance, "Shaders folder", "WGSL directory シェーダー"),
    (
        Page::Updates,
        "Install updates automatically",
        "check for updates version 更新 アップデート",
    ),
];

// These controls are built only while the General page's disclosure is expanded.
const GENERAL_ADVANCED: &[(Page, &str, &str)] = &[
    (
        Page::General,
        "System Command Automation",
        "macOS AppleScript system commands 自動化",
    ),
    (
        Page::General,
        "Configuration",
        "config.toml open file folder 設定ファイル",
    ),
    (
        Page::General,
        "Anonymous usage ping",
        "telemetry analytics privacy 匿名 利用統計",
    ),
    (Page::General, "Relaunch Dupin", "restart reload config 再起動"),
];

// Normalize width, case, and separators; a query such as "ＣＯＲＮＥＲ-radius"
// behaves like "corner radius". Search is local and does not touch the filesystem.
fn folded_chars(value: &str) -> impl Iterator<Item = char> + '_ {
    value
        .nfkc()
        .flat_map(char::to_lowercase)
        .map(|ch| if ch.is_alphanumeric() { ch } else { ' ' })
}

fn normalize(value: &str) -> String {
    folded_chars(value)
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn page_words(page: Page) -> &'static str {
    match page {
        Page::General => "preferences 一般 基本 設定",
        Page::Search => "検索 探す",
        Page::Keywords => "shortcut command trigger add alias キーワード",
        Page::Snippets => "templates text expansion 定型文 スニペット",
        Page::Snapshots => "saved results history 保存 履歴 スナップショット",
        Page::Appearance => "look style 外観 見た目",
        Page::Extensions => "plugin 拡張機能",
        Page::Permissions => "privacy 権限",
        // Status loads when Sync opens. These terms can always reach the pane, even
        // before the current controls can be indexed.
        Page::Sync => "devices vault synchronize turn on off join another Mac folder 同期",
        Page::Updates => "version 更新 アップデート",
    }
}

struct Normalized {
    label: String,
    aliases: String,
    page: String,
}

impl Normalized {
    fn new(page: Page, title: &str, aliases: &str) -> Self {
        Self {
            label: normalize(title),
            aliases: normalize(aliases),
            page: normalize(page.title()),
        }
    }

    fn rank(&self, query: &str, terms: &[&str]) -> Option<(u8, usize)> {
        if self.label == query {
            return Some((0, 0));
        }
        if self.label.starts_with(query) {
            return Some((1, 0));
        }
        let mut total = 0;
        let mut worst = 0;
        for term in terms {
            let score = if self.label.split_whitespace().any(|word| word.starts_with(term)) {
                2
            } else if self.label.contains(term) {
                3
            } else if self.aliases.split_whitespace().any(|word| word.starts_with(term)) {
                4
            } else if self.aliases.contains(term) {
                5
            } else if self.page.contains(term) {
                6
            } else {
                return None;
            };
            worst = worst.max(score);
            total += usize::from(score);
        }
        Some((worst, total))
    }
}

pub(super) fn results(s: &Prefs) -> Vec<ResultRow> {
    static INDEX: OnceLock<Vec<Normalized>> = OnceLock::new();
    let query = normalize(&s.find.query.text);
    if query.is_empty() {
        return Vec::new();
    }
    let terms: Vec<_> = query.split_whitespace().collect();
    let mut found = Vec::new();
    let mut consider = |page: Page, title: &str, words: &str, index: &Normalized, target: Destination| {
        if let Some(score) = index.rank(&query, &terms) {
            let matched_aliases = words
                .split_whitespace()
                .filter(|word| {
                    let normalized = normalize(word);
                    terms
                        .iter()
                        .any(|term| !index.label.contains(term) && normalized.contains(term))
                })
                .take(3)
                .map(str::to_owned)
                .collect();
            found.push((
                score,
                ResultRow {
                    page,
                    title: title.into(),
                    target,
                    matched_aliases,
                },
            ));
        }
    };
    let has_updates = s.updater.available();
    for page in super::sidebar_pages().chain(has_updates.then_some(Page::Updates)) {
        let words = page_words(page);
        consider(
            page,
            page.title(),
            words,
            &Normalized::new(page, page.title(), words),
            Destination::Page,
        );
    }
    let index = INDEX.get_or_init(|| {
        SETTINGS
            .iter()
            .chain(GENERAL_ADVANCED)
            .map(|&(page, title, words)| Normalized::new(page, title, words))
            .collect()
    });
    for (&(page, title, words), index) in SETTINGS.iter().chain(GENERAL_ADVANCED).zip(index) {
        if page != Page::Updates || has_updates {
            consider(page, title, words, index, Destination::Row(row_anchor(title)));
        }
    }
    for &(title, words) in super::sync::searchable_rows(s) {
        consider(
            Page::Sync,
            title,
            words,
            &Normalized::new(Page::Sync, title, words),
            Destination::Row(row_anchor(title)),
        );
    }
    for permission in permissions::used_permissions() {
        use dupin_mac::privacy::Permission::*;
        let words = match permission {
            Accessibility => "permission screen control keyboard アクセシビリティ",
            Bluetooth => "bluetooth devices permission ブルートゥース",
            Calendars => "events permission カレンダー",
            Contacts => "people address book phone email permission 連絡先",
            Pasteboard => "clipboard paste permission クリップボード",
        };
        let title = permission.name();
        consider(
            Page::Permissions,
            title,
            words,
            &Normalized::new(Page::Permissions, title, words),
            Destination::Row(row_anchor(title)),
        );
    }
    if s.access.is_some() {
        for extension in &s.extensions.0 {
            let title = &extension.title;
            let words = super::extensions::search_keywords(s, extension);
            consider(
                Page::Extensions,
                title,
                &words,
                &Normalized::new(Page::Extensions, title, &words),
                Destination::Extension(extension.package.clone()),
            );
        }
    }
    found.sort_by_key(|(score, _)| *score);
    found.into_iter().map(|(_, entry)| entry).collect()
}

fn match_ranges(value: &str, terms: &[&str]) -> Vec<Range<usize>> {
    let mut folded = String::new();
    let mut boundaries = Vec::new();
    for (start, grapheme) in value.grapheme_indices(true) {
        let old_len = folded.len();
        folded.extend(folded_chars(grapheme));
        boundaries.extend((old_len..folded.len()).map(|_| start..start + grapheme.len()));
    }
    let mut ranges: Vec<_> = terms
        .iter()
        .flat_map(|term| {
            folded
                .match_indices(term)
                .map(|(i, hit)| boundaries[i].start..boundaries[i + hit.len() - 1].end)
        })
        .collect();
    ranges.sort_unstable_by_key(|r| r.start);
    let mut merged: Vec<Range<usize>> = Vec::new();
    for r in ranges {
        if let Some(previous) = merged.last_mut()
            && r.start <= previous.end
        {
            previous.end = previous.end.max(r.end);
        } else {
            merged.push(r);
        }
    }
    merged
}

fn marked(value: &str, terms: &[&str], k: &Kit) -> El {
    text(value).text_highlights(
        match_ranges(value, terms)
            .into_iter()
            .map(|range| TextHighlight::new(range, k.alpha(k.c.text_accent, 0.17)).color(k.c.text_accent)),
    )
}

pub(super) fn page_match_count(entries: &[ResultRow], page: Page) -> usize {
    entries.iter().filter(|entry| entry.page == page).count()
}

pub(super) fn selected_page(s: &Prefs, entries: &[ResultRow]) -> Option<Page> {
    entries
        .get(s.find.selected.min(entries.len().saturating_sub(1)))
        .map(|entry| entry.page)
}

impl Prefs {
    fn reveal_search_result(&mut self, entry: &ResultRow, tx: &mut Tx) {
        if let Destination::Extension(id) = &entry.target {
            self.show_extensions(id.clone(), tx);
            self.find.revealed = Some(entry.title.clone());
            return;
        }
        self.show(entry.page);
        if let Destination::Row(target) = &entry.target {
            if entry.page == Page::General
                && GENERAL_ADVANCED.iter().any(|(_, title, _)| *title == entry.title)
            {
                self.advanced = true;
            }
            self.find.revealed = Some(entry.title.clone());
            tx.scroll_center(target);
        } else {
            tx.scroll_to_instant("page-body", 0.0, 0.0);
        }
    }

    pub(super) fn search_shortcut(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        if event.key != Key::Command('f') {
            return false;
        }
        tx.focus(FIELD, true);
        true
    }

    fn clear_settings_search(&mut self, tx: &mut Tx) {
        self.find = Find::default();
        tx.focus(FIELD, false);
    }

    pub(super) fn cancel_search(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        if event.key != Key::Escape || !self.find.active() {
            return false;
        }
        self.clear_settings_search(tx);
        true
    }

    fn search_field_key(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        if self.search_shortcut(event, tx) || self.cancel_search(event, tx) {
            return true;
        }
        match event.key {
            Key::Up | Key::Down | Key::Enter if self.find.active() => {
                let entries = results(self);
                if !entries.is_empty() {
                    let i = self.find.selected.min(entries.len() - 1);
                    match event.key {
                        Key::Enter => self.reveal_search_result(&entries[i], tx),
                        Key::Up | Key::Down => {
                            self.find.selected = if event.key == Key::Up {
                                i.saturating_sub(1)
                            } else {
                                (i + 1).min(entries.len() - 1)
                            };
                            tx.scroll_into_view(result_key(self.find.selected));
                        }
                        _ => unreachable!(),
                    }
                }
            }
            _ => return false,
        }
        true
    }
}

impl Find {
    pub(super) fn active(&self) -> bool {
        !self.query.text.trim().is_empty()
    }
}

pub(super) fn field(s: &Prefs, k: &Kit, entries: &[ResultRow]) -> El {
    let active = if entries.is_empty() {
        String::new()
    } else {
        result_key(s.find.selected.min(entries.len() - 1))
    };
    row()
        .w_full()
        .h(30.0)
        .mb(8.0)
        .px(8.0)
        .gap(6.0)
        .center_y()
        .radius(k.radius.sm)
        .fill(k.c.layer_02)
        .child(icon(&icons::SEARCH, 14.0).color(k.c.icon_muted))
        .child(
            text_input(&s.find.query, k.ty.ui)
                .key(FIELD)
                .role("searchbox")
                .label("Search settings")
                .active_descendant(active)
                .grow(1.0)
                .min_w(0.0)
                .single_line()
                .placeholder("Search settings", k.c.text_muted)
                .color(k.c.text_base)
                .on_edit(|s: &mut Prefs| &mut s.find.query)
                .on_input_change(|s: &mut Prefs, tx| {
                    s.find.selected = 0;
                    s.find.revealed = None;
                    tx.scroll_to_instant("search-body", 0.0, 0.0);
                })
                .on_input_key(Prefs::search_field_key),
        )
        .children((!s.find.query.text.is_empty()).then(|| {
            row()
                .key("clear-settings-search")
                .role("button")
                .label("Clear settings search")
                .focusable(true)
                .focus_ring(2.0, 0.0, k.c.border_focus)
                .w(18.0)
                .h(18.0)
                .center()
                .radius(k.radius.sm)
                .hover(k.c.hover)
                .child(text("×").font(k.ty.ui).color(k.c.text_muted).a11y_hidden())
                .on_press_tx(Prefs::clear_settings_search)
        }))
}

fn result_key(index: usize) -> String {
    format!("settings-result-{index}")
}

pub(super) fn rows(s: &Prefs, k: &Kit, entries: Vec<ResultRow>) -> Vec<El> {
    let query = normalize(&s.find.query.text);
    let terms: Vec<_> = query.split_whitespace().collect();
    if entries.is_empty() {
        return vec![super::controls::note(
            k,
            "No settings found. Try a setting name or a shorter keyword.",
        )];
    }
    let selected = s.find.selected.min(entries.len() - 1);
    let count = entries.len();
    let list = entries.into_iter().enumerate().fold(
        col().key("settings-results").role("listbox").w_full().gap(4.0),
        |list, (i, entry)| {
            let label = format!("{}, {}", entry.title, entry.page.title());
            let aliases = entry.matched_aliases.join(" · ");
            let mut result = row()
                .key(result_key(i))
                .role("option")
                .focus_selected(i == selected)
                .label(label)
                .focusable(true)
                .focus_ring(2.0, 0.0, k.c.border_focus)
                .w_full()
                .h(if aliases.is_empty() { 42.0 } else { 54.0 })
                .px(12.0)
                .gap(10.0)
                .center_y()
                .radius(k.radius.sm)
                .hover(k.c.hover)
                .press(k.c.pressed)
                .child(icon(entry.page.icon(), 15.0).color(if i == selected {
                    k.c.icon_accent
                } else {
                    k.c.icon_muted
                }))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(3.0)
                        .child(
                            marked(&entry.title, &terms, k)
                                .font(k.ty.ui_medium)
                                .color(k.c.text_base)
                                .truncate(),
                        )
                        .children((!aliases.is_empty()).then(|| {
                            marked(&aliases, &terms, k)
                                .font(k.ty.small)
                                .color(k.c.text_muted)
                                .truncate()
                        })),
                )
                .child(
                    marked(entry.page.title(), &terms, k)
                        .font(k.ty.small)
                        .color(k.c.text_muted),
                )
                .on_press_tx(move |s: &mut Prefs, tx| s.reveal_search_result(&entry, tx));
            if i == selected {
                result = result.fill(k.c.layer_02).border(1.0, k.c.border_focus);
            }
            list.child(result)
        },
    );
    vec![
        super::controls::note(
            k,
            &format!(
                "{count} {}  ·  ↑↓ Select  ·  Return Open",
                if count == 1 { "match" } else { "matches" }
            ),
        ),
        list,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, rc::Rc, sync::Arc};

    use dupin_core::Config;
    use rune::{Env, Runtime};

    fn app() -> Runtime<Prefs> {
        app_at(super::super::SIZE)
    }

    fn app_at(size: (f32, f32)) -> Runtime<Prefs> {
        let current = Rc::new(RefCell::new(Config::default()));
        let settings = Arc::new(crate::settings::Service::new(Default::default(), |_| {}));
        let mut runtime = Runtime::new(
            super::super::tests::state(current, settings, false),
            super::super::view,
            size,
            Env::default(),
        );
        runtime.on_key = Some(Prefs::key);
        runtime
    }

    fn click(runtime: &mut Runtime<Prefs>, key: &str) {
        let (x, y) = runtime.find(key).unwrap_or_else(|| panic!("missing {key}"));
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
    }

    fn press(runtime: &mut Runtime<Prefs>, key: Key) {
        runtime.key(KeyEvent {
            key,
            mods: Default::default(),
        });
        runtime.frame(0.0);
    }

    #[test]
    fn ranking_prefers_visible_labels_and_accepts_partial_normalized_words() {
        let q = normalize("ＣＬＩＰ－ｉｍ");
        assert_eq!(q, "clip im");
        let terms: Vec<_> = q.split_whitespace().collect();
        let direct = Normalized::new(Page::Search, "Clipboard images", "screen capture");
        let alias = Normalized::new(Page::Search, "Other setting", "clipboard images");
        assert!(direct.rank(&q, &terms).unwrap() < alias.rank(&q, &terms).unwrap());
        assert!(direct.rank("clipboard audio", &["clipboard", "audio"]).is_none());
        assert_eq!(match_ranges("Clipboard images", &terms), vec![0..4, 10..12]);
        assert_eq!(match_ranges("フォントサイズ", &["フォント"]), vec![0..12]);
        let q = normalize("ﾌｫﾝﾄ");
        assert_eq!(q, "フォント");
        assert_eq!(match_ranges("ﾌｫﾝﾄサイズ", &[&q]), vec![0..12]);
    }

    #[test]
    fn partial_search_marks_sidebar_then_preserves_revealed_setting() {
        let mut runtime = app();
        runtime.frame(0.0);
        click(&mut runtime, FIELD);
        runtime.paste("ＦＯＮ");
        runtime.frame(0.0);
        assert!(runtime.find("page-appearance-matches").is_some());
        assert!(runtime.find("page-general-matches").is_none());
        press(&mut runtime, Key::Enter);
        runtime.frame(1.0);
        assert!(runtime.find("revealed-setting").is_some());
        assert!(runtime.find(&row_anchor("Font")).is_some());
        assert!(runtime.find("page-appearance-matches").is_none());
    }

    #[test]
    fn extensions_folder_is_indexed_under_its_current_page() {
        let mut runtime = app();
        runtime.frame(0.0);
        click(&mut runtime, FIELD);
        runtime.paste("ext fold");
        runtime.frame(0.0);
        assert!(runtime.find("page-extensions-matches").is_some());
        assert!(runtime.find("page-search-matches").is_none());
        // Checking the destination here avoids opening macOS permissions / pasteboard
        // from the headless test process; the control itself is exercised in the page tests.
        runtime.update(|state, _| {
            let hit = results(state)
                .into_iter()
                .next()
                .expect("Extensions folder result");
            assert!(hit.page == Page::Extensions);
            assert!(matches!(hit.target, Destination::Row(key) if key == row_anchor("Extensions folder")));
        });
        runtime.frame(0.0);
    }

    #[test]
    fn catalogue_targets_resolve_to_unique_rendered_rows() {
        let mut runtime = app();
        let mut check = |page, title: &str| {
            runtime.update(|state, _| {
                state.page = page;
                state.advanced = true;
                state.permissions = permissions::used_permissions()
                    .map(|_| dupin_mac::privacy::PermissionStatus::Unavailable)
                    .collect();
            });
            runtime.frame(0.0);
            let key = row_anchor(title);
            let count = runtime
                .elements()
                .iter()
                .filter(|element| {
                    element.key.as_deref().is_some_and(|actual| {
                        actual == key
                            || actual
                                .strip_prefix(&key)
                                .is_some_and(|suffix| suffix.starts_with("#dup"))
                    })
                })
                .count();
            assert_eq!(count, 1, "{title} should have one anchor on {}", page.title());
        };
        for &(page, title, _) in SETTINGS.iter().chain(GENERAL_ADVANCED) {
            check(page, title);
        }
        for permission in permissions::used_permissions() {
            check(Page::Permissions, permission.name());
        }
    }

    #[test]
    fn sync_pane_can_be_found_before_its_worker_state_arrives() {
        let mut runtime = app();
        runtime.frame(0.0);
        click(&mut runtime, FIELD);
        runtime.paste("join another mac");
        runtime.frame(0.0);
        press(&mut runtime, Key::Enter);
        runtime.update(|s, _| assert!(s.page == Page::Sync));
    }

    #[test]
    fn sync_indexes_only_controls_available_in_each_rendered_state() {
        let mut runtime = app();
        for (status, expected, hidden) in [
            (None, None, "Turn On Sync"),
            (
                Some(serde_json::json!({"on": false})),
                Some("Turn On Sync"),
                "Turn Off Sync",
            ),
            (
                Some(serde_json::json!({"on": true})),
                Some("Turn Off Sync"),
                "Turn On Sync",
            ),
            (
                Some(serde_json::json!({"leaving": true})),
                Some("Turning off"),
                "Turn Off Sync",
            ),
        ] {
            let mut titles = Vec::new();
            runtime.update(|s, _| {
                s.page = Page::Sync;
                if let Some(status) = status {
                    s.sync_answered(Ok(status));
                }
                titles.extend(
                    super::super::sync::searchable_rows(s)
                        .iter()
                        .map(|&(title, _)| title),
                );
            });
            runtime.frame(0.0);
            assert!(runtime.find("page-sync").is_some());
            assert!(!titles.contains(&hidden), "{hidden} was indexed");
            if let Some(expected) = expected {
                assert!(titles.contains(&expected), "missing {expected}");
            }
            for title in titles {
                assert!(
                    runtime.find(&row_anchor(title)).is_some(),
                    "missing Sync anchor for {title}"
                );
            }
        }
    }

    #[test]
    fn results_expose_keyboard_selection_in_the_accessibility_tree() {
        let mut runtime = app();
        runtime.frame(0.0);
        click(&mut runtime, FIELD);
        runtime.paste("rows");
        runtime.frame(0.0);
        let selected = |r: &Runtime<Prefs>| {
            let tree = r.accessibility_tree();
            let (_, field) = tree
                .nodes
                .iter()
                .find(|(_, node)| node.label() == Some("Search settings"))
                .expect("search field");
            let (id, node) = tree
                .nodes
                .iter()
                .find(|(_, node)| {
                    node.role() == rune::accesskit::Role::ListBoxOption && node.is_selected() == Some(true)
                })
                .expect("a settings result should be selected");
            assert_eq!(field.active_descendant(), Some(*id));
            node.label().unwrap().to_owned()
        };
        let first = selected(&runtime);
        press(&mut runtime, Key::Down);
        assert_ne!(first, selected(&runtime));
    }

    fn extensions_app(size: (f32, f32)) -> Runtime<Prefs> {
        use crate::extensions::packages::{Kind, Listed};
        use dupin_extension_bridge::{Bridge, Broker, PackageId, Services};

        let mut runtime = app_at(size);
        runtime.update(|s, _| {
            s.reflect_extensions(
                ["Calendar", "Dictionary"]
                    .into_iter()
                    .map(|name| Listed {
                        package: PackageId::new(format!("bundled:{}", name.to_lowercase())).unwrap(),
                        title: name.into(),
                        keyword: None,
                        icon: None,
                        kind: Kind::Bundled,
                        registered: true,
                        main_search: false,
                        built_in: true,
                    })
                    .collect(),
                Vec::new(),
            );
            s.reflect_extension_access(Bridge::new(
                Broker::new(Default::default(), Default::default()),
                None,
                Services::none(),
            ));
            s.show(Page::Extensions);
        });
        runtime.frame(0.0);
        runtime
    }

    #[test]
    fn global_extension_hit_opens_the_extension_and_preserves_local_search() {
        let mut runtime = extensions_app(super::super::SIZE);
        press(&mut runtime, Key::Command('f'));
        assert!(
            runtime
                .elements()
                .iter()
                .any(|e| e.focused && e.key.as_deref() == Some("extension-search"))
        );
        runtime.paste("calendar");
        runtime.frame(0.0);
        assert!(runtime.find("extension-1").is_none());

        click(&mut runtime, FIELD);
        runtime.paste("dictionary");
        runtime.frame(0.0);
        let index = {
            let mut index = None;
            runtime.update(|s, _| {
                index = results(s)
                    .iter()
                    .position(|row| matches!(row.target, Destination::Extension(_)));
            });
            index.unwrap()
        };
        click(&mut runtime, &result_key(index));
        assert!(runtime.find("extension-detail-bundled:dictionary").is_some());
    }

    #[test]
    fn results_scroll_while_extensions_is_the_current_page() {
        let height = super::super::MIN_SIZE.1;
        let mut runtime = extensions_app(super::super::MIN_SIZE);
        click(&mut runtime, FIELD);
        runtime.paste("e");
        runtime.frame(0.0);
        let mut count = 0;
        runtime.update(|s, _| count = results(s).len());
        let last = result_key(count - 1);
        let (_, y) = runtime.find(&last).unwrap();
        assert!(
            y > height,
            "the query should find more results than fit, last at y={y}"
        );
        for _ in 1..count {
            press(&mut runtime, Key::Down);
        }
        runtime.frame(1.0);
        let (_, y) = runtime.find(&last).unwrap();
        assert!(y < height, "the last result was not scrolled into view, y={y}");
    }

    #[test]
    fn search_results_hide_the_page_count() {
        let mut runtime = extensions_app(super::super::SIZE);
        assert!(runtime.find("extension-count").is_some());
        click(&mut runtime, FIELD);
        runtime.paste("e");
        runtime.frame(0.0);
        assert!(runtime.find("search-body").is_some());
        assert!(runtime.find("extension-count").is_none());
    }

    #[test]
    fn escape_reaches_the_page_while_the_search_holds_only_spaces() {
        let mut runtime = extensions_app(super::super::SIZE);
        runtime.update(|s, tx| {
            s.extension_browser.query = TextEdit::new("calendar");
            s.find.query = TextEdit::new("  ");
            tx.focus("page-extensions", false);
        });
        runtime.frame(0.0);
        press(&mut runtime, Key::Escape);
        runtime.update(|s, _| {
            assert!(s.extension_browser.query.text.is_empty());
            assert_eq!(s.find.query.text, "  ");
        });
        runtime.frame(0.0);
    }

    #[test]
    fn rows_can_be_found_on_both_pages() {
        let mut runtime = app();
        runtime.frame(0.0);
        click(&mut runtime, FIELD);
        runtime.paste("rows");
        runtime.frame(0.0);
        assert!(runtime.find("page-general-matches").is_some());
        assert!(runtime.find("page-appearance-matches").is_some());
        click(&mut runtime, FIELD);
        runtime.update(|state, _| state.find.query.text = "general rows".into());
        runtime.frame(0.0);
        press(&mut runtime, Key::Enter);
        runtime.frame(1.0);
        assert!(runtime.find(&row_anchor("Rows")).is_some());
        runtime.update(|state, _| assert!(state.page == Page::General));
    }

    #[test]
    fn snapshots_preserve_local_shortcut_and_sidebar_search() {
        let mut runtime = app();
        runtime.update(|s, tx| {
            s.show(Page::Snapshots);
            tx.focus("page-snapshots", false);
        });
        runtime.frame(0.0);
        press(&mut runtime, Key::Command('f'));
        runtime.frame(0.0);
        assert!(
            runtime
                .elements()
                .into_iter()
                .any(|e| e.focused && e.key.as_deref() == Some("snapshot-search"))
        );
        runtime.paste("local");
        runtime.frame(0.0);
        assert!(runtime.find("search-body").is_none());
        runtime.update(|s, _| assert!(s.find.query.text.is_empty()));

        click(&mut runtime, FIELD);
        runtime.paste("snapsh");
        runtime.frame(0.0);
        assert!(runtime.find("page-snapshots-matches").is_some());
        press(&mut runtime, Key::Enter);
        runtime.frame(0.0);
        assert!(runtime.find("search-body").is_none());
        runtime.update(|s, _| assert!(s.page == Page::Snapshots));
        runtime.frame(0.0);
    }

    #[test]
    fn search_is_available_on_first_launch_without_dismissing_the_welcome() {
        let current = Rc::new(RefCell::new(Config::default()));
        let settings = Arc::new(crate::settings::Service::new(Default::default(), |_| {}));
        let mut runtime = Runtime::new(
            super::super::tests::state(current, settings, true),
            super::super::view,
            super::super::MIN_SIZE,
            Env::default(),
        );
        runtime.on_key = Some(Prefs::key);
        runtime.frame(0.0);
        assert!(runtime.find(FIELD).is_some());
        assert!(runtime.find("search-body").is_none());

        press(&mut runtime, Key::Command('f'));
        runtime.paste("fon");
        runtime.frame(0.0);
        assert!(runtime.find("search-body").is_some());
        assert!(runtime.find("page-appearance-matches").is_some());
        runtime.update(|_, tx| tx.focus("clear-settings-search", false));
        runtime.frame(0.0);
        press(&mut runtime, Key::Escape);
        assert!(runtime.find("search-body").is_none());
        runtime.update(|state, _| assert!(state.welcome.is_some()));
        runtime.frame(0.0);

        press(&mut runtime, Key::Command('f'));
        runtime.paste("fon");
        runtime.frame(0.0);
        press(&mut runtime, Key::Enter);
        runtime.frame(1.0);
        assert!(runtime.find(&row_anchor("Font")).is_some());
        runtime.update(|state, _| assert!(state.welcome.is_none()));
        runtime.frame(0.0);
    }

    #[test]
    fn search_opens_collapsed_advanced_controls_without_changing_values() {
        for (query, title) in [
            ("匿名", "Anonymous usage ping"),
            ("設定ファイル", "Configuration"),
            ("自動化", "System Command Automation"),
            ("再起動", "Relaunch Dupin"),
        ] {
            let mut runtime = app_at(super::super::MIN_SIZE);
            runtime.frame(0.0);
            assert!(runtime.find(&row_anchor(title)).is_none());
            click(&mut runtime, FIELD);
            runtime.paste(query);
            runtime.frame(0.0);
            press(&mut runtime, Key::Enter);
            runtime.frame(1.0);
            let (_, y) = runtime
                .find(&row_anchor(title))
                .expect("Advanced control was not revealed");
            assert!(
                (dupin_settings::TITLE_HEIGHT..(super::super::MIN_SIZE.1 - 8.0)).contains(&y),
                "{title} at y={y}"
            );
            runtime.update(|s, _| {
                assert!(s.advanced);
                assert_eq!(s.config.telemetry, Config::default().telemetry);
            });
            runtime.frame(0.0);
        }
    }

    #[test]
    fn typing_alias_then_enter_reveals_the_matched_row() {
        let mut runtime = app_at(super::super::MIN_SIZE);
        runtime.frame(0.0);
        click(&mut runtime, FIELD);
        runtime.paste("corner radius");
        runtime.frame(0.0);
        assert!(runtime.find("search-body").is_some());
        press(&mut runtime, Key::Enter);
        runtime.frame(1.0);
        assert!(runtime.find("search-body").is_none());
        let (_, y) = runtime.find(&row_anchor("Corners")).unwrap();
        assert!(
            (dupin_settings::TITLE_HEIGHT..(super::super::MIN_SIZE.1 - 8.0)).contains(&y),
            "Corners was not scrolled into view, y={y}"
        );
    }

    #[test]
    fn result_navigation_and_escape_do_not_change_config() {
        let mut runtime = app();
        runtime.frame(0.0);
        click(&mut runtime, FIELD);
        runtime.paste("clipboard");
        runtime.frame(0.0);
        press(&mut runtime, Key::Down);
        press(&mut runtime, Key::Enter);
        runtime.frame(1.0);
        assert!(runtime.find(&row_anchor("Clipboard images")).is_some());
        click(&mut runtime, FIELD);
        runtime.paste("nothing matches this");
        runtime.frame(0.0);
        assert!(runtime.find("settings-result-0").is_none());
        press(&mut runtime, Key::Escape);
        assert!(runtime.find("search-body").is_none());
        runtime.update(|s, _| {
            assert!(s.page == Page::Search);
            assert_eq!(s.config.clipboard.enabled, Config::default().clipboard.enabled);
        });
        runtime.frame(0.0);
    }

    #[test]
    fn clicking_a_japanese_keyword_result_replaces_the_search_with_the_setting() {
        let mut runtime = app();
        runtime.frame(0.0);
        click(&mut runtime, FIELD);
        runtime.paste("フォント");
        runtime.frame(0.0);
        click(&mut runtime, "settings-result-0");
        assert!(runtime.find("search-body").is_none());
        assert!(runtime.find(&row_anchor("Font")).is_some());
    }
}
