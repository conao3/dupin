use std::collections::HashMap;
use std::sync::Mutex;

use dupin_host_services::calendar::{self as service, Meeting};
use objc2::rc::Retained;
use objc2_event_kit::EKEvent;
use objc2_foundation::NSString;

use super::millis;

pub(super) enum Notes {
    EventKit(Retained<EKEvent>),
    Fixture(&'static str),
}

static MEETINGS: Mutex<Option<HashMap<Kept, Option<Meeting>>>> = Mutex::new(None);
type Kept = (String, i64);
const MAX_KEPT_MEETINGS: usize = 1024;

impl Notes {
    pub(super) fn meeting(&self, id: &str) -> Option<Meeting> {
        let event = match self {
            Self::Fixture(notes) => return Meeting::in_notes(notes),
            Self::EventKit(event) => event,
        };
        // SAFETY: `lastModifiedDate` takes no arguments and returns a date or nil.
        let modified = unsafe { event.lastModifiedDate() }.map(|date| millis(&date));
        let key = modified.map(|modified| (id.to_owned(), modified));
        let mut kept = MEETINGS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(found) = key.as_ref().and_then(|key| kept.as_ref()?.get(key)) {
            return found.clone();
        }
        // SAFETY: `notes` takes no arguments and returns a string or nil, as declared.
        let found = unsafe { event.notes() }.and_then(|notes| meeting_in(&notes));
        if let Some(key) = key {
            let kept = kept.get_or_insert_with(HashMap::new);
            if kept.len() >= MAX_KEPT_MEETINGS {
                kept.clear();
            }
            kept.insert(key, found.clone());
        }
        found
    }
}

pub(super) fn meeting_in(notes: &NSString) -> Option<Meeting> {
    let window = service::NOTES_END_BYTES;
    let length = notes.length();
    if length <= 2 * window {
        return Meeting::in_notes(&notes.to_string());
    }
    let head = notes
        .substringToIndex(outside_surrogate_pair(notes, window))
        .to_string();
    let tail = notes
        .substringFromIndex(outside_surrogate_pair(notes, length - window))
        .to_string();
    let head = &head[..head.floor_char_boundary(window)];
    let tail = &tail[tail.ceil_char_boundary(tail.len().saturating_sub(window))..];
    Meeting::in_note_ends(head, tail)
}

fn outside_surrogate_pair(notes: &NSString, at: usize) -> usize {
    const LOW_SURROGATES: std::ops::Range<u16> = 0xdc00..0xe000;
    if LOW_SURROGATES.contains(&notes.characterAtIndex(at)) {
        at + 1
    } else {
        at
    }
}
