use std::cell::Cell;
use std::sync::OnceLock;
use std::time::Instant;

use rune::{FrameEncoded, FrameOutcome};

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("DUPIN_TRACE").is_some_and(|v| v != "0"))
}

pub fn action_screen(stage: &str) {
    if on() {
        eprintln!("dupin-trace: action-screen {stage}");
    }
}

pub fn settings(event: &str) {
    if on() {
        eprintln!("dupin-trace: settings {event} wall={:.3}", wall_ms());
    }
}

pub fn results_done(query: &str, items: usize) {
    if on() {
        eprintln!("dupin-trace: results done query={query:?} items={items}");
    }
}

pub fn navigation(direction: &str, previous: usize, selected: usize) {
    if on() && previous != selected {
        eprintln!("dupin-trace: navigation {direction} moved selection {previous}->{selected}");
    }
}

pub fn held_link_opened(url: &str) {
    if on() && crate::recording::active() {
        eprintln!("dupin-trace: held link opened host={}", link_host(url));
    }
}

fn link_host(url: &str) -> &str {
    let authority = url.split_once("://").map_or("", |(_, rest)| {
        rest.split(['/', '?', '#', '\\']).next().unwrap_or_default()
    });
    let host = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
    host.split(':').next().unwrap_or_default()
}

pub fn snapshot(event: &str) {
    if on() {
        eprintln!("dupin-trace: snapshot {event}");
    }
}

pub fn control(kind: &str, ok: bool) {
    if on() {
        eprintln!("dupin-trace: control {kind} ok={ok}");
    }
}

pub fn panel(event: &str, visible: bool, shown: bool) {
    if on() {
        eprintln!(
            "dupin-trace: panel {event} visible={visible} shown={shown} wall={:.3}",
            wall_ms()
        );
    }
}

thread_local! {
    static SUMMONED: Cell<Option<Instant>> = const { Cell::new(None) };
}

pub fn registered(accelerator: &str) {
    if on() {
        eprintln!(
            "dupin-trace: hotkey {accelerator} registered wall={:.3}",
            wall_ms()
        );
    }
}

pub fn summoned() {
    if on() {
        SUMMONED.set(Some(Instant::now()));
        eprintln!("dupin-trace: summon wall={:.3}", wall_ms());
    }
}

pub fn frame(f: &FrameEncoded) {
    if !on() {
        return;
    }
    let Some(at) = SUMMONED.get() else { return };
    let ms = f.at().saturating_duration_since(at).as_secs_f64() * 1000.0;
    eprintln!(
        "dupin-trace: frame {:?} at +{ms:.1} ms wall={:.3}",
        f.outcome(),
        wall_ms()
    );
    if f.outcome() == FrameOutcome::Drawn && ms > 0.0 {
        SUMMONED.set(None);
    }
}

fn wall_ms() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64() * 1000.0)
}

pub fn hotkey(shortcut: &str) {
    if on() {
        eprintln!("dupin-trace: hotkey fired {shortcut} wall={:.3}", wall_ms());
    }
}

pub fn key(ev: &rune::KeyEvent) {
    if on() {
        eprintln!("dupin-trace: key {} wall={:.3}", key_label(ev), wall_ms());
    }
}

fn key_label(ev: &rune::KeyEvent) -> String {
    let key = match &ev.key {
        rune::Key::Text(_) => "Text".to_owned(),
        key => format!("{key:?}"),
    };
    let m = ev.mods;
    let mods: Vec<&str> = [
        (m.cmd, "cmd"),
        (m.ctrl, "ctrl"),
        (m.alt, "alt"),
        (m.shift, "shift"),
    ]
    .into_iter()
    .filter_map(|(held, name)| held.then_some(name))
    .collect();
    if mods.is_empty() {
        key
    } else {
        format!("{key} mods={}", mods.join("+"))
    }
}

pub fn edited(text: &str) {
    if on() {
        eprintln!("dupin-trace: edited {text:?} wall={:.3}", wall_ms());
    }
}

#[cfg(test)]
mod tests {
    use rune::{Key, KeyEvent, Mods};

    use super::{key_label, link_host};

    #[test]
    fn a_held_links_host_comes_without_anything_else() {
        for (url, host) in [
            ("https://meet.google.com/abc-defg-hij", "meet.google.com"),
            (
                "https://us02web.zoom.us/j/81234567890?pwd=Secret1",
                "us02web.zoom.us",
            ),
            (
                "https://user:secret@acme.webex.com:443/meet/ryo",
                "acme.webex.com",
            ),
            ("https://zoom.us\\j\\1?pwd=x", "zoom.us"),
            ("meet.google.com/abc-defg-hij", ""),
        ] {
            assert_eq!(link_host(url), host, "{url}");
        }
    }

    #[test]
    fn typed_text_is_traced_without_its_characters() {
        let ev = KeyEvent {
            key: Key::Text("hunter2".into()),
            mods: Mods {
                shift: true,
                ..Mods::default()
            },
        };
        assert_eq!(key_label(&ev), "Text mods=shift");
    }

    #[test]
    fn chords_keep_their_key_and_modifiers() {
        let chord = KeyEvent {
            key: Key::Command('s'),
            mods: Mods {
                cmd: true,
                shift: true,
                ..Mods::default()
            },
        };
        assert_eq!(key_label(&chord), "Command('s') mods=cmd+shift");
        let bare = KeyEvent {
            key: Key::Left,
            mods: Mods::default(),
        };
        assert_eq!(key_label(&bare), "Left");
    }
}
