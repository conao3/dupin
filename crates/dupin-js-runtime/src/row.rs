use dupin_plugin_protocol::{MAX_URL_BYTES, is_web_url};
use serde::{Deserialize, Serialize};

use crate::web_search::WebSearch;

pub(crate) const MAX_TITLE_BYTES: usize = 512;
pub(crate) const MAX_SUBTITLE_BYTES: usize = 2048;
pub(crate) const MAX_ID_BYTES: usize = 128;
pub(crate) const MAX_TEXT_BYTES: usize = 16 * 1024;
pub(crate) const MAX_ACTION_TEXT_BYTES: usize = 64 * 1024;
pub(crate) const MAX_KEYWORDS: usize = 16;
pub(crate) const MAX_KEYWORD_BYTES: usize = 64;
pub(crate) const MAX_MATCH_TEXT_BYTES: usize = 64 * 1024;
pub(crate) const MAX_FILE_BYTES: usize = 4096;
pub(crate) const MAX_TIME_MS: u64 = 8_640_000_000_000_000;
pub(crate) const MAX_SECTION_BYTES: usize = 128;
pub(crate) const MAX_ICON_BYTES: usize = 256;
pub(crate) const MAX_IMAGE_HANDLE_BYTES: usize = 128;
const ICON_EXTENSIONS: [&str; 6] = ["png", "jpg", "jpeg", "svg", "pdf", "icns"];
pub(crate) const MAX_MARKDOWN_BYTES: usize = 32 * 1024;
pub(crate) const MAX_METADATA: usize = 12;
pub(crate) const MAX_LABEL_BYTES: usize = 64;
pub(crate) const MAX_METADATA_TEXT_BYTES: usize = 512;
pub(crate) const MAX_ACTIONS: usize = 8;
pub(crate) const MAX_ACTION_TITLE_BYTES: usize = 512;
pub(crate) const MAX_HANDLER_BYTES: usize = 64;
const MAX_DATA_BYTES: usize = 4096;
const MAX_DATA_DEPTH: usize = 16;
const MAX_STATE_BYTES: usize = 16 * 1024;
pub(crate) const MAX_ACCESSORIES: usize = 3;
pub(crate) const MAX_ACCESSORY_BYTES: usize = 64;

pub const MAX_PAGE_ROWS: usize = 500;
pub const MAX_PAGE_BYTES: usize = 1024 * 1024;
pub(crate) const MAX_CURSOR_BYTES: usize = 256;
pub(crate) const MAX_TTL_SECONDS: u32 = 24 * 60 * 60;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub subtitle: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keywords: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub match_text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<RowImage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<RowDetail>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<RowAction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub web_search: Option<WebSearch>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub accessories: Vec<Accessory>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Accessory {
    Text(String),
    Tag(String),
    Freshness(u64),
    State(RowState),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RowState {
    Offline,
    Stale,
}

impl RowState {
    pub(crate) fn named(name: &str) -> Option<Self> {
        match name {
            "offline" => Some(Self::Offline),
            "stale" => Some(Self::Stale),
            _ => None,
        }
    }
}

impl Accessory {
    fn text(&self) -> &str {
        match self {
            Accessory::Text(text) | Accessory::Tag(text) => text,
            Accessory::Freshness(_) | Accessory::State(_) => "",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RowDetail {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<RowImage>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub markdown: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub metadata: Vec<Metadata>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RowImage {
    Blob(String),
    File(CopiedFileImage),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CopiedFileImage {
    pub path: String,
    pub handle: String,
}

impl RowImage {
    fn text_bytes(&self) -> usize {
        match self {
            RowImage::Blob(handle) => handle.len(),
            RowImage::File(file) => file.path.len() + file.handle.len(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Metadata {
    pub label: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RowAction {
    pub title: String,
    pub effect: RowEffect,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub template: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub alternate: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub needs_file: bool,
}

impl RowAction {
    pub fn new(title: impl Into<String>, effect: RowEffect) -> Self {
        Self {
            title: title.into(),
            effect,
            template: false,
            alternate: false,
            confirm: None,
            needs_file: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RowEffect {
    Copy {
        text: String,
    },
    Paste {
        text: String,
    },
    OpenUrl {
        url: String,
    },
    Reveal {
        path: String,
    },
    Run {
        handler: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        data: Option<serde_json::Value>,
    },
    Push {
        view: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        state: Option<serde_json::Value>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CataloguePage {
    pub change: PageChange,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ttl: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub more: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PageChange {
    Reset {
        rows: Vec<Row>,
    },
    Update {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        prepend: Vec<Row>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        append: Vec<Row>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        replace: Vec<Row>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        remove: Vec<String>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    Load,
    More,
    Expired,
    Invalidated,
}

impl Reason {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Reason::Load => "load",
            Reason::More => "more",
            Reason::Expired => "expired",
            Reason::Invalidated => "invalidated",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Search,
    Items,
}

impl Row {
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            subtitle: String::new(),
            aliases: Vec::new(),
            keywords: Vec::new(),
            match_text: None,
            time: None,
            file: None,
            icon: None,
            image: None,
            section: None,
            detail: None,
            actions: Vec::new(),
            web_search: None,
            accessories: Vec::new(),
            answer: None,
        }
    }

    pub fn validate(&self, source: Source) -> Result<(), String> {
        let line = |name: &str, value: &str, cap: usize| -> Result<(), String> {
            if value.is_empty() || value.len() > cap || value.chars().any(char::is_control) {
                Err(format!("`{name}` must be one line of 1 to {cap} bytes"))
            } else {
                Ok(())
            }
        };
        line("id", &self.id, MAX_ID_BYTES)?;
        line("title", &self.title, MAX_TITLE_BYTES)?;
        if self.subtitle.len() > MAX_SUBTITLE_BYTES {
            return Err("`subtitle` is too long".into());
        }
        if source == Source::Search
            && (!self.aliases.is_empty()
                || !self.keywords.is_empty()
                || self.match_text.is_some()
                || self.time.is_some()
                || self.file.is_some())
        {
            return Err("`aliases`, `keywords`, `matchText`, `time` and `file` belong to items()".into());
        }
        if self
            .match_text
            .as_ref()
            .is_some_and(|text| text.is_empty() || text.len() > MAX_MATCH_TEXT_BYTES)
        {
            return Err("`matchText` must be 1 byte to 64 KiB".into());
        }
        if self.time.is_some_and(|time| time > MAX_TIME_MS) {
            return Err("`time` is out of range".into());
        }
        if let Some(file) = &self.file {
            check_file(file)?;
        }
        if let Some(web_search) = &self.web_search {
            if source == Source::Search {
                return Err("`webSearch` belongs to items()".into());
            }
            web_search.validate()?;
            if !self.actions.is_empty() {
                return Err("a web search opens its own URL, so it has no `url`, `text` or `actions`".into());
            }
        }
        if self.keywords.len() > MAX_KEYWORDS || self.aliases.len() > MAX_KEYWORDS {
            return Err("too many `aliases` or `keywords`".into());
        }
        for keyword in self.aliases.iter().chain(&self.keywords) {
            line("keywords", keyword, MAX_KEYWORD_BYTES)?;
        }
        if let Some(icon) = &self.icon {
            check_icon(icon)?;
        }
        if let Some(image) = &self.image {
            check_image(image).map_err(|message| format!("`image` {message}"))?;
        }
        if let Some(section) = &self.section {
            line("section", section, MAX_SECTION_BYTES)?;
        }
        if let Some(detail) = &self.detail {
            detail.validate()?;
        }
        if self.accessories.len() > MAX_ACCESSORIES {
            return Err("too many `accessories`".into());
        }
        for accessory in &self.accessories {
            match accessory {
                Accessory::Text(text) | Accessory::Tag(text) => {
                    line("accessories", text, MAX_ACCESSORY_BYTES)?;
                }
                Accessory::Freshness(time) if *time > MAX_TIME_MS => {
                    return Err("an accessory's `freshness` is out of range".into());
                }
                Accessory::Freshness(_) | Accessory::State(_) => {}
            }
        }
        if let Some(answer) = &self.answer {
            if source == Source::Items {
                return Err("`answer` belongs to search() and views".into());
            }
            let lines = || {
                let (first, second) = match answer.split_once('\n') {
                    Some((first, second)) => (first, Some(second)),
                    None => (answer.as_str(), None),
                };
                line("answer", first, MAX_TITLE_BYTES)?;
                second.map_or(Ok(()), |second| line("answer", second, MAX_TITLE_BYTES))
            };
            if answer.len() > MAX_TITLE_BYTES || lines().is_err() {
                return Err(format!(
                    "`answer` must be one or two lines of 1 to {MAX_TITLE_BYTES} bytes in all"
                ));
            }
        }
        validate_actions(&self.actions, source)
    }

    pub fn text_bytes(&self) -> usize {
        let detail = self.detail.as_ref().map_or(0, RowDetail::text_bytes);
        let actions = actions_text_bytes(&self.actions);
        self.id.len()
            + self
                .accessories
                .iter()
                .map(|accessory| accessory.text().len())
                .sum::<usize>()
            + self.answer.as_ref().map_or(0, String::len)
            + self.title.len()
            + self.subtitle.len()
            + self.aliases.iter().map(String::len).sum::<usize>()
            + self.keywords.iter().map(String::len).sum::<usize>()
            + self.match_text.as_ref().map_or(0, String::len)
            + self.file.as_ref().map_or(0, String::len)
            + self.icon.as_ref().map_or(0, String::len)
            + self.image.as_ref().map_or(0, RowImage::text_bytes)
            + self.section.as_ref().map_or(0, String::len)
            + self.web_search.as_ref().map_or(0, WebSearch::text_bytes)
            + detail
            + actions
    }
}

impl RowDetail {
    pub(crate) fn text_bytes(&self) -> usize {
        self.image.as_ref().map_or(0, RowImage::text_bytes)
            + self.markdown.len()
            + self
                .metadata
                .iter()
                .map(|entry| entry.label.len() + entry.text.len())
                .sum::<usize>()
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        if let Some(image) = &self.image {
            check_image(image).map_err(|message| format!("`detail.image` {message}"))?;
        }
        if self.markdown.len() > MAX_MARKDOWN_BYTES {
            return Err("`detail.markdown` is too long".into());
        }
        if self.metadata.len() > MAX_METADATA {
            return Err("too many `detail.metadata` entries".into());
        }
        for entry in &self.metadata {
            line("detail.metadata.label", &entry.label, MAX_LABEL_BYTES)?;
            line("detail.metadata.text", &entry.text, MAX_METADATA_TEXT_BYTES)?;
        }
        Ok(())
    }
}

pub(crate) fn actions_text_bytes(actions: &[RowAction]) -> usize {
    actions
        .iter()
        .map(|action| {
            action.title.len()
                + action.confirm.as_ref().map_or(0, String::len)
                + match &action.effect {
                    RowEffect::Copy { text } | RowEffect::Paste { text } => text.len(),
                    RowEffect::OpenUrl { url } => url.len(),
                    RowEffect::Reveal { path } => path.len(),
                    RowEffect::Run { handler, data } => {
                        handler.len() + data.as_ref().map_or(0, |data| data.to_string().len())
                    }
                    RowEffect::Push { view, state } => {
                        view.len() + state.as_ref().map_or(0, |state| state.to_string().len())
                    }
                }
        })
        .sum()
}

impl CataloguePage {
    pub fn validate(&self) -> Result<(), String> {
        let (rows, removed): (Vec<&Row>, &[String]) = match &self.change {
            PageChange::Reset { rows } => (rows.iter().collect(), &[]),
            PageChange::Update {
                prepend,
                append,
                replace,
                remove,
            } => (prepend.iter().chain(append).chain(replace).collect(), remove),
        };
        if rows.len() > MAX_PAGE_ROWS || removed.len() > MAX_PAGE_ROWS {
            return Err(format!("more than {MAX_PAGE_ROWS} items in one answer"));
        }
        for row in &rows {
            row.validate(Source::Items)?;
        }
        for id in removed {
            if id.is_empty() || id.len() > MAX_ID_BYTES || id.chars().any(char::is_control) {
                return Err("an id in `remove` isn't one".into());
            }
        }
        let bytes: usize = rows.iter().map(|row| row.text_bytes()).sum::<usize>()
            + removed.iter().map(String::len).sum::<usize>();
        if bytes > MAX_PAGE_BYTES {
            return Err("more text than one answer may carry".into());
        }
        if self
            .cursor
            .as_ref()
            .is_some_and(|cursor| cursor.len() > MAX_CURSOR_BYTES)
        {
            return Err("`cursor` is too long".into());
        }
        if self.ttl.is_some_and(|ttl| ttl == 0 || ttl > MAX_TTL_SECONDS) {
            return Err("`ttl` is out of range".into());
        }
        Ok(())
    }
}

fn line(name: &str, value: &str, cap: usize) -> Result<(), String> {
    if value.is_empty() || value.len() > cap || value.chars().any(char::is_control) {
        Err(format!("`{name}` must be one line of 1 to {cap} bytes"))
    } else {
        Ok(())
    }
}

pub(crate) fn validate_actions(actions: &[RowAction], source: Source) -> Result<(), String> {
    if actions.len() > MAX_ACTIONS {
        return Err("too many `actions`".into());
    }
    if actions.iter().filter(|action| action.alternate).count() > 1 {
        return Err("more than one `alternate` action".into());
    }
    for action in actions {
        line("actions.title", &action.title, MAX_ACTION_TITLE_BYTES)?;
        if action.template && !matches!(action.effect, RowEffect::Copy { .. } | RowEffect::Paste { .. }) {
            return Err("only a copy or paste action can be a template".into());
        }
        if (action.confirm.is_some() || action.needs_file) && !matches!(action.effect, RowEffect::Run { .. })
        {
            return Err("only a `run` action asks to `confirm` or `needsFile`".into());
        }
        if let Some(confirm) = &action.confirm {
            line("actions.confirm", confirm, MAX_ACTION_TITLE_BYTES)?;
        }
        match &action.effect {
            RowEffect::Copy { text } if text.is_empty() || text.len() > MAX_ACTION_TEXT_BYTES => {
                return Err("a copy action's text must be 1 byte to 64 KiB".into());
            }
            RowEffect::Paste { text } if text.is_empty() || text.len() > MAX_ACTION_TEXT_BYTES => {
                return Err("a paste action's text must be 1 byte to 64 KiB".into());
            }
            RowEffect::OpenUrl { url } if !is_openable(url, source) => {
                return Err(match source {
                    Source::Items => "a catalogue's open action needs an http, https or dict URL",
                    Source::Search => {
                        "an open action needs an http, https or dict URL, or a calendar event's or contact's link"
                    }
                }
                .into());
            }
            RowEffect::Run { handler, data } => {
                check_handler(handler)?;
                if let Some(data) = data {
                    check_data(data)?;
                }
            }
            RowEffect::Push { view, state } => {
                check_name(view, "push.view")?;
                if let Some(state) = state {
                    check_state(state)?;
                }
            }
            RowEffect::Reveal { path } => check_file(path)?,
            RowEffect::Copy { .. } | RowEffect::Paste { .. } | RowEffect::OpenUrl { .. } => {}
        }
    }
    Ok(())
}

pub fn image_path(icon: &str) -> Option<&str> {
    (!icon.starts_with(dupin_plugin_protocol::symbol::SYMBOL_PREFIX) && check_icon(icon).is_ok())
        .then_some(icon)
}

pub fn check_icon(icon: &str) -> Result<(), String> {
    use dupin_plugin_protocol::symbol::{MAX_SYMBOL_NAME, SYMBOL_PREFIX, is_symbol_name};
    if let Some(name) = icon.strip_prefix(SYMBOL_PREFIX) {
        return if is_symbol_name(name) {
            Ok(())
        } else {
            Err(format!(
                "`icon` must name an SF Symbol after `{SYMBOL_PREFIX}`: 1 to {MAX_SYMBOL_NAME} ASCII letters, digits and dots, such as `{SYMBOL_PREFIX}moon.fill`"
            ))
        };
    }
    let invalid = || {
        Err(format!(
            "`icon` must be a path inside the package to a {} file, or `{SYMBOL_PREFIX}` and an SF Symbol's name",
            ICON_EXTENSIONS.join(", ")
        ))
    };
    if icon.is_empty()
        || icon.len() > MAX_ICON_BYTES
        || icon.starts_with('/')
        || icon.contains('\\')
        || icon.chars().any(char::is_control)
        || icon
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return invalid();
    }
    let extension = icon
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase());
    if !extension.is_some_and(|extension| ICON_EXTENSIONS.contains(&extension.as_str())) {
        return invalid();
    }
    Ok(())
}

pub(crate) fn check_image(image: &RowImage) -> Result<(), String> {
    let handle = |handle: &str| {
        if handle.is_empty()
            || handle.len() > MAX_IMAGE_HANDLE_BYTES
            || !handle.bytes().all(|byte| byte.is_ascii_graphic())
        {
            Err(format!(
                "must be a handle of 1 to {MAX_IMAGE_HANDLE_BYTES} printable ASCII characters"
            ))
        } else {
            Ok(())
        }
    };
    match image {
        RowImage::Blob(blob) => handle(blob),
        RowImage::File(file) => {
            check_file(&file.path).map_err(|_| {
                format!("must name its file by an absolute path of at most {MAX_FILE_BYTES} bytes")
            })?;
            handle(&file.handle)
        }
    }
}

pub(crate) fn check_file(file: &str) -> Result<(), String> {
    if !file.starts_with('/') || file.len() > MAX_FILE_BYTES || file.chars().any(char::is_control) {
        return Err(format!(
            "`file` must be an absolute path of at most {MAX_FILE_BYTES} bytes"
        ));
    }
    Ok(())
}

pub(crate) fn is_openable(url: &str, source: Source) -> bool {
    if url.len() > MAX_URL_BYTES {
        return false;
    }
    is_web_url(url)
        || is_dictionary_url(url)
        || (source == Source::Search
            && (is_calendar_link(url) || is_reminder_link(url) || is_contact_link(url) || is_held_link(url)))
}

pub fn held_link(number: u64) -> String {
    format!("{HELD_LINK}{number}")
}

pub fn is_held_link(url: &str) -> bool {
    url.strip_prefix(HELD_LINK).is_some_and(|number| {
        (1..=20).contains(&number.len())
            && number.bytes().all(|byte| byte.is_ascii_digit())
            && !number.starts_with('0')
    })
}

const HELD_LINK: &str = "held://";

pub fn is_dictionary_url(url: &str) -> bool {
    url.len() <= MAX_URL_BYTES
        && url.strip_prefix("dict://").is_some_and(|word| !word.is_empty())
        && !url.chars().any(|c| c.is_control() || c.is_whitespace())
}

fn is_calendar_link(url: &str) -> bool {
    url.strip_circumfix(CALENDAR_LINK, CALENDAR_LINK_QUERY)
        .is_some_and(|event| {
            !event.is_empty()
                && event
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"%-._~/".contains(&byte))
        })
}

fn is_contact_link(url: &str) -> bool {
    let all = |text: &str, allowed: fn(u8) -> bool| !text.is_empty() && text.bytes().all(allowed);
    let dialled = |number: &str| {
        all(number.strip_prefix('+').unwrap_or(number), |byte| {
            byte.is_ascii_digit()
        })
    };
    if let Some(id) = url.strip_prefix("addressbook://") {
        all(id, |byte| byte.is_ascii_alphanumeric() || b"-_.:".contains(&byte))
    } else if let Some(address) = url.strip_prefix("mailto:") {
        address.contains('@')
            && all(address, |byte| {
                byte.is_ascii_alphanumeric() || b"@.-_+%".contains(&byte)
            })
    } else if let Some(number) = url.strip_prefix("tel:").or_else(|| url.strip_prefix("facetime:")) {
        dialled(number)
    } else {
        false
    }
}

fn is_reminder_link(url: &str) -> bool {
    url.strip_prefix(REMINDER_LINK).is_some_and(|reminder| {
        !reminder.is_empty()
            && reminder
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"%-._~".contains(&byte))
    })
}

const CALENDAR_LINK: &str = "ical://ekevent/";
const CALENDAR_LINK_QUERY: &str = "?method=show&options=more";
const REMINDER_LINK: &str = "x-apple-reminderkit://REMCDReminder/";

pub(crate) fn check_handler(handler: &str) -> Result<(), String> {
    check_name(handler, "run")
}

pub(crate) fn check_name(name: &str, field: &str) -> Result<(), String> {
    let valid = !name.is_empty()
        && name.len() <= MAX_HANDLER_BYTES
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$');
    if valid {
        Ok(())
    } else {
        let what = if field == "run" {
            "an action handler"
        } else {
            "a view"
        };
        Err(format!(
            "`{field}` must name {what}: up to {MAX_HANDLER_BYTES} letters, digits, `_` or `$`"
        ))
    }
}

fn depth(value: &serde_json::Value) -> usize {
    match value {
        serde_json::Value::Array(values) => 1 + values.iter().map(depth).max().unwrap_or(0),
        serde_json::Value::Object(values) => 1 + values.values().map(depth).max().unwrap_or(0),
        _ => 0,
    }
}

pub(crate) fn check_data(data: &serde_json::Value) -> Result<(), String> {
    check_json(data, "data", MAX_DATA_BYTES)
}

pub(crate) fn check_state(state: &serde_json::Value) -> Result<(), String> {
    check_json(state, "state", MAX_STATE_BYTES)
}

fn check_json(value: &serde_json::Value, name: &str, max: usize) -> Result<(), String> {
    if value.to_string().len() > max {
        return Err(format!("`{name}` is more than {} KiB of JSON", max / 1024));
    }
    if depth(value) > MAX_DATA_DEPTH {
        return Err(format!("`{name}` nests more than {MAX_DATA_DEPTH} levels deep"));
    }
    Ok(())
}
