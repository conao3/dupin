use super::*;

const MEET: &str = "https://meet.google.com/abc-defg-hij";

fn in_notes(notes: &str) -> Option<String> {
    Meeting::in_notes(notes).map(|meeting| meeting.url)
}

fn found(url: Option<&str>, location: &str, notes: &str) -> Option<String> {
    Meeting::of(url, location)
        .or_else(|| Meeting::in_notes(notes))
        .map(|meeting| meeting.url)
}

fn joins(link: &str) -> Option<String> {
    Meeting::parse(link).map(|meeting| meeting.url)
}

#[test]
fn google_meet_comes_from_the_block_google_adds_to_the_notes() {
    let notes = "Agenda in the doc.\n\n\
        -::~:~::~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~::~:~::-\n\
        Join with Google Meet: https://meet.google.com/abc-defg-hij\n\
        Or dial: (GB) +44 20 3956 0467 PIN: 123 456 789#\n\
        More phone numbers: https://tel.meet/abc-defg-hij?pin=1234567890123\n\n\
        Learn more about Meet at: https://support.google.com/a/users/answer/9282720\n\n\
        Please do not edit this section.\n\
        -::~:~::~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~::~:~::-";
    assert_eq!(in_notes(notes).as_deref(), Some(MEET));
    let tel_first = "More phone numbers: https://tel.meet/abc-defg-hij?pin=1\nJoin: https://meet.google.com/abc-defg-hij?authuser=0";
    assert_eq!(
        in_notes(tel_first).as_deref(),
        Some("https://meet.google.com/abc-defg-hij?authuser=0")
    );
}

#[test]
fn meet_links_must_name_a_meeting_code() {
    for link in [
        "https://meet.google.com/",
        "https://meet.google.com",
        "https://meet.google.com/new",
        "https://meet.google.com/landing",
        "https://meet.google.com/abc-defg-hi",
        "https://meet.google.com/abc-defg-hij/extra",
        "https://meet.google.com/ab1-defg-hij",
        "https://meet.google.com.example.com/abc-defg-hij",
        "https://notmeet.google.com/abc-defg-hij",
    ] {
        assert_eq!(in_notes(link), None, "{link}");
    }
}

#[test]
fn zoom_invites_keep_the_passcode_in_the_link() {
    let notes = "ryoppippi is inviting you to a scheduled Zoom meeting.\n\n\
        Join Zoom Meeting\n\
        https://us02web.zoom.us/j/81234567890?pwd=AbCdEfGhIjKlMnOpQrStUvWxYz123.1\n\n\
        Meeting ID: 812 3456 7890\n\
        Passcode: 123456\n\n\
        ---\n\n\
        One tap mobile\n\
        +442034815237,,81234567890#,,,,*123456# United Kingdom\n\n\
        Find your local number: https://us02web.zoom.us/u/kbXyZ";
    assert_eq!(
        in_notes(notes).as_deref(),
        Some("https://us02web.zoom.us/j/81234567890?pwd=AbCdEfGhIjKlMnOpQrStUvWxYz123.1")
    );
    assert_eq!(
        in_notes("Personal room: https://company.zoom.us/my/ryo.").as_deref(),
        Some("https://company.zoom.us/my/ryo")
    );
    assert_eq!(
        in_notes("https://zoom.us/w/912345678?tk=abc").as_deref(),
        Some("https://zoom.us/w/912345678?tk=abc")
    );
}

#[test]
fn other_zoom_pages_are_not_meetings() {
    for link in [
        "https://zoom.us/",
        "https://zoom.us/pricing",
        "https://zoom.us/j/",
        "https://zoom.us/j/abc",
        "https://zoom.us/j/12345",
        "https://us02web.zoom.us/u/kbXyZ",
        "https://us02web.zoom.us/s/81234567890",
        "https://notzoom.us/j/81234567890",
        "https://zoom.us.example.com/j/81234567890",
        "https://zoom.example.com/j/81234567890",
    ] {
        assert_eq!(in_notes(link), None, "{link}");
    }
}

#[test]
fn teams_links_come_out_of_the_angle_brackets_outlook_writes() {
    let link = "https://teams.microsoft.com/l/meetup-join/19%3ameeting_NjQ0YzJhZTct%40thread.v2/0?context=%7b%22Tid%22%3a%2272f988bf%22%2c%22Oid%22%3a%22e3f2%22%7d";
    let notes = format!(
        "________________________________________________________________________________\n\
         Microsoft Teams meeting\n\
         Join on your computer, mobile app or room device\n\
         Click here to join the meeting<{link}>\n\
         Meeting ID: 123 456 789 012\n\
         Passcode: aBc123\n\
         Learn More<https://aka.ms/JoinTeamsMeeting> | Meeting options<https://teams.microsoft.com/meetingOptions/?organizerId=e3f2>\n\
         ________________________________________________________________________________"
    );
    assert_eq!(in_notes(&notes).as_deref(), Some(link));
    assert_eq!(
        in_notes("Join: https://teams.microsoft.com/meet/2551234567890?p=AbCdEf").as_deref(),
        Some("https://teams.microsoft.com/meet/2551234567890?p=AbCdEf")
    );
    assert_eq!(
        in_notes("https://teams.live.com/meet/9876543210123?p=xyz").as_deref(),
        Some("https://teams.live.com/meet/9876543210123?p=xyz")
    );
    for other in [
        "https://teams.microsoft.com/",
        "https://teams.microsoft.com/l/channel/19%3aabc/General",
        "https://teams.microsoft.com/l/meetup-join/",
        "https://teams.microsoft.com/meetingOptions/?organizerId=e3f2",
        "https://teams.live.com/",
    ] {
        assert_eq!(in_notes(other), None, "{other}");
    }
}

#[test]
fn facetime_links_keep_the_key_in_their_fragment() {
    let link = "https://facetime.apple.com/join#v=1&p=AbCdEf123&k=XyZ987";
    assert_eq!(in_notes(&format!("FaceTime: {link}")).as_deref(), Some(link));
    assert_eq!(in_notes("https://facetime.apple.com/join"), None);
    assert_eq!(in_notes("https://facetime.apple.com/"), None);
}

#[test]
fn webex_links_name_a_meeting_on_a_site() {
    for link in [
        "https://acme.webex.com/meet/ryo",
        "https://acme.webex.com/join/ryo",
        "https://acme.webex.com/acme/j.php?MTID=m1234567890abcdef",
    ] {
        assert_eq!(in_notes(link).as_deref(), Some(link), "{link}");
    }
    for other in [
        "https://www.webex.com/meet/ryo",
        "https://webex.com/meet/ryo",
        "https://acme.webex.com/",
        "https://acme.webex.com/acme/j.php",
        "https://acme.webex.com/acme/j.php?MTID=",
        "https://acme.webex.com/acme/j.php?XMTID=m123",
        "https://acme.webex.com/acme/j.php?next=MTID=m123",
        "https://acme.webex.com/webappng/sites/acme/dashboard",
    ] {
        assert_eq!(in_notes(other), None, "{other}");
    }
}

#[test]
fn the_events_url_wins_then_its_location_then_its_notes() {
    let zoom = "https://zoom.us/j/81234567890";
    let teams = "https://teams.live.com/meet/9876543210123";
    assert_eq!(found(Some(zoom), teams, MEET).as_deref(), Some(zoom));
    assert_eq!(
        found(Some("https://example.com/agenda"), teams, MEET).as_deref(),
        Some(teams)
    );
    assert_eq!(found(None, "Meeting room 4", MEET).as_deref(), Some(MEET));
    assert_eq!(found(None, "Meeting room 4", "Bring snacks"), None);
}

#[test]
fn links_are_found_inside_prose_and_markup() {
    for text in [
        "(https://meet.google.com/abc-defg-hij).",
        "Join here: https://meet.google.com/abc-defg-hij, then wait",
        "[Join](https://meet.google.com/abc-defg-hij)",
        "<a href=\"https://meet.google.com/abc-defg-hij\">Join</a>",
        "'https://meet.google.com/abc-defg-hij'",
        "Lien : https://meet.google.com/abc-defg-hij !",
        "Join—https://meet.google.com/abc-defg-hij—now",
        "Join:https://meet.google.com/abc-defg-hij\u{3002}",
    ] {
        assert_eq!(in_notes(text).as_deref(), Some(MEET), "{text}");
    }
}

#[test]
fn links_are_canonical_https_and_nothing_two_parsers_read_differently() {
    assert_eq!(
        in_notes("HTTPS://MEET.Google.COM/abc-defg-hij").as_deref(),
        Some(MEET)
    );
    assert_eq!(
        in_notes("https://meet.google.com:443/abc-defg-hij").as_deref(),
        Some(MEET)
    );
    for link in [
        "http://meet.google.com/abc-defg-hij",
        "https://user@meet.google.com/abc-defg-hij",
        "https://evil.example@meet.google.com/abc-defg-hij",
        "https://meet.google.com:8443/abc-defg-hij",
        "https://meet.google.com:/abc-defg-hij",
        "https://meet.google.com./abc-defg-hij",
        "https://meet..google.com/abc-defg-hij",
        "https://teams.microsoft.com/l/meetup-join/19%3ameeting%zz/0",
        "https://teams.microsoft.com/l/meetup-join/19%3ameeting%4",
        "ftp://meet.google.com/abc-defg-hij",
        "meet.google.com/abc-defg-hij",
    ] {
        assert_eq!(in_notes(link), None, "{link}");
    }
}

#[test]
fn a_link_too_long_to_hand_over_is_skipped_for_the_next() {
    let long = format!("https://zoom.us/j/81234567890?pwd={}", "a".repeat(MAX_URL_BYTES));
    assert_eq!(in_notes(&long), None);
    assert_eq!(in_notes(&format!("{long}\n{MEET}")).as_deref(), Some(MEET));
    let prefix = "https://zoom.us/j/81234567890?pwd=";
    let longest = format!("{prefix}{}", "a".repeat(MAX_URL_BYTES - prefix.len()));
    assert_eq!(in_notes(&longest), Some(longest));
}

#[test]
fn unrelated_links_and_text_find_nothing() {
    for notes in [
        "",
        "https://",
        "https:// meet.google.com/abc-defg-hij",
        "Agenda: https://docs.google.com/document/d/1AbC/edit",
        "https://support.google.com/a/users/answer/9282720",
        "Dial in: +44 20 3956 0467",
        "zoom.us/j/81234567890",
        "httpsx://meet.google.com/abc-defg-hij",
    ] {
        assert_eq!(in_notes(notes), None, "{notes}");
    }
}

#[test]
fn a_canonical_link_joins_again_unchanged() {
    for link in [
        MEET,
        "https://us02web.zoom.us/j/81234567890?pwd=Ab.1",
        "https://facetime.apple.com/join#v=1&p=Ab&k=Cd",
    ] {
        assert_eq!(joins(link).as_deref(), Some(link));
    }
    assert_eq!(joins(" https://meet.google.com/abc-defg-hij"), None);
    assert_eq!(joins("https://meet.google.com/abc-defg-hij\\"), None);
}

#[test]
fn dot_segments_a_browser_would_resolve_away_are_refused() {
    for link in [
        "https://zoom.us/j/../pricing",
        "https://teams.microsoft.com/l/meetup-join/19%3ameeting/../../../l/channel/x",
        "https://teams.microsoft.com/l/meetup-join/19%3ameeting/%2e%2e/%2E%2e/x",
        "https://zoom.us/my/./..",
        "https://zoom.us/my/%2E",
        "https://acme.webex.com/../j.php?MTID=m1",
        "https://teams.microsoft.com/l/meetup-join/example/..",
        "https://teams.microsoft.com/l/meetup-join/example/.",
    ] {
        assert_eq!(in_notes(link), None, "{link}");
    }
}

#[test]
fn a_link_left_empty_by_its_trailing_punctuation_gives_way_to_the_next() {
    for first in [
        "https://acme.webex.com/meet/!",
        "https://zoom.us/my/?",
        "https://zoom.us/my/.,",
    ] {
        assert_eq!(
            in_notes(&format!("{first} {MEET}")).as_deref(),
            Some(MEET),
            "{first}"
        );
    }
}

#[test]
fn repeated_schemes_are_each_scanned_once() {
    let text = "https://".repeat(10_000);
    assert_eq!(in_notes(&text), None);
    assert_eq!(in_notes(&format!("{text} {MEET}")).as_deref(), Some(MEET));
}

#[test]
fn each_link_names_whose_call_it_joins() {
    for (link, provider) in [
        (MEET, Provider::GoogleMeet),
        ("https://zoom.us/j/81234567890", Provider::Zoom),
        ("https://teams.live.com/meet/9876543210123", Provider::Teams),
        (
            "https://facetime.apple.com/join#v=1&p=Ab&k=Cd",
            Provider::FaceTime,
        ),
        ("https://acme.webex.com/meet/ryo", Provider::Webex),
    ] {
        assert_eq!(
            Meeting::parse(link).map(|meeting| meeting.provider),
            Some(provider)
        );
    }
    assert_eq!(
        serde_json::to_value(Provider::GoogleMeet).unwrap(),
        serde_json::json!("Google Meet")
    );
}

#[test]
fn html_notes_are_read_as_their_text() {
    assert_eq!(
        in_notes("<p>https://us02web.zoom.us/j/81234567890?pwd=Ab1&nbsp;Room&nbsp;four</p>").as_deref(),
        Some("https://us02web.zoom.us/j/81234567890?pwd=Ab1")
    );
    assert_eq!(
        in_notes("<a href=\"https://facetime.apple.com/join#v=1&amp;p=Ab&amp;k=Cd\">Join</a>").as_deref(),
        Some("https://facetime.apple.com/join#v=1&p=Ab&k=Cd")
    );
    assert_eq!(
        in_notes("Join: https://meet.google.com/abc-defg-hij&#160;now").as_deref(),
        Some(MEET)
    );
    assert_eq!(
        in_notes("https://zoom.us/j/81234567890?pwd=Ab1&uname=x").as_deref(),
        Some("https://zoom.us/j/81234567890?pwd=Ab1&uname=x"),
        "an `&` that starts no reference stays"
    );
}

#[test]
fn the_events_own_url_is_taken_whole() {
    let link = "https://acme.webex.com/meet/ryo!";
    assert_eq!(found(Some(link), "", "").as_deref(), Some(link));
    assert_eq!(
        found(Some("Join at https://zoom.us/j/81234567890"), "", ""),
        None,
        "a URL field holds one link, not prose"
    );
    assert_eq!(
        found(None, link, "").as_deref(),
        Some("https://acme.webex.com/meet/ryo"),
        "a location is free text"
    );
}

#[test]
fn long_notes_are_looked_through_only_at_their_ends() {
    let filler = "Lorem ipsum dolor sit amet. ".repeat(10_000);
    assert_eq!(
        in_notes(&format!("{filler}Join with Google Meet: {MEET}\n")).as_deref(),
        Some(MEET)
    );
    assert_eq!(
        in_notes(&format!(
            "Join Zoom Meeting https://zoom.us/j/81234567890\n{filler}"
        ))
        .as_deref(),
        Some("https://zoom.us/j/81234567890")
    );
    let middle = format!("{filler}{MEET}{filler}");
    assert_eq!(in_notes(&middle), None);
    let cut = format!(
        "{}https://zoom.us/j/81234567890123{filler}",
        "x".repeat(NOTES_END_BYTES - "https://zoom.us/j/812345678".len())
    );
    assert_eq!(
        in_notes(&cut),
        None,
        "a link the start's end cuts off is passed over"
    );
    let wide = format!("{}é{filler}{MEET}", "x".repeat(NOTES_END_BYTES - 1));
    assert_eq!(in_notes(&wide).as_deref(), Some(MEET));
}

#[test]
fn a_reference_before_wide_characters_is_still_decoded() {
    assert_eq!(
        in_notes("Join: https://meet.google.com/abc-defg-hij&nbsp; 会議室").as_deref(),
        Some(MEET)
    );
}

#[test]
fn only_the_links_that_join_a_call_are_taken_out_of_text() {
    assert_eq!(
        Meeting::removed_from("Room 4 https://zoom.us/j/81234567890?pwd=Secret1 (east wing)"),
        "Room 4 (east wing)"
    );
    assert_eq!(
        Meeting::removed_from("Zoom, room 4 – see zoom.us/j/81234567890?pwd=x."),
        "Zoom, room 4 – see"
    );
    assert_eq!(
        Meeting::removed_from("Room 8 us02web.zoom.us/j/81234567890?label=(weekly)&pwd=Secret1"),
        "Room 8",
        "a query's brackets are part of the link"
    );
    assert_eq!(
        Meeting::removed_from("朝会：https://meet.google.com/abc-defg-hij"),
        "朝会：",
        "the event's name before the link stays"
    );
    assert_eq!(
        Meeting::removed_from("[Standup](https://meet.google.com/abc-defg-hij)"),
        "Standup",
        "a Markdown link keeps its label"
    );
    assert_eq!(
        Meeting::removed_from("[Daily standup](https://meet.google.com/abc-defg-hij) today"),
        "Daily standup today",
        "a label of several words keeps its words"
    );
    for (title, kept) in [
        (format!("[Q&A]({MEET})"), "Q&A"),
        (format!("[Release v1.2]({MEET}) today"), "Release v1.2 today"),
        (format!("[Notes](calendar.example/r?to={MEET})"), "Notes"),
        (format!("[calendar.example/r ]({MEET})"), ""),
        (format!("[Any questions?]({MEET}) today"), "Any questions? today"),
        (format!("[Why?]({MEET})"), "Why?"),
        (format!("[1:1 Alex/Sam]({MEET})"), "1:1 Alex/Sam"),
        (format!("[Retro #12]({MEET})"), "Retro #12"),
        (format!("[See https://calendar.example/r?token=demo]({MEET})"), ""),
        (
            "[Join](https://us02web.zoom.us/j/81234567890?label=(weekly)&pwd=Secret1)".to_owned(),
            "Join",
        ),
        (
            "[Join](us02web.zoom.us/j/81234567890?label=(weekly)&pwd=Secret1) now".to_owned(),
            "Join now",
        ),
        (
            "[Join](https://zoom.us/j/81234567890?pwd=SEC)RET)".to_owned(),
            "Join",
        ),
        (format!("[Standup]({MEET}?label=(weekly))"), "Standup"),
        (
            format!("[Join](https://calendar.example/r?to=({MEET})&token=Secret2)"),
            "Join",
        ),
        (format!("calendar.example/r?token=Secret2&x=([y]({MEET})"), ""),
        (format!("[r?token=demo](/r?token=demo&to={MEET})"), ""),
        (
            format!("[Release v1.2 ready?]({MEET}) today"),
            "Release v1.2 ready? today",
        ),
        (format!("[Join](<{MEET}>)"), "Join"),
        (format!("[calendar.example/r?token=demo](<{MEET}>)"), ""),
        (
            format!("[Agenda](https://example.org/doc)[Standup]({MEET}) today"),
            "[Agenda](https://example.org/doc)Standup today",
        ),
        (format!("[Lunch @ noon]({MEET}) today"), "Lunch @ noon today"),
        (format!("calendar.example/r?token=Secret2&a=](b)[y]({MEET})"), ""),
        (
            format!("[Standup]({MEET})[Agenda](https://example.org/doc) today"),
            "Standup[Agenda](https://example.org/doc) today",
        ),
        (format!("[Join](<{MEET}) bring notes"), "[Join](< bring notes"),
        (format!("[Join](<{MEET}> \"Team call\") today"), "Join today"),
        (format!("[Join]({MEET} 'Team call') today"), "Join today"),
        (format!("[Join]({MEET} \"Team \\\"A\\\"\") today"), "Join today"),
        (
            format!("calendar.example/r?token=Secret2&a=[x](https://example.org)[y]({MEET})"),
            "",
        ),
        (
            "[Join](https://zoom.us/j/81234567890?pwd=SEC)R[ET more".to_owned(),
            "Join more",
        ),
        (
            "[Join](https://zoom.us/j/81234567890?x=)[&pwd=SECRET)".to_owned(),
            "Join",
        ),
        (format!("[Plan [Q1]]({MEET}) today"), "Plan [Q1] today"),
        (
            format!(
                "[calendar.example/r?token=Secret2&pad={}](<{MEET}>)",
                "a".repeat(600)
            ),
            "",
        ),
        (
            "[Join](https://zoom\\.us/j/81234567890?pwd=SECRET) today".to_owned(),
            "Join today",
        ),
        (
            "Room 4 https://zoom\u{3002}us/j/81234567890?pwd=SECRET".to_owned(),
            "Room 4",
        ),
        (
            "Room 4 us02web.zoom\u{ff0e}us/j/81234567890?pwd=SECRET".to_owned(),
            "Room 4",
        ),
        (
            "Room\\zoom.us/j/81234567890?pwd=SECRET today".to_owned(),
            "Room\\ today",
        ),
        (
            "Room 4 https://zoom%EF%BC%8Eus/j/81234567890?pwd=SECRET".to_owned(),
            "Room 4",
        ),
        (
            "Room 4 https://\u{ff5a}\u{ff4f}\u{ff4f}\u{ff4d}.us/j/81234567890?pwd=SECRET".to_owned(),
            "Room 4",
        ),
        (
            "Room 4 https://zo\u{ad}om.us/j/81234567890?pwd=SECRET".to_owned(),
            "Room 4",
        ),
        (
            "[Join](https://zoom.us/j/81234567890?pwd=SEC)[RET)".to_owned(),
            "Join",
        ),
        (
            "[Join](https://zoom.us/j/81234567890?x=)[a](https://example.org)&pwd=SECRET today".to_owned(),
            "Join[a](https://example.org) today",
        ),
        (
            format!("[calendar.example/r?token=demo](https://calendar.example/r?token=demo&to={MEET})"),
            "",
        ),
        (format!("calendar.example/r?token=demo&to[]({MEET})"), ""),
    ] {
        assert_eq!(Meeting::removed_from(&title), kept, "{title}");
    }
    assert_eq!(
        Meeting::removed_from("Room 9 calendar.example/r?token=demo&to=https://meet.google.com/abc-defg-hij"),
        "Room 9",
        "a redirect without a scheme goes whole too"
    );
    for word in [
        "SECRET@zoom.us/j/81234567890",
        "token=SECRET;https://zoom.us/j/81234567890",
    ] {
        assert_eq!(Meeting::removed_from(&format!("Room {word}")), "Room", "{word}");
    }
    assert_eq!(
        Meeting::removed_from(
            "Room 9 https://calendar.example/r?token=Secret2&label=週次&to=https://meet.google.com/abc-defg-hij"
        ),
        "Room 9",
        "a redirect to a call goes whole, its token and any script in its query too"
    );
    assert_eq!(
        Meeting::removed_from("Sync zoom.us/j/81234567890?pwd=Secret1&label=週次"),
        "Sync",
        "a link with non-ASCII in it goes whole"
    );
    assert_eq!(
        Meeting::removed_from("Agenda: https://example.com/doc &amp; more"),
        "Agenda: https://example.com/doc &amp; more",
        "text without a call stays as written"
    );
    assert_eq!(
        Meeting::removed_from(&format!("{MEET}&nbsp;or {MEET} too")),
        "too",
        "what a reference joins to a link goes with it"
    );
}

#[test]
fn a_call_site_is_named_however_deep_a_redirect_escapes_it_up_to_a_bound() {
    assert!(Meeting::named_in("http://zoom.us/j/81234567890?pwd=x"));
    assert!(Meeting::named_in(
        "https://example.com/r?u=https%253A%252F%252Fmeet.google.com%252Fabc-defg-hij"
    ));
    assert!(!Meeting::named_in("https://example.com/agenda?q=50%25"));
    assert!(!Meeting::named_in("https://example.com/agenda?q=50%25252525"));
    assert!(Meeting::named_in("us02web.zoom.us/j/81234567890"));
    assert!(!Meeting::named_in("https://notzoom.us/j/1 and zoom.usage"));
    let mut deep = "https://zoom.us/j/81234567890".to_owned();
    for _ in 0..MAX_ESCAPES + 1 {
        deep = deep.replace('%', "%25").replace(':', "%3A").replace('/', "%2F");
    }
    assert!(
        Meeting::named_in(&format!("https://example.com/r?u={deep}")),
        "past the bound a link is taken to name one"
    );
}

#[test]
fn text_around_a_removed_link_stays_as_written() {
    assert_eq!(
        Meeting::removed_from("R&amp;D sync https://zoom.us/j/81234567890"),
        "R&amp;D sync"
    );
    assert_eq!(Meeting::removed_from("R&amp;D sync"), "R&amp;D sync");
    for split in [
        "https://zoom.us/j/81234567890?pwd=SEC&quot;RET",
        "https://zoom.us/j/81234567890?pwd=SEC&#32;RET",
    ] {
        assert_eq!(
            Meeting::removed_from(&format!("{split} tail")),
            "tail",
            "a reference decoding to a separator doesn't split the link: {split}"
        );
    }
}

#[test]
fn government_clouds_and_web_clients_join_too() {
    for (link, provider) in [
        ("https://acme.zoomgov.com/j/1612345678?pwd=x", Provider::Zoom),
        ("https://app.zoom.us/wc/join/81234567890?pwd=x", Provider::Zoom),
        (
            "https://teams.microsoft.us/l/meetup-join/19%3ameeting/0",
            Provider::Teams,
        ),
        ("https://meet.google.com/abc-defg-hij/", Provider::GoogleMeet),
        (
            "https://gov.teams.microsoft.us/l/meetup-join/19%3ameeting/0",
            Provider::Teams,
        ),
        ("https://app.zoom.us/wc/81234567890/join?pwd=x", Provider::Zoom),
    ] {
        assert_eq!(
            Meeting::parse(link).map(|meeting| meeting.provider),
            Some(provider),
            "{link}"
        );
        assert_eq!(Meeting::removed_from(link), "", "{link}");
    }
}

#[test]
fn a_field_full_of_markdown_openers_is_read_in_time_linear_in_its_length() {
    for unit in ["[](", "[a](b (", "[a](b \"", "[a](<"] {
        let field = format!("{} v1.2 {MEET}", unit.repeat(100_000 / unit.len()));
        let removed = Meeting::removed_from(&field);
        assert!(!removed.contains("meet.google.com"), "{unit}");
    }
}

#[test]
fn a_link_too_long_to_read_goes_with_everything_after_it() {
    let title = "a".repeat(3000);
    assert_eq!(
        Meeting::removed_from(&format!(
            "Room [calendar.example/r?token=Secret2]({MEET} \"{title}\") today"
        )),
        "Room"
    );
}

#[test]
fn a_cut_keeps_no_word_or_link_it_cuts_into() {
    let filler = "word ".repeat(10);
    let kept = filler.trim_end();
    // Each cut lands between words inside what follows the filler.
    for text in [
        format!("{filler}https://calendar.example/r?token=Secret2&to={MEET} tail"),
        format!("{filler}[calendar.example/r?token=Secret2 (weekly)](<{MEET}> \"a long title of words\")"),
        format!("{filler}calendar.example/r?token=Secret2&to=[y](<{MEET}> \"a long title of words\")"),
    ] {
        let cut = Meeting::cut_whole(&text, text.len() - 8);
        assert_eq!(cut.trim_end(), kept, "{text}");
    }
    // A `[` in the title of a link read whole doesn't open one.
    let text = format!("{filler}[Q&A]({MEET} \"see [a\") and more words");
    assert_eq!(
        Meeting::cut_whole(&text, text.len() - 3).trim_end(),
        format!("{filler}[Q&A]({MEET} \"see [a\") and more")
    );
}

#[test]
fn a_link_too_long_to_read_inside_a_redirect_goes_with_the_redirect() {
    let pad = "a".repeat(3000);
    assert_eq!(
        Meeting::removed_from(&format!(
            "Room calendar.example/r?token=Secret2&to=[y]({MEET}?pad={pad}) today"
        )),
        "Room"
    );
}

#[test]
fn a_call_link_glued_to_an_address_goes_with_it_cut_or_not() {
    let glued = format!("calendar.example/r?token=Secret2&to=[y](<{MEET}> \"a long title of words\")");
    assert_eq!(
        Meeting::removed_from(&format!("Room {glued} today")),
        "Room today"
    );
    assert_eq!(
        Meeting::removed_from(&format!(
            "Room calendar.example/r?token=Secret2&to=[y]({MEET})[a calendar.example/r?token=Secret3](<{MEET}>) today"
        )),
        "Room today"
    );
    let nested = format!(
        "Room calendar.example/r?token=Secret2&to=[a](https://example.org \"see [calendar.example/r?token=Secret3](<{MEET}>)\") today"
    );
    let shown = Meeting::removed_from(&nested);
    assert!(!shown.contains("Secret"), "{shown}");
    let spaced = format!("Room calendar.example/r?token=Secret2&to=[a b c](b)[y](<{MEET}>) today");
    let shown = Meeting::removed_from(&spaced);
    assert!(!shown.contains("Secret2"), "{shown}");
    let touching = format!(
        "word [calendar.example/r?token=Secret2 (weekly)]({MEET})[y](<{MEET}> \"a long title of words\")"
    );
    for text in [
        touching,
        format!("word calendar.example/r?token=Secret2&to=[a](b)[y](<{MEET}> \"a long title of words\")"),
        format!("word calendar.example/r?token=Secret2&to=[a](b)x[y](<{MEET}> \"a long title of words\")"),
        format!("word calendar.example/r?token=Secret2&to=[a b c](b)[y](<{MEET}> \"a long title of words\")"),
    ] {
        for back in [8, 14] {
            let shown = Meeting::removed_from(Meeting::cut_whole(&text, text.len() - back));
            assert!(
                !shown.contains("Secret2"),
                "{text} cut {back} from the end: {shown}"
            );
        }
    }
}
