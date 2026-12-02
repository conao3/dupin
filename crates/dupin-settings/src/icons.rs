use rune::Icon;

macro_rules! line_icon {
    ($name:ident, $id:literal, $paths:literal) => {
        pub static $name: Icon = Icon {
            name: concat!("dupin-", $id),
            view: 24.0,
            body: concat!(
                r#"<g fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">"#,
                $paths,
                "</g>"
            ),
        };
    };
}

line_icon!(
    SLIDERS,
    "sliders",
    r#"<path d="M4 6h9M17 6h3M4 12h3M11 12h9M4 18h11M19 18h1"/><circle cx="15" cy="6" r="2"/><circle cx="9" cy="12" r="2"/><circle cx="17" cy="18" r="2"/>"#
);
line_icon!(
    SEARCH,
    "search",
    r#"<circle cx="11" cy="11" r="6.5"/><path d="M20 20l-4.2-4.2"/>"#
);
line_icon!(
    PUZZLE,
    "puzzle",
    r#"<path d="M9 4.5a2 2 0 0 1 4 0V6h4a1 1 0 0 1 1 1v4h-1.5a2 2 0 0 0 0 4H18v4a1 1 0 0 1-1 1H6a1 1 0 0 1-1-1v-4h1.5a2 2 0 0 0 0-4H5V7a1 1 0 0 1 1-1h3z"/>"#
);
line_icon!(
    SPARKLES,
    "sparkles",
    r#"<path d="M10 3.5l1.6 4.4a2 2 0 0 0 1.2 1.2l4.4 1.6-4.4 1.6a2 2 0 0 0-1.2 1.2L10 17.9l-1.6-4.4a2 2 0 0 0-1.2-1.2L2.8 10.7l4.4-1.6a2 2 0 0 0 1.2-1.2z"/><path d="M18.5 15v5M16 17.5h5"/>"#
);
line_icon!(
    SHIELD,
    "shield",
    r#"<path d="M12 3l7 3v5.5c0 4.3-2.9 7.8-7 9.5-4.1-1.7-7-5.2-7-9.5V6z"/><path d="M9 12l2 2 4-4"/>"#
);

line_icon!(
    SNAPSHOT,
    "snapshot",
    r#"<path d="M4 8.5V6a2 2 0 0 1 2-2h2.5M15.5 4H18a2 2 0 0 1 2 2v2.5M20 15.5V18a2 2 0 0 1-2 2h-2.5M8.5 20H6a2 2 0 0 1-2-2v-2.5"/><circle cx="12" cy="12" r="3.5"/>"#
);
line_icon!(
    QUOTE,
    "quote",
    r#"<path d="M5 7h14M5 11.5h14M5 16h8"/><path d="M17 15v4l2-2"/>"#
);

line_icon!(
    KEYBOARD,
    "keyboard",
    r#"<rect x="2.5" y="6" width="19" height="12" rx="2"/><path d="M6.5 10h.01M10 10h.01M14 10h.01M17.5 10h.01M8 14h8"/>"#
);
line_icon!(
    PANEL,
    "panel",
    r#"<rect x="2.5" y="4" width="19" height="14" rx="2"/><path d="M8 20h8M7 8.5h10"/>"#
);
line_icon!(
    LANGUAGES,
    "languages",
    r#"<path d="M4 6h8M8 4v2M10.5 6c-.6 3.4-2.8 6.2-6 7.5M6 9c1 2 2.7 3.6 5 4.5"/><path d="M12.5 20l3.5-8 3.5 8M13.7 17.5h4.6"/>"#
);
line_icon!(
    FILES,
    "files",
    r#"<path d="M14 3H8a2 2 0 0 0-2 2v11a2 2 0 0 0 2 2h9a2 2 0 0 0 2-2V8z"/><path d="M14 3v5h5M3 8v11a2 2 0 0 0 2 2h9"/>"#
);
line_icon!(
    CALCULATOR,
    "calculator",
    r#"<rect x="5" y="3" width="14" height="18" rx="2"/><path d="M8 7h8M8 11h1M15 11h1M8 15h1M15 15h1M8 18h1M15 18h1"/>"#
);
line_icon!(
    CLIPBOARD,
    "clipboard",
    r#"<path d="M9 4.5H7a2 2 0 0 0-2 2V19a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V6.5a2 2 0 0 0-2-2h-2"/><rect x="9" y="3" width="6" height="3" rx="1"/>"#
);
line_icon!(
    IMAGE,
    "image",
    r#"<rect x="3.5" y="4.5" width="17" height="15" rx="2"/><circle cx="9" cy="9.5" r="1.5"/><path d="M20.5 15l-4.5-4.5-9 9"/>"#
);
line_icon!(
    CLOCK,
    "clock",
    r#"<circle cx="12" cy="12" r="8.5"/><path d="M12 7.5V12l3 2"/>"#
);
line_icon!(
    FOLDER,
    "folder",
    r#"<path d="M3.5 7a2 2 0 0 1 2-2h4l2 2.5h7a2 2 0 0 1 2 2V17a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z"/>"#
);
line_icon!(
    LOGIN,
    "login",
    r#"<path d="M13 4h5a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2h-5M4 12h11m-4-4 4 4-4 4"/>"#
);
line_icon!(
    REFRESH,
    "refresh",
    r#"<path d="M20 11a8 8 0 0 0-14.3-4.9L4 8M4 4v4h4M4 13a8 8 0 0 0 14.3 4.9L20 16M20 20v-4h-4"/>"#
);
line_icon!(
    CLOUD,
    "cloud",
    r#"<path d="M7 18.5h10.5a4 4 0 0 0 .6-7.95A6 6 0 0 0 6.6 9.6 4.5 4.5 0 0 0 7 18.5z"/>"#
);
line_icon!(
    LAPTOP,
    "laptop",
    r#"<rect x="5" y="5.5" width="14" height="10" rx="1.5"/><path d="M3 18.5h18"/>"#
);
line_icon!(
    INFO,
    "info",
    r#"<circle cx="12" cy="12" r="8.5"/><path d="M12 11v5M12 8h.01"/>"#
);
line_icon!(
    ACCESSIBILITY,
    "accessibility",
    r#"<circle cx="12" cy="4.5" r="1.5"/><path d="M5 8.5l7 1.5 7-1.5M12 10v4.5M12 14.5L9 20M12 14.5l3 5.5"/>"#
);
line_icon!(BLUETOOTH, "bluetooth", r#"<path d="M7 7l10 10-5 5V2l5 5L7 17"/>"#);
line_icon!(
    CHECKLIST,
    "checklist",
    r#"<path d="M4 6.5l1.5 1.5 2.5-2.5M4 12.5l1.5 1.5 2.5-2.5M4 18.5l1.5 1.5 2.5-2.5M11 7h9M11 13h9M11 19h9"/>"#
);
line_icon!(
    CALENDAR,
    "calendar",
    r#"<rect x="3.5" y="5" width="17" height="15" rx="2"/><path d="M3.5 10h17M8 3v4M16 3v4"/>"#
);
line_icon!(
    CONTACTS,
    "contacts",
    r#"<rect x="4" y="3.5" width="14" height="17" rx="2"/><circle cx="11" cy="10" r="2.5"/><path d="M7.5 17a3.5 3.5 0 0 1 7 0M20.5 7.5v2M20.5 14.5v2"/>"#
);
