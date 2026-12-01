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
        let decoded = decoded(text);
        let mut out = String::new();
        let mut kept = 0;
        // A link runs until whitespace or a character it can't hold unescaped; any other
        // punctuation may be part of its query. Each word that names a site hosting calls loses
        // the link at its end, the run of ASCII a link is written in, so a title such as
        // `朝会：https://…` keeps its name; if what is left still names one, or the link doesn't,
        // the whole word goes.
        let mut at = 0;
        for word in decoded.split(|c: char| c.is_whitespace() || "<>\"".contains(c)) {
            if Self::named_in(word) {
                let link = word
                    .char_indices()
                    .rev()
                    .take_while(|(_, c)| c.is_ascii_graphic())
                    .last()
                    .map_or(word.len(), |(start, _)| start);
                let (before, link) = word.split_at(link);
                let start = if Self::named_in(link) && !Self::named_in(before) {
                    at + before.len()
                } else {
                    at
                };
                out.push_str(&decoded[kept..start]);
                kept = at + word.len();
            }
            at += word.len()
                + decoded[at + word.len()..]
                    .chars()
                    .next()
                    .map_or(0, char::len_utf8);
        }
        if kept == 0 {
            return Cow::Borrowed(text);
        }
        out.push_str(&decoded[kept..]);
        Cow::Owned(out.split_whitespace().collect::<Vec<_>>().join(" "))
    }

    /// Whether `text` holds a link to a site that hosts calls anywhere, even inside another
    /// link, as a redirect holds its destination, percent-encoded or not. A field a guest reads
    /// that does is left out whole: the link inside may be a meeting's, passcode and all, in a
    /// form [`Meeting::parse`] would not take.
    pub fn named_in(text: &str) -> bool {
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
        let segments: Vec<&str> = path.split('/').skip(1).collect();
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
    } else if within(host, "zoom.us") {
        let joins = match path {
            ["j" | "w", id] => (9..=11).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit()),
            ["my", name] => nonempty(name),
            _ => false,
        };
        (Provider::Zoom, joins)
    } else if host == "teams.microsoft.com" {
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

/// How many times a link is unescaped looking for a call site inside it.
const MAX_ESCAPES: usize = 4;

/// Whether `text` names a site that hosts calls, as the host of a link with any scheme or
/// none, inside another link or not.
fn names_call_site(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    let bytes = text.as_bytes();
    let label = |b: u8| b.is_ascii_alphanumeric() || b == b'-';
    CALL_SITES.iter().any(|site| {
        text.match_indices(site).any(|(at, _)| {
            let before = at.checked_sub(1).map(|at| bytes[at]);
            let after = &bytes[at + site.len()..];
            // A subdomain may come before, as `us02web.` does before `zoom.us`, but not more
            // of a label, as in `notzoom.us`; nor may more of the name follow.
            !before.is_some_and(label)
                && !after.first().copied().is_some_and(label)
                && !(after.first() == Some(&b'.') && after.get(1).copied().is_some_and(label))
        })
    })
}

/// The hosts of the providers' calls, and the domains whose every subdomain may serve one.
const CALL_SITES: [&str; 6] = [
    "meet.google.com",
    "teams.microsoft.com",
    "teams.live.com",
    "facetime.apple.com",
    "zoom.us",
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
