use super::*;

const ADA: &str = "410FE041-5C4E-48DA-B4DE-04C15EA3DBAC:ABPerson";

fn entry(label: &str, value: &str) -> Entry {
    Entry {
        label: (!label.is_empty()).then(|| label.into()),
        value: value.into(),
    }
}

fn card(id: &str, name: &str) -> Card {
    Card {
        id: id.into(),
        name: name.into(),
        ..Card::default()
    }
}

fn service(access: OsAccess, cards: Vec<Card>) -> Service<Fixture> {
    Service::new(Fixture { access, cards })
}

#[test]
fn a_contact_carries_its_links_built_from_what_was_validated() {
    let contacts = service(
        OsAccess::Allowed,
        vec![Card {
            organization: Some("Analytical Engines".into()),
            emails: vec![entry("work", "ada@example.com")],
            phones: vec![entry("mobile", "+44 (20) 7946-0000")],
            ..card(ADA, "Ada Lovelace")
        }],
    );
    assert_eq!(
        contacts.get(ADA).unwrap(),
        Some(Contact {
            id: ADA.into(),
            name: "Ada Lovelace".into(),
            organization: Some("Analytical Engines".into()),
            emails: vec![Email {
                label: Some("work".into()),
                address: "ada@example.com".into(),
                url: "mailto:ada@example.com".into(),
            }],
            phones: vec![Phone {
                label: Some("mobile".into()),
                number: "+44 (20) 7946-0000".into(),
                url: "tel:+442079460000".into(),
                facetime: "facetime:+442079460000".into(),
            }],
            link: format!("addressbook://{ADA}"),
        })
    );
    let value = serde_json::to_value(contacts.get(ADA).unwrap()).unwrap();
    assert_eq!(value["phones"][0]["facetime"], "facetime:+442079460000");
    assert_eq!(value["organization"], "Analytical Engines");
}

#[test]
fn a_name_is_one_bounded_line_and_a_card_without_one_is_named_by_what_it_has() {
    let long = "A".repeat(MAX_NAME_BYTES + 10);
    let contacts = service(
        OsAccess::Allowed,
        vec![
            card("multi", "Grace\n\tHopper\u{7}"),
            card("long", &long),
            Card {
                organization: Some("Acme".into()),
                ..card("company", "")
            },
            Card {
                emails: vec![entry("", "nobody@example.com")],
                ..card("address", " ")
            },
            Card {
                phones: vec![entry("", "020 7946 0000")],
                ..card("number", "")
            },
            card("nameless", ""),
            Card {
                organization: Some("Self".into()),
                ..card("same", "Self")
            },
        ],
    );
    let page = contacts.list(&Start::default(), None, &|| false).unwrap();
    let names: Vec<_> = page
        .contacts
        .iter()
        .map(|contact| {
            (
                contact.id.as_str(),
                contact.name.len(),
                contact.organization.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        names,
        [
            ("multi", "Grace Hopper".len(), None),
            ("long", MAX_NAME_BYTES, None),
            ("company", 4, None),
            ("address", "nobody@example.com".len(), None),
            ("number", "020 7946 0000".len(), None),
            ("same", 4, None),
        ],
        "a card with nothing to name it by is left out, and an organisation that is the name isn't repeated"
    );
    assert_eq!(page.contacts[0].name, "Grace Hopper");
    assert_eq!(page.next, None);
}

#[test]
fn only_addresses_a_message_can_go_to_are_kept_and_nothing_can_add_to_the_message() {
    let contacts = service(
        OsAccess::Allowed,
        vec![Card {
            emails: [
                "ada@example.com",
                "  spaced@example.com  ",
                "first.last+tag@example.co.uk",
                "o'brien@example.com",
                "x?cc=y&body=z@example.com",
                "two@at@example.com",
                "a,b@example.com",
                "\"quoted\"@example.com",
                "no-at.example.com",
                "@example.com",
                "ada@localhost",
                "two words@example.com",
                "ada@example.com.",
                &format!("{}@example.com", "a".repeat(MAX_ADDRESS_BYTES)),
            ]
            .into_iter()
            .map(|address| entry("", address))
            .collect(),
            ..card(ADA, "Ada")
        }],
    );
    let emails: Vec<_> = contacts.get(ADA).unwrap().unwrap().emails;
    let urls: Vec<_> = emails.iter().map(|email| email.url.as_str()).collect();
    assert_eq!(
        urls,
        [
            "mailto:ada@example.com",
            "mailto:spaced@example.com",
            "mailto:first.last+tag@example.co.uk",
            "mailto:o%27brien@example.com",
            "mailto:x%3Fcc%3Dy%26body%3Dz@example.com",
        ]
    );
    assert_eq!(emails[1].address, "spaced@example.com");
}

#[test]
fn a_number_dials_all_its_digits_and_letters_but_no_extension_and_one_it_cant_dial_is_left_out() {
    let contacts = service(
        OsAccess::Allowed,
        vec![Card {
            phones: [
                "+1 (555) 010-9999",
                "555.010.9999 x42",
                "020 7946 0000;ext=1",
                "112",
                "12",
                "1-800-FLOWERS",
                "1-800-EXAMPLE",
                "+1 202 555 0142 ext. 12",
                "555 0100,,12",
                "++44 20",
                "555*67",
                "#31#",
                "123456789012345678901",
                &format!("555{}#", "-".repeat(61)),
                &format!("555{}", "-".repeat(MAX_NUMBER_BYTES)),
                "",
            ]
            .into_iter()
            .map(|number| entry("", number))
            .collect(),
            ..card(ADA, "Ada")
        }],
    );
    let phones: Vec<_> = contacts
        .get(ADA)
        .unwrap()
        .unwrap()
        .phones
        .into_iter()
        .map(|phone| phone.url)
        .collect();
    assert_eq!(
        phones,
        [
            "tel:+15550109999",
            "tel:5550109999",
            "tel:02079460000",
            "tel:112",
            "tel:18003569377",
            "tel:18003926753",
            "tel:+12025550142",
            "tel:5550100",
        ]
    );
}

#[test]
fn entries_and_labels_are_bounded() {
    let contacts = service(
        OsAccess::Allowed,
        vec![Card {
            emails: (0..MAX_ENTRIES + 4)
                .map(|index| entry(&"l".repeat(MAX_LABEL_BYTES * 2), &format!("a{index}@example.com")))
                .collect(),
            phones: (0..MAX_ENTRIES + 4)
                .map(|index| entry("home", &format!("555 01{index:02}")))
                .collect(),
            organization: Some("O".repeat(MAX_ORGANIZATION_BYTES * 2)),
            ..card(ADA, "Ada")
        }],
    );
    let contact = contacts.get(ADA).unwrap().unwrap();
    assert_eq!(contact.emails.len(), MAX_ENTRIES);
    assert_eq!(contact.phones.len(), MAX_ENTRIES);
    assert_eq!(contact.emails[0].label.as_ref().unwrap().len(), MAX_LABEL_BYTES);
    assert_eq!(contact.organization.unwrap().len(), MAX_ORGANIZATION_BYTES);
}

#[test]
fn ids_that_cant_go_into_a_link_are_refused_or_left_out() {
    let contacts = service(
        OsAccess::Allowed,
        vec![
            card("ok:ABPerson", "Ok"),
            card("bad/id", "Bad"),
            card("", "Empty"),
        ],
    );
    let ids: Vec<_> = contacts
        .list(&Start::default(), None, &|| false)
        .unwrap()
        .contacts
        .into_iter()
        .map(|contact| contact.id)
        .collect();
    assert_eq!(ids, ["ok:ABPerson"]);
    for id in ["", "bad/id", "a b", &"a".repeat(MAX_ID_BYTES + 1), "x?y"] {
        assert!(matches!(contacts.get(id), Err(ServiceError::Invalid(_))), "{id}");
    }
    assert_eq!(contacts.get("missing").unwrap(), None);
}

fn at(offset: usize) -> Start {
    Start { after: None, offset }
}

#[test]
fn pages_follow_on_after_the_last_contact_within_the_limit() {
    let cards: Vec<_> = (0..5)
        .map(|index| card(&format!("c{index}"), &format!("Contact {index}")))
        .collect();
    let contacts = service(OsAccess::Allowed, cards);
    let list = |start: &Start| contacts.list(start, Some(2), &|| false).unwrap();
    let first = list(&Start::default());
    assert_eq!(first.contacts.len(), 2);
    let next = first.next.unwrap();
    assert_eq!(
        next,
        Start {
            after: Some("c1".into()),
            offset: 2
        }
    );
    assert_eq!(list(&next).contacts[0].id, "c2");
    let last = list(&at(4));
    assert_eq!(last.contacts[0].id, "c4");
    assert_eq!(last.next, None);
    assert_eq!(list(&at(10)).contacts, []);
    for limit in [0, MAX_CONTACTS + 1] {
        assert!(matches!(
            contacts.list(&Start::default(), Some(limit), &|| false),
            Err(ServiceError::Invalid(_))
        ));
    }
    assert!(matches!(
        contacts.list(
            &Start {
                after: Some("a/b".into()),
                offset: 0
            },
            None,
            &|| false
        ),
        Err(ServiceError::Invalid(_))
    ));
}

#[test]
fn contacts_added_or_removed_before_the_last_one_read_move_nothing_after_it() {
    let names = |cards: &[&str]| cards.iter().map(|id| card(id, id)).collect::<Vec<_>>();
    let before = service(OsAccess::Allowed, names(&["a", "b", "c", "d", "e"]));
    let next = before
        .list(&Start::default(), Some(2), &|| false)
        .unwrap()
        .next
        .unwrap();
    let ids = |contacts: &Service<Fixture>, start: &Start| -> Vec<String> {
        contacts
            .list(start, Some(2), &|| false)
            .unwrap()
            .contacts
            .into_iter()
            .map(|contact| contact.id)
            .collect()
    };
    // Synced while the list was read: one added at the top, one before `b` removed.
    let synced = service(OsAccess::Allowed, names(&["0", "b", "c", "d", "e"]));
    assert_eq!(ids(&synced, &next), ["c", "d"], "nothing skipped or listed twice");
    // `b` itself removed: the next one has taken its place.
    let removed = service(OsAccess::Allowed, names(&["a", "c", "d", "e"]));
    assert_eq!(ids(&removed, &next), ["c", "d"]);
}

#[test]
fn a_read_that_must_stop_ends_without_a_page() {
    let contacts = service(OsAccess::Allowed, vec![card("a", "A"), card("b", "B")]);
    assert!(matches!(
        contacts.list(&Start::default(), None, &|| true),
        Err(ServiceError::Failed(_))
    ));
}

#[test]
fn reads_without_access_return_structured_errors_and_never_reach_a_card() {
    struct Unasked(OsAccess);
    impl Contacts for Unasked {
        fn access(&self) -> OsAccess {
            self.0
        }
        fn each(&self, _: &mut dyn FnMut(Card) -> bool) -> Result<(), ServiceError> {
            panic!("read contacts without access")
        }
        fn card(&self, _: &str) -> Result<Option<Card>, ServiceError> {
            panic!("read a contact without access")
        }
    }
    for (access, expected) in [
        (
            OsAccess::NotDetermined,
            ServiceError::NeedsPermission(OsPermission::Contacts),
        ),
        (
            OsAccess::Denied,
            ServiceError::PermissionDenied(OsPermission::Contacts),
        ),
        (
            OsAccess::Restricted,
            ServiceError::PermissionRestricted(OsPermission::Contacts),
        ),
    ] {
        let contacts = Service::new(Unasked(access));
        assert_eq!(
            contacts.list(&Start::default(), None, &|| false),
            Err(expected.clone())
        );
        assert_eq!(contacts.get(ADA), Err(expected));
    }
    let needs = serde_json::to_value(ServiceError::NeedsPermission(OsPermission::Contacts)).unwrap();
    assert_eq!(needs["code"], "needs-permission");
    assert_eq!(needs["permission"], "contacts");
}

#[test]
fn a_page_stops_at_its_text_budget_and_the_next_starts_where_it_stopped() {
    let long = |index: usize| Card {
        organization: Some("O".repeat(MAX_ORGANIZATION_BYTES)),
        emails: (0..MAX_ENTRIES)
            .map(|entry| self::entry("", &format!("{}{index}x{entry}@example.com", "a".repeat(200))))
            .collect(),
        ..card(&format!("c{index}"), &"N".repeat(MAX_NAME_BYTES))
    };
    let contacts = service(OsAccess::Allowed, (0..MAX_CONTACTS).map(long).collect());
    let first = contacts
        .list(&Start::default(), Some(MAX_CONTACTS), &|| false)
        .unwrap();
    let held = first.contacts.len();
    assert!(held > 0 && held < MAX_CONTACTS, "{held}");
    assert!(first.contacts.iter().map(Contact::text_bytes).sum::<usize>() <= MAX_PAGE_TEXT_BYTES);
    assert!(
        serde_json::to_vec(&first).unwrap().len() < 2 * MAX_PAGE_TEXT_BYTES,
        "the reply fits well inside the bridge's"
    );
    let next = first.next.unwrap();
    assert_eq!(next.offset, held);
    let second = contacts.list(&next, Some(MAX_CONTACTS), &|| false).unwrap();
    assert_eq!(second.contacts[0].id, format!("c{held}"));
}

#[test]
fn a_page_of_cards_that_are_all_left_out_moves_past_them() {
    let mut cards: Vec<_> = (0..5).map(|index| card(&format!("blank{index}"), "")).collect();
    cards.push(card("named", "Named"));
    let contacts = service(OsAccess::Allowed, cards);
    let first = contacts.list(&Start::default(), Some(5), &|| false).unwrap();
    assert!(first.contacts.is_empty());
    let next = first.next.unwrap();
    assert_eq!(
        next,
        Start {
            after: None,
            offset: 5
        }
    );
    let second = contacts.list(&next, Some(5), &|| false).unwrap();
    assert_eq!(second.contacts[0].id, "named");
}
