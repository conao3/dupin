use std::borrow::Cow;

use serde::Serialize;

use super::MAX_URL_BYTES;

pub const NOTES_END_BYTES: usize = 8 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Provider {
    #[serde(rename = "Google Meet")]
    GoogleMeet,
    Zoom,
    #[serde(rename = "Microsoft Teams")]
    Teams,
    FaceTime,
    Webex,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Meeting {
    pub provider: Provider,
    pub url: String,
}

impl Meeting {
    pub fn of(url: Option<&str>, location: &str) -> Option<Self> {
        url.and_then(|url| Self::parse(url.trim()))
            .or_else(|| Self::in_text(location, false))
    }

    pub fn in_notes(notes: &str) -> Option<Self> {
        if notes.len() <= 2 * NOTES_END_BYTES {
            return Self::in_text(notes, false);
        }
        let head = &notes[..notes.floor_char_boundary(NOTES_END_BYTES)];
        let tail = &notes[notes.ceil_char_boundary(notes.len() - NOTES_END_BYTES)..];
        Self::in_note_ends(head, tail)
    }

    pub fn in_note_ends(head: &str, tail: &str) -> Option<Self> {
        Self::in_text(head, true).or_else(|| Self::in_text(tail, false))
    }

    fn in_text(text: &str, cut: bool) -> Option<Self> {
        let text = decoded(text);
        candidates(&text, cut).find_map(|(_, link)| Self::parse(link))
    }

    pub fn removed_from(text: &str) -> Cow<'_, str> {
        if !text.contains(DOTS) && !text.contains(['%', '&']) {
            return Cow::Borrowed(text);
        }
        let original = text;
        let labelled = markdown_links_removed(original);
        let text = &*labelled;
        let mut out = String::new();
        let mut kept = 0;
        let mut at = 0;
        for word in text.split(|c: char| c.is_whitespace() || "<>\"".contains(c)) {
            if Self::named_in(word) {
                let before = link_start(word)
                    .map(|start| &word[..start])
                    .filter(|before| !before.contains(['.', '/', '?', '=', '&', '%', '#', '@']))
                    .filter(|before| !Self::named_in(before))
                    .unwrap_or("");
                out.push_str(&text[kept..at]);
                out.push_str(before);
                kept = at + word.len();
            }
            at += word.len() + text[at + word.len()..].chars().next().map_or(0, char::len_utf8);
        }
        if kept == 0 {
            return match labelled {
                Cow::Borrowed(_) => Cow::Borrowed(original),
                Cow::Owned(labelled) => Cow::Owned(labelled.split_whitespace().collect::<Vec<_>>().join(" ")),
            };
        }
        out.push_str(&text[kept..]);
        Cow::Owned(out.split_whitespace().collect::<Vec<_>>().join(" "))
    }

    pub fn cut_whole(text: &str, max: usize) -> &str {
        if text.len() <= max {
            return text;
        }
        let kept = &text[..text[..text.floor_char_boundary(max)]
            .rfind(char::is_whitespace)
            .unwrap_or(0)];
        let closes = closing_brackets(kept);
        let mut from = 0;
        let mut words = Words::default();
        while let Some(found) = kept[from..].find('[') {
            let at = from + found;
            match MarkdownLink::at(kept, at, &closes) {
                Read::Link(link) => {
                    from = link.end;
                    words.read(kept, at, link.end);
                }
                _ if closes
                    .get(&at)
                    .is_some_and(|&close| kept.as_bytes().get(close + 1).is_some_and(|&b| b != b'(')) =>
                {
                    from = at + 1;
                }
                _ => {
                    let start = words.start(kept, at);
                    let lead = &kept[start..at];
                    let cut = if is_address(lead) || Meeting::named_in(lead) {
                        start
                    } else {
                        at
                    };
                    return &kept[..cut];
                }
            }
        }
        kept
    }

    pub fn named_in(text: &str) -> bool {
        if !text.contains(DOTS) && !text.contains(['%', '&']) {
            return false;
        }
        let mut text = decoded(text).into_owned();
        for _ in 0..MAX_ESCAPES {
            if names_call_site(&text) {
                return true;
            }
            match percent_decoded(&text) {
                Cow::Owned(unescaped) if unescaped != text => text = unescaped,
                _ => return false,
            }
        }
        names_call_site(&text) || percent_decoded(&text) != text
    }

    pub fn parse(text: &str) -> Option<Self> {
        if text.len() > MAX_URL_BYTES || !text.bytes().all(|b| b.is_ascii_graphic() && b != b'\\') {
            return None;
        }
        let rest = text
            .get(..8)
            .filter(|scheme| scheme.eq_ignore_ascii_case("https://"))
            .map(|_| &text[8..])?;
        let (authority, tail) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
        let host = match authority.split_once(':') {
            Some((host, "443")) => host,
            Some(_) => return None,
            None => authority,
        }
        .to_ascii_lowercase();
        if !is_domain(&host) || !percent_encoded(tail) {
            return None;
        }
        let path_end = tail.find(['?', '#']).unwrap_or(tail.len());
        let (path, after) = tail.split_at(path_end);
        let mut segments: Vec<&str> = path.split('/').skip(1).collect();
        if segments.len() > 1 && segments.last() == Some(&"") {
            segments.pop();
        }
        if segments.iter().any(|segment| is_dot_segment(segment)) {
            return None;
        }
        let fragment = after.split_once('#').map(|(_, fragment)| fragment);
        let query = after
            .strip_prefix('?')
            .map(|query| query.split_once('#').map_or(query, |(query, _)| query));
        let provider = provider(&host, &segments, query, fragment)?;
        Some(Self {
            provider,
            url: format!("https://{host}{tail}"),
        })
    }
}

fn decoded(text: &str) -> Cow<'_, str> {
    if !text.contains('&') {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let reference = rest.as_bytes()[1..rest.len().min(12)]
            .iter()
            .position(|&b| b == b';')
            .and_then(|end| Some((character(&rest[1..1 + end])?, end + 2)));
        match reference {
            Some((ch, len)) => {
                out.push(ch);
                rest = &rest[len..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

fn character(name: &str) -> Option<char> {
    let code = match name {
        "amp" => return Some('&'),
        "lt" => return Some('<'),
        "gt" => return Some('>'),
        "quot" => return Some('"'),
        "apos" => return Some('\''),
        "nbsp" => return Some('\u{a0}'),
        _ => name.strip_prefix('#')?,
    };
    let value = match code.strip_prefix(['x', 'X']) {
        Some(hex) => u32::from_str_radix(hex, 16).ok()?,
        None => code.parse().ok()?,
    };
    char::from_u32(value)
}

fn candidates(text: &str, cut: bool) -> impl Iterator<Item = (usize, &str)> {
    const SCHEME: &[u8] = b"https://";
    let bytes = text.as_bytes();
    let mut from = 0;
    std::iter::from_fn(move || {
        loop {
            let at = from
                + bytes
                    .get(from..)?
                    .windows(SCHEME.len())
                    .position(|window| window.eq_ignore_ascii_case(SCHEME))?;
            let rest = &text[at..];
            let end = rest
                .bytes()
                .position(|b| !b.is_ascii_graphic() || b"<>\"'`{}|\\^[]()".contains(&b));
            from = at + end.unwrap_or(rest.len());
            let Some(end) = end.or((!cut).then_some(rest.len())) else {
                continue;
            };
            let link = &rest[..end];
            let trimmed = link.trim_end_matches(['.', ',', ';', ':', '!', '?', '*']);
            let dots = if trimmed.ends_with('/') {
                link[trimmed.len()..].bytes().take_while(|&b| b == b'.').count()
            } else {
                0
            };
            return Some((at, &link[..trimmed.len() + dots]));
        }
    })
}

fn provider(host: &str, path: &[&str], query: Option<&str>, fragment: Option<&str>) -> Option<Provider> {
    let nonempty = |segment: &&str| !segment.is_empty();
    let (provider, joins) = if host == "meet.google.com" {
        (Provider::GoogleMeet, matches!(path, [code] if is_meet_code(code)))
    } else if within(host, "zoom.us") || within(host, "zoomgov.com") {
        let joins = match path {
            ["j" | "w", id] | ["wc", "join", id] | ["wc", id, "join"] => {
                (9..=11).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit())
            }
            ["my", name] => nonempty(name),
            _ => false,
        };
        (Provider::Zoom, joins)
    } else if host == "teams.microsoft.com" || within(host, "teams.microsoft.us") {
        let joins = match path {
            ["l", "meetup-join", thread, ..] => nonempty(thread),
            ["meet", id] => !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()),
            _ => false,
        };
        (Provider::Teams, joins)
    } else if host == "teams.live.com" {
        (Provider::Teams, matches!(path, ["meet", id] if nonempty(id)))
    } else if host == "facetime.apple.com" {
        (
            Provider::FaceTime,
            matches!(path, ["join"]) && fragment.is_some_and(|f| !f.is_empty()),
        )
    } else if within(host, "webex.com") && host != "www.webex.com" && host != "webex.com" {
        let joins = match path {
            ["meet" | "join", name] => nonempty(name),
            [site, "j.php"] => {
                nonempty(site)
                    && query.is_some_and(|query| {
                        query
                            .split('&')
                            .any(|pair| pair.strip_prefix("MTID=").is_some_and(|id| !id.is_empty()))
                    })
            }
            _ => false,
        };
        (Provider::Webex, joins)
    } else {
        return None;
    };
    joins.then_some(provider)
}

const DOTS: [char; 4] = ['.', '\u{3002}', '\u{ff0e}', '\u{ff61}'];

const MAX_ESCAPES: usize = 4;

fn names_call_site(text: &str) -> bool {
    let mapped: String = text
        .chars()
        .filter_map(|c| match c {
            '\u{ad}' | '\u{200b}'..='\u{200d}' | '\u{2060}' | '\u{feff}' => None,
            '\u{3002}' | '\u{ff61}' => Some('.'),
            '\u{ff01}'..='\u{ff5e}' => char::from_u32(c as u32 - 0xfee0),
            c => Some(c),
        })
        .collect();
    if !mapped.contains('\\') {
        return !call_sites(&mapped).is_empty();
    }
    [mapped.replace('\\', "/"), mapped.replace('\\', "")]
        .iter()
        .any(|text| !call_sites(text).is_empty())
}

fn call_sites(text: &str) -> Vec<usize> {
    let text = text.to_ascii_lowercase();
    let label = |b: u8| b.is_ascii_alphanumeric() || b == b'-';
    CALL_SITES
        .iter()
        .flat_map(|site| {
            let bytes = text.as_bytes();
            text.match_indices(site)
                .filter(|&(at, _)| {
                    let before = at.checked_sub(1).map(|at| bytes[at]);
                    let after = &bytes[at + site.len()..];
                    !before.is_some_and(label)
                        && !after.first().copied().is_some_and(label)
                        && !(after.first() == Some(&b'.') && after.get(1).copied().is_some_and(label))
                })
                .map(|(at, _)| at)
                .collect::<Vec<_>>()
        })
        .collect()
}

fn markdown_links_removed(text: &str) -> Cow<'_, str> {
    let mut out = String::new();
    let mut kept = 0;
    let mut words = Words::default();
    let mut from = 0;
    let closes = closing_brackets(text);
    while let Some(found) = text[from..].find('[') {
        let open = from + found;
        from = open + 1;
        let read = MarkdownLink::at(text, open, &closes);
        if matches!(read, Read::NoLink) {
            continue;
        }
        let word_start = words.start(text, open);
        let lead = &text[word_start..open];
        let in_address = is_address(lead) || Meeting::named_in(lead);
        if let Read::Link(link) = &read {
            words.read(text, open, link.end);
        }
        let link = match read {
            Read::TooLong => {
                out.push_str(&text[kept..if in_address { word_start } else { open }]);
                kept = text.len();
                break;
            }
            Read::Link(link) if in_address && Meeting::named_in(&text[open..link.end]) => {
                out.push_str(&text[kept..word_start]);
                let end = word_end(text, link.end, &closes);
                kept = end;
                words.restart(end);
                from = end;
                continue;
            }
            Read::Link(link) if in_address => {
                from = link.end;
                continue;
            }
            _ if in_address => continue,
            Read::Link(link) => link,
            Read::NoLink => continue,
        };
        let destination = &text[link.destination.clone()];
        if !Meeting::named_in(destination) {
            from = link.end;
            continue;
        }
        let label = &text[link.label.clone()];
        out.push_str(&text[kept..open]);
        if !label.split_whitespace().any(is_address) && !Meeting::named_in(label) {
            out.push_str(label);
        }
        let mut end = link.end;
        while let Some(c) = text[end..].chars().next() {
            if c.is_whitespace() || "<>\"".contains(c) {
                break;
            }
            match (c == '[').then(|| MarkdownLink::at(text, end, &closes)) {
                Some(Read::TooLong) => end = text.len(),
                Some(Read::Link(glued)) => {
                    let label = &text[glued.label.clone()];
                    if !Meeting::named_in(&text[glued.destination.clone()]) {
                        out.push_str(&text[end..glued.end]);
                    } else if !label.split_whitespace().any(is_address) && !Meeting::named_in(label) {
                        out.push_str(label);
                    }
                    end = glued.end;
                }
                Some(Read::NoLink) | None => end += c.len_utf8(),
            }
        }
        kept = end;
        words.restart(end);
        from = end;
    }
    if kept == 0 {
        return Cow::Borrowed(text);
    }
    out.push_str(&text[kept..]);
    Cow::Owned(out)
}

#[derive(Default)]
struct Words {
    after: usize,
    address: Option<(usize, usize)>,
}

impl Words {
    fn start(&self, text: &str, at: usize) -> usize {
        let start = word_start(text, at, self.after);
        match self.address {
            Some((end, from))
                if end <= at
                    && !text[end..at].contains(|c: char| c.is_whitespace() || "<>\"".contains(c)) =>
            {
                start.min(from)
            }
            _ => start,
        }
    }

    fn read(&mut self, text: &str, at: usize, end: usize) {
        let start = self.start(text, at);
        let lead = &text[start..at];
        if is_address(lead) || Meeting::named_in(lead) {
            self.address = Some((end, start));
        } else {
            self.restart(end);
        }
    }

    fn restart(&mut self, at: usize) {
        self.after = at;
        self.address = None;
    }
}

fn word_start(text: &str, at: usize, after: usize) -> usize {
    text[..at]
        .rfind(|c: char| c.is_whitespace() || "<>\"".contains(c))
        .map_or(0, |found| {
            found + text[found..].chars().next().map_or(1, char::len_utf8)
        })
        .max(after)
}

fn word_end(text: &str, mut from: usize, closes: &std::collections::HashMap<usize, usize>) -> usize {
    while let Some(c) = text[from..].chars().next() {
        if c.is_whitespace() || "<>\"".contains(c) {
            break;
        }
        match (c == '[').then(|| MarkdownLink::at(text, from, closes)) {
            Some(Read::Link(link)) => from = link.end,
            Some(Read::TooLong) => return text.len(),
            _ => from += c.len_utf8(),
        }
    }
    from
}

fn closing_brackets(text: &str) -> std::collections::HashMap<usize, usize> {
    let mut closes = std::collections::HashMap::new();
    let mut open = Vec::new();
    let mut escaped = false;
    for (at, b) in text.bytes().enumerate() {
        if !escaped {
            match b {
                b'[' => open.push(at),
                b']' => {
                    if let Some(start) = open.pop() {
                        closes.insert(start, at);
                    }
                }
                _ => {}
            }
        }
        escaped = b == b'\\' && !escaped;
    }
    closes
}

struct MarkdownLink {
    label: std::ops::Range<usize>,
    destination: std::ops::Range<usize>,
    end: usize,
}

impl MarkdownLink {
    fn at(text: &str, open: usize, closes: &std::collections::HashMap<usize, usize>) -> Read {
        let bytes = text.as_bytes();
        let Some(&close) = closes.get(&open) else {
            return Read::NoLink;
        };
        if bytes.get(close + 1) != Some(&b'(') {
            return Read::NoLink;
        }
        let blank = |at: usize| {
            at + text[at..]
                .find(|c: char| c != ' ' && c != '\t')
                .unwrap_or(text.len() - at)
        };
        let window = |from: usize| &text[from..text.floor_char_boundary(from + MAX_URL_BYTES)];
        let unfound = |from: usize| match from + MAX_URL_BYTES < text.len() {
            true => Read::TooLong,
            false => Read::NoLink,
        };
        let mut at = blank(close + 2);
        let destination = if bytes.get(at) == Some(&b'<') {
            let Some(found) = window(at + 1).find(['<', '>', '\n']) else {
                return unfound(at + 1);
            };
            let end = at + 1 + found;
            if bytes[end] != b'>' {
                return Read::NoLink;
            }
            let destination = at + 1..end;
            at = end + 1;
            destination
        } else {
            let start = at;
            let mut depth = 0usize;
            while let Some(c) = text[at..].chars().next() {
                if at - start > MAX_URL_BYTES {
                    return Read::TooLong;
                }
                match c {
                    '\\' => at += 1 + text[at + 1..].chars().next().map_or(0, char::len_utf8),
                    '(' => depth += 1,
                    ')' if depth == 0 => break,
                    ')' => depth -= 1,
                    c if c.is_whitespace() || c.is_control() => break,
                    _ => {}
                }
                if c != '\\' {
                    at += c.len_utf8();
                }
            }
            start..at
        };
        at = blank(at);
        if let Some(quote) = bytes.get(at).copied().filter(|b| b"\"'(".contains(b)) {
            let closer = if quote == b'(' { b')' } else { quote };
            let mut escaped = false;
            let Some(title) = window(at + 1).bytes().position(|b| {
                let ends = b == closer && !escaped;
                escaped = b == b'\\' && !escaped;
                ends
            }) else {
                return unfound(at + 1);
            };
            at += 1 + title + 1;
            at = blank(at);
        }
        match bytes.get(at) == Some(&b')') {
            true => Read::Link(Self {
                label: open + 1..close,
                destination,
                end: at + 1,
            }),
            false => Read::NoLink,
        }
    }
}

enum Read {
    Link(MarkdownLink),
    NoLink,
    TooLong,
}

fn is_address(word: &str) -> bool {
    word.contains("://")
        || word.contains('=')
        || (word.contains('@') && word != "@")
        || (word.contains('/') && word.contains(['?', '.', '%', '#']))
        || (word.contains('.') && word.contains(['?', '%', '#']))
}

fn link_start(word: &str) -> Option<usize> {
    let bytes = word.as_bytes();
    let back = |mut at: usize, part: fn(u8) -> bool| {
        while at > 0 && part(bytes[at - 1]) {
            at -= 1;
        }
        at
    };
    let scheme = word
        .match_indices("://")
        .map(|(at, _)| (back(at, |b| b.is_ascii_alphanumeric() || b"+.-".contains(&b)), at))
        .find(|(start, at)| start < at)
        .map(|(start, _)| start);
    let site = call_sites(word)
        .into_iter()
        .min()
        .map(|at| back(at, |b| b.is_ascii_alphanumeric() || b".-".contains(&b)));
    scheme.into_iter().chain(site).min()
}

const CALL_SITES: [&str; 8] = [
    "meet.google.com",
    "teams.microsoft.com",
    "teams.microsoft.us",
    "teams.live.com",
    "facetime.apple.com",
    "zoom.us",
    "zoomgov.com",
    "webex.com",
];

fn percent_decoded(text: &str) -> Cow<'_, str> {
    if !text.contains('%') {
        return Cow::Borrowed(text);
    }
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let escaped = (bytes[at] == b'%')
            .then(|| bytes.get(at + 1..at + 3))
            .flatten()
            .and_then(|hex| u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok());
        match escaped {
            Some(byte) => {
                out.push(byte);
                at += 3;
            }
            None => {
                out.push(bytes[at]);
                at += 1;
            }
        }
    }
    Cow::Owned(String::from_utf8_lossy(&out).into_owned())
}

fn is_dot_segment(segment: &str) -> bool {
    let decoded = segment.to_ascii_lowercase().replace("%2e", ".");
    decoded == "." || decoded == ".."
}

fn is_meet_code(code: &str) -> bool {
    let parts: Vec<&str> = code.split('-').collect();
    matches!(parts.as_slice(), [a, b, c] if a.len() == 3 && b.len() == 4 && c.len() == 3)
        && parts
            .iter()
            .all(|part| part.bytes().all(|b| b.is_ascii_alphabetic()))
}

fn within(host: &str, domain: &str) -> bool {
    host.strip_suffix(domain)
        .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
}

fn is_domain(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 253
        && host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
}

fn percent_encoded(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.iter().enumerate().all(|(at, &b)| {
        b != b'%'
            || bytes
                .get(at + 1..at + 3)
                .is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit))
    })
}

#[cfg(test)]
mod tests;
