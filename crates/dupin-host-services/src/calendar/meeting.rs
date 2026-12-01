//! The link that joins an event's video call, read on the host from what its calendar holds.
//! The link stays on the host: a guest learns only that the event has a call and whose it is.

use std::borrow::Cow;

use serde::Serialize;

use super::MAX_URL_BYTES;

/// How much of each end of an event's notes is looked through for a link. Google and Outlook
/// add their call's details at the end and Zoom at the start, and notes can run to hundreds of
/// kilobytes, which no keystroke should wait to scan.
pub const NOTES_END_BYTES: usize = 8 * 1024;

/// Whose call a link joins.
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

/// An event's video call, with the link that joins it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Meeting {
    pub provider: Provider,
    /// The canonical `https` link, which never reaches a guest.
    pub url: String,
}

impl Meeting {
    /// The call the event's own URL joins, taken whole, or else the first its location names.
    pub fn of(url: Option<&str>, location: &str) -> Option<Self> {
        url.and_then(|url| Self::parse(url.trim()))
            .or_else(|| Self::in_text(location, false))
    }

    /// The first call the notes name, looked for in their first and last [`NOTES_END_BYTES`].
    pub fn in_notes(notes: &str) -> Option<Self> {
        if notes.len() <= 2 * NOTES_END_BYTES {
            return Self::in_text(notes, false);
        }
        let head = &notes[..notes.floor_char_boundary(NOTES_END_BYTES)];
        let tail = &notes[notes.ceil_char_boundary(notes.len() - NOTES_END_BYTES)..];
        Self::in_note_ends(head, tail)
    }

    /// The first call named in `head`, the start of an event's notes, or else in `tail`, their
    /// end. A link `head` cuts off is passed over, since what is left of it may name another
    /// meeting.
    pub fn in_note_ends(head: &str, tail: &str) -> Option<Self> {
        Self::in_text(head, true).or_else(|| Self::in_text(tail, false))
    }

    /// The first link in free text, such as a location or notes, that joins a call. HTML
    /// character references are decoded first, since Exchange and Google often write notes as
    /// HTML.
    fn in_text(text: &str, cut: bool) -> Option<Self> {
        let text = decoded(text);
        candidates(&text, cut).find_map(|(_, link)| Self::parse(link))
    }

    /// `text` with every link in it that joins a call taken out, for a field a guest reads,
    /// such as an event's title or location: the link carries the meeting's passcode, which
    /// stays on the host.
    pub fn removed_from(text: &str) -> Cow<'_, str> {
        // Every link to a call's site holds a dot, or an escape or a reference that hides one.
        if !text.contains(DOTS) && !text.contains(['%', '&']) {
            return Cow::Borrowed(text);
        }
        let original = text;
        let labelled = markdown_links_removed(original);
        let text = &*labelled;
        let mut out = String::new();
        let mut kept = 0;
        // Words are cut from the text as written, so a character reference can't split a
        // link in two, and the text is kept as written around what goes. A link runs until
        // whitespace or a character it can't hold unescaped; any other punctuation, and any
        // script, may be part of its query. Each word that names a site hosting calls loses
        // everything from where the first link in it starts, so a redirect goes whole, token
        // and all, while a title such as `朝会：https://…` keeps its name. Text before the link
        // stays only when it can't be part of another link, as a redirect without a scheme
        // is: `example.com/r?to=` holds a path. Otherwise, or with no link start found, the
        // whole word goes.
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

    /// The start of `text`, at most `max` bytes, cut where nothing cut off can have changed
    /// what is kept: before the word the cut falls in, and before any Markdown link that the
    /// kept text leaves open, since what was cut off may have named a call's site.
    pub fn cut_whole(text: &str, max: usize) -> &str {
        if text.len() <= max {
            return text;
        }
        let kept = &text[..text[..text.floor_char_boundary(max)]
            .rfind(char::is_whitespace)
            .unwrap_or(0)];
        let closes = closing_brackets(kept);
        // Links read whole are stepped over, so a `[` in one's title can't be taken for one
        // left open.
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
                // A link left open goes, with the address it sits in, if it does.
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

    /// Whether `text` holds a link to a site that hosts calls anywhere, even inside another
    /// link, as a redirect holds its destination, percent-encoded or not. A field a guest reads
    /// that does is left out whole: the link inside may be a meeting's, passcode and all, in a
    /// form [`Meeting::parse`] would not take.
    pub fn named_in(text: &str) -> bool {
        if !text.contains(DOTS) && !text.contains(['%', '&']) {
            return false;
        }
        let mut text = decoded(text).into_owned();
        // A redirect may wrap another, each escaping the link inside once more; past a few
        // layers the field is left out rather than decoded further.
        for _ in 0..MAX_ESCAPES {
            if names_call_site(&text) {
                return true;
            }
            match percent_decoded(&text) {
                Cow::Owned(unescaped) if unescaped != text => text = unescaped,
                _ => return false,
            }
        }
        // Escaped once more than looked through: left out only if there is still more.
        names_call_site(&text) || percent_decoded(&text) != text
    }

    /// `text` as a meeting when it is an `https` link that joins a call, in its canonical
    /// spelling. Anything two parsers could read differently (user info, another port,
    /// backslashes, broken percent-encoding, non-ASCII, a `.` or `..` segment a browser would
    /// resolve away) is refused rather than rewritten.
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
        // A trailing slash names the same page.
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

/// `text` with its HTML character references decoded: the named ones notes use and numeric
/// ones. A `&` that starts none, as in a link's query, stays as written.
fn decoded(text: &str) -> Cow<'_, str> {
    if !text.contains('&') {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        // The semicolon is ASCII, so the name before it ends on a character boundary.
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

/// The character an HTML reference without its `&` and `;` stands for.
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

/// Each `https://` in `text` and what follows it up to a character plain text never carries in
/// a link, without the punctuation a sentence puts after one. With `cut`, `text` was cut off,
/// and a link that runs to its end is passed over.
fn candidates(text: &str, cut: bool) -> impl Iterator<Item = (usize, &str)> {
    const SCHEME: &[u8] = b"https://";
    let bytes = text.as_bytes();
    // The search goes on after each candidate's end, so no stretch of text is scanned twice.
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
            // Dots right after a slash are a path segment, which the link must be judged with.
            let dots = if trimmed.ends_with('/') {
                link[trimmed.len()..].bytes().take_while(|&b| b == b'.').count()
            } else {
                0
            };
            return Some((at, &link[..trimmed.len() + dots]));
        }
    })
}

/// Whose call the path joins on `host`, rather than reaching the provider's other pages.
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
        // A site's own subdomain: www.webex.com and webex.com are Cisco's pages.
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

/// The full stops a host may be written with, which IDNA maps to `.`.
const DOTS: [char; 4] = ['.', '\u{3002}', '\u{ff0e}', '\u{ff61}'];

/// How many times a link is unescaped looking for a call site inside it.
const MAX_ESCAPES: usize = 4;

/// Whether `text` names a site that hosts calls, as the host of a link with any scheme or
/// none, inside another link or not.
fn names_call_site(text: &str) -> bool {
    // A browser reads a host as IDNA maps it: full-width letters and full stops of other
    // scripts as ASCII, with invisible characters left out. A `\` is a `/` to a browser, and
    // escapes the next character in Markdown, so both readings are looked through.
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

/// Where in `text` each site that hosts calls it names starts, by byte.
fn call_sites(text: &str) -> Vec<usize> {
    // Lowercasing ASCII keeps every byte where it was.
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
                    // A subdomain may come before, as `us02web.` does before `zoom.us`, but not
                    // more of a label, as in `notzoom.us`; nor may more of the name follow.
                    !before.is_some_and(label)
                        && !after.first().copied().is_some_and(label)
                        && !(after.first() == Some(&b'.') && after.get(1).copied().is_some_and(label))
                })
                .map(|(at, _)| at)
                .collect::<Vec<_>>()
        })
        .collect()
}

/// `text` with each Markdown link `[label](destination)` whose destination names a site hosting
/// calls replaced by its label, or taken out whole when the label reads as an address, which
/// may carry a redirect's token, or names such a site itself.
fn markdown_links_removed(text: &str) -> Cow<'_, str> {
    let mut out = String::new();
    let mut kept = 0;
    let mut words = Words::default();
    let mut from = 0;
    let closes = closing_brackets(text);
    while let Some(found) = text[from..].find('[') {
        let open = from + found;
        from = open + 1;
        // What the word holds before the `[` must be no address, as a redirect's query is;
        // otherwise the link is part of that address, starts no word, and is left for the word
        // pass to take out whole with it.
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
            // A link too long to read whole may hide anything: it goes, with all after it, and
            // with the address it sits in, if it does.
            Read::TooLong => {
                out.push_str(&text[kept..if in_address { word_start } else { open }]);
                kept = text.len();
                break;
            }
            // A link to a call inside an address goes with the address, and with all glued on.
            // Its label or title naming one counts too, as a link written inside either would.
            Read::Link(link) if in_address && Meeting::named_in(&text[open..link.end]) => {
                out.push_str(&text[kept..word_start]);
                let end = word_end(text, link.end, &closes);
                kept = end;
                words.restart(end);
                from = end;
                continue;
            }
            // A link inside an address is stepped over whole; the address goes in the word pass.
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
        // Text glued on after the `)` may be the rest of the link, as a passcode holding a `)`
        // is, so it goes too, to the end of the word. Only complete links glued on stay: a
        // call's by its label, any other as written.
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

/// Where words start, as links run, for the Markdown links read one after another: a link
/// that starts a word starts the next one afresh after it, and one inside an address carries
/// that address on to whatever is glued after it, however many spaces its label holds.
#[derive(Default)]
struct Words {
    after: usize,
    /// The end of the last link read inside an address, and where that address starts.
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

    /// The link from `at` to `end` was read whole.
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

/// Where the word holding the byte `at` of `text` starts, as a link would run: after
/// whitespace or `<>"`, and no earlier than `after`.
fn word_start(text: &str, at: usize, after: usize) -> usize {
    text[..at]
        .rfind(|c: char| c.is_whitespace() || "<>\"".contains(c))
        .map_or(0, |found| {
            found + text[found..].chars().next().map_or(1, char::len_utf8)
        })
        .max(after)
}

/// Where the word that goes on at the byte `from` of `text` ends: at whitespace or `<>"`,
/// past any complete Markdown link in it, whatever its label holds.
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

/// Where the `]` that closes each `[` of `text` is, by byte, found in one pass: brackets
/// balance, and an escaped one is text.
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

/// An inline Markdown link, `[label](destination "title")`, by where its parts are.
struct MarkdownLink {
    label: std::ops::Range<usize>,
    destination: std::ops::Range<usize>,
    end: usize,
}

impl MarkdownLink {
    /// The link whose `[` is at `open`, when the text there is one, written whole: a label
    /// without brackets, then a destination between `<` and `>`, or one whose parentheses
    /// balance, an optional title and the closing `)`. Anything else is no link.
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
        // A destination or title is read for no longer than a link may be, so a field holding
        // many `[](` can't take time growing with the square of its length; one longer can't be
        // told from a link, and is read as too long.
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

/// What reading a Markdown link at a `[` found.
enum Read {
    Link(MarkdownLink),
    NoLink,
    /// Something longer than a link may be, which can't be told from one.
    TooLong,
}

/// Whether `word` reads as an address, which may carry a token: a link with a scheme, a
/// domain with a path, query or fragment, a path with a query, or anything with `=` or `@`.
fn is_address(word: &str) -> bool {
    word.contains("://")
        || word.contains('=')
        || (word.contains('@') && word != "@")
        || (word.contains('/') && word.contains(['?', '.', '%', '#']))
        || (word.contains('.') && word.contains(['?', '%', '#']))
}

/// Where the link in `word` that names a site hosting calls starts: the scheme of the first
/// link in it, or the domain of the first such site it names without one, whichever is first.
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

/// The hosts of the providers' calls, and the domains whose every subdomain may serve one.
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

/// `text` with its `%XX` escapes decoded, as a browser reads a redirect's destination.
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

/// `.` or `..`, written plainly or percent-encoded, which a browser resolves before it asks for
/// the page.
fn is_dot_segment(segment: &str) -> bool {
    let decoded = segment.to_ascii_lowercase().replace("%2e", ".");
    decoded == "." || decoded == ".."
}

/// A Meet code: three letters, four, then three, joined by hyphens.
fn is_meet_code(code: &str) -> bool {
    let parts: Vec<&str> = code.split('-').collect();
    matches!(parts.as_slice(), [a, b, c] if a.len() == 3 && b.len() == 4 && c.len() == 3)
        && parts
            .iter()
            .all(|part| part.bytes().all(|b| b.is_ascii_alphabetic()))
}

/// `host` is `domain` or one of its subdomains.
fn within(host: &str, domain: &str) -> bool {
    host.strip_suffix(domain)
        .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
}

/// A lowercase DNS name of letters, digits and hyphens, with no empty label.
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

/// Every `%` starts a byte written as two hex digits.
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
