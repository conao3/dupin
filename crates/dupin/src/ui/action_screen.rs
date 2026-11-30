use std::sync::atomic::Ordering;

use dupin_core::{Intent, ItemAction, Session};
use rune::{Key, KeyEvent, TextEdit, Tx};

use super::{ICON_SIZE, Ui};

pub const SEND_TO: &str = "Send to…";

/// Leave out the actions whose condition doesn't hold now: an app's that need it running, by
/// `running`, or pinned or not, by `pinned`, which is `None` while pins show nowhere. They are
/// checked as the action screen opens, never as rows are built.
fn offered(
    actions: &mut Vec<ItemAction>,
    running: impl Fn(&std::path::Path) -> bool,
    pinned: Option<impl Fn(&std::path::Path) -> bool>,
) {
    actions.retain(|action| match action.condition() {
        None => true,
        Some(dupin_core::Condition::Running(path)) => running(path),
        Some(dupin_core::Condition::Pinned(path)) => pinned.as_ref().is_some_and(|pinned| pinned(path)),
        Some(dupin_core::Condition::Unpinned(path)) => pinned.as_ref().is_some_and(|pinned| !pinned(path)),
    });
}

pub struct ActionScreen {
    pub key: String,
    pub item: dupin_core::Item,
    filter: Filter,
    pub stage: ActionStage,
}

/// What is typed to narrow one stage's list, and the selected row among those it finds.
#[derive(Clone, Debug)]
pub struct Filter {
    pub query: TextEdit,
    pub selected: usize,
}

impl Default for Filter {
    fn default() -> Self {
        Self {
            query: TextEdit::new(""),
            selected: 0,
        }
    }
}

/// A row the filter finds: its place in the unfiltered list, and the characters of its title
/// that matched.
#[derive(Debug, PartialEq, Eq)]
pub struct Found {
    pub index: usize,
    pub matched: Vec<usize>,
}

impl Filter {
    /// The rows found among `titles`, the best match first; every one in order while nothing
    /// is typed.
    fn find<'a>(&self, titles: impl IntoIterator<Item = &'a str>) -> Vec<Found> {
        let titles = titles.into_iter().enumerate();
        if self.query.text.trim().is_empty() {
            return titles
                .map(|(index, _)| Found {
                    index,
                    matched: Vec::new(),
                })
                .collect();
        }
        let mut found: Vec<_> = titles
            .filter_map(|(index, title)| Some((index, dupin_core::fuzzy::score(&self.query.text, title)?)))
            .collect();
        found.sort_by_key(|(_, found)| std::cmp::Reverse(found.score));
        found
            .into_iter()
            .map(|(index, found)| Found {
                index,
                matched: found.positions,
            })
            .collect()
    }
}

#[derive(Clone, Debug)]
pub enum ApplicationState {
    Loading,
    Ready(Vec<dupin_mac::workspace::Application>),
    Failed(String),
}

#[derive(Clone, Debug)]
pub enum ActionStage {
    List,
    Applications {
        parent: String,
        token: u64,
        state: ApplicationState,
        filter: Filter,
    },
    Receivers {
        actions: Vec<ItemAction>,
        filter: Filter,
    },
    Confirm {
        action_id: String,
        selected: usize,
        from_list: bool,
    },
}

#[derive(Debug, PartialEq, Eq)]
enum ActionKey {
    Stay,
    /// Left to the filter field.
    Edit,
    Back,
    Run(String, String),
    Confirm,
    Choice(usize),
    SendTo,
    Receive(usize),
}

impl ActionScreen {
    /// The screen for the row `item`, whose result key is `key`, listing what its kind doesn't
    /// hide; asking to confirm `confirmation` opens on that action's prompt, as Enter does on
    /// an action that needs one, hidden or not.
    fn new(key: String, mut item: dupin_core::Item, confirmation: Option<String>) -> Option<Self> {
        item.actions
            .retain(|action| action.is_listed() || confirmation.as_ref() == Some(&action.id));
        let stage = if let Some(action_id) = confirmation {
            item.item_action(&action_id)?;
            crate::trace::action_screen("confirm");
            ActionStage::Confirm {
                action_id,
                selected: 0,
                from_list: false,
            }
        } else {
            ActionStage::List
        };
        Some(Self {
            key,
            item,
            filter: Filter::default(),
            stage,
        })
    }

    fn accept_applications(
        &mut self,
        key: &str,
        token: u64,
        result: Result<Vec<dupin_mac::workspace::Application>, String>,
    ) -> bool {
        if self.key != key {
            return false;
        }
        let ActionStage::Applications {
            token: current,
            state,
            ..
        } = &mut self.stage
        else {
            return false;
        };
        if *current != token {
            return false;
        }
        *state = match result {
            Ok(apps) => ApplicationState::Ready(apps),
            Err(error) => ApplicationState::Failed(error),
        };
        true
    }

    /// What narrows the stage's list; a confirmation has none.
    pub fn filter(&self) -> Option<&Filter> {
        match &self.stage {
            ActionStage::List => Some(&self.filter),
            ActionStage::Applications { filter, .. } | ActionStage::Receivers { filter, .. } => Some(filter),
            ActionStage::Confirm { .. } => None,
        }
    }

    pub(super) fn filter_mut(&mut self) -> Option<&mut Filter> {
        match &mut self.stage {
            ActionStage::List => Some(&mut self.filter),
            ActionStage::Applications { filter, .. } | ActionStage::Receivers { filter, .. } => Some(filter),
            ActionStage::Confirm { .. } => None,
        }
    }

    /// The titles of the rows the stage lists before its filter.
    fn titles(&self) -> Vec<&str> {
        match &self.stage {
            ActionStage::List => self
                .item
                .actions
                .iter()
                .map(|action| action.title.as_str())
                .chain((!self.item.payload.is_empty()).then_some(SEND_TO))
                .collect(),
            ActionStage::Applications {
                state: ApplicationState::Ready(apps),
                ..
            } => apps.iter().map(|app| app.name.as_str()).collect(),
            ActionStage::Receivers { actions, .. } => {
                actions.iter().map(|action| action.title.as_str()).collect()
            }
            ActionStage::Applications { .. } | ActionStage::Confirm { .. } => Vec::new(),
        }
    }

    /// The rows the stage shows, in order.
    pub fn found(&self) -> Vec<Found> {
        self.filter()
            .map(|filter| filter.find(self.titles()))
            .unwrap_or_default()
    }

    /// Select the row at `index` of the unfiltered list, if the filter finds it.
    fn select(&mut self, index: usize) {
        if let Some(selected) = self.found().iter().position(|found| found.index == index)
            && let Some(filter) = self.filter_mut()
        {
            filter.selected = selected;
        }
    }

    /// Replace the Send to… rows, which web searches join while they are shown, without moving
    /// the selection off its row.
    fn replace_receivers(&mut self, next: Vec<ItemAction>) {
        let found = self.found();
        let ActionStage::Receivers { actions, filter } = &mut self.stage else {
            return;
        };
        let selected = found
            .get(filter.selected)
            .map(|found| actions[found.index].id.clone());
        *actions = next;
        if let Some(index) = actions
            .iter()
            .position(|action| Some(&action.id) == selected.as_ref())
        {
            self.select(index);
        }
    }

    fn selected_index(&self) -> usize {
        match &self.stage {
            ActionStage::Confirm { selected, .. } => *selected,
            _ => self.filter().map_or(0, |filter| filter.selected),
        }
    }

    fn back(&mut self) -> ActionKey {
        if matches!(
            self.stage,
            ActionStage::List | ActionStage::Confirm { from_list: false, .. }
        ) {
            return ActionKey::Back;
        }
        self.stage = ActionStage::List;
        crate::trace::action_screen("list");
        ActionKey::Stay
    }

    fn key(&mut self, ev: &KeyEvent, repeat: bool) -> ActionKey {
        let key = &ev.key;
        if matches!(key, Key::Enter) && repeat {
            return ActionKey::Stay;
        }
        if matches!(key, Key::Escape) {
            return self.back();
        }
        if let ActionStage::Confirm { selected, .. } = &mut self.stage {
            match key {
                Key::Left => return self.back(),
                Key::Up => *selected = 0,
                Key::Down => *selected = 1,
                Key::Enter if *selected == 1 => return ActionKey::Confirm,
                Key::Enter => return self.back(),
                _ => {}
            }
            return ActionKey::Stay;
        }
        let found = self.found();
        let Some(filter) = self.filter_mut() else {
            return ActionKey::Stay;
        };
        if filter.query.is_composing() {
            return ActionKey::Edit;
        }
        let mods = ev.mods;
        match key {
            // A held key that reaches the start stops there rather than leave the screen and
            // go on to edit the search.
            Key::Left if !(mods.cmd || mods.ctrl || mods.alt || mods.shift) => {
                let query = &filter.query;
                if query.anchor != 0 || query.focus != 0 {
                    ActionKey::Edit
                } else if repeat {
                    ActionKey::Stay
                } else {
                    self.back()
                }
            }
            Key::Backspace if filter.query.text.is_empty() => {
                if repeat {
                    ActionKey::Stay
                } else {
                    self.back()
                }
            }
            Key::Up => {
                filter.selected = filter.selected.saturating_sub(1);
                ActionKey::Stay
            }
            Key::Down => {
                filter.selected = (filter.selected + 1).min(found.len().saturating_sub(1));
                ActionKey::Stay
            }
            Key::Enter => {
                let Some(index) = found.get(filter.selected).map(|found| found.index) else {
                    return ActionKey::Stay;
                };
                match &self.stage {
                    ActionStage::Applications { .. } => ActionKey::Choice(index),
                    ActionStage::Receivers { .. } => ActionKey::Receive(index),
                    _ => match self.item.actions.get(index) {
                        Some(action) => ActionKey::Run(self.key.clone(), action.id.clone()),
                        None => ActionKey::SendTo,
                    },
                }
            }
            Key::Tab | Key::Command('k') => ActionKey::Stay,
            Key::Text(text) if mods.ctrl && text.eq_ignore_ascii_case("k") => ActionKey::Stay,
            _ => ActionKey::Edit,
        }
    }

    pub(super) fn is_current(&self, session: &Session) -> bool {
        session
            .items()
            .iter()
            .enumerate()
            .any(|(index, _)| session.result_key(index) == self.key)
    }
}

impl Ui {
    pub(super) fn show_action_screen(&mut self, id: String, confirmation: Option<String>, tx: &mut Tx) {
        let Some(item) = self
            .session
            .items()
            .iter()
            .enumerate()
            .find_map(|(i, item)| (self.session.result_key(i) == id).then_some(item))
        else {
            return;
        };
        let mut item = item.clone();
        if item.actions.iter().any(|action| action.condition().is_some()) {
            let running = std::cell::OnceCell::new();
            let pinned = self.apps_provider.pinned();
            offered(
                &mut item.actions,
                |path| {
                    dupin_mac::running_apps::is_running(
                        running.get_or_init(crate::features::apps::running),
                        path,
                    )
                },
                self.pins_shown
                    .then_some(|path: &std::path::Path| pinned.iter().any(|pin| pin == path)),
            );
        }
        if let Some(screen) = ActionScreen::new(id, item, confirmation) {
            self.action_screen = Some(screen);
            tx.focus("query", false);
        }
    }

    pub fn actions(&mut self, id: &str, tx: &mut Tx) {
        if self.picker.is_some() {
            return;
        }
        if self.session.select_key(id) {
            let effects = self.session.intent(Intent::Actions).unwrap_or_default();
            self.apply(effects, tx);
        }
    }

    pub fn action_back(&mut self, tx: &mut Tx) {
        if let Some(screen) = &mut self.action_screen {
            if screen.back() == ActionKey::Back {
                self.action_screen = None;
            }
            tx.focus("query", false);
        }
    }

    /// What was typed narrows the action screen's list to its best match.
    pub(super) fn filter_edited(&mut self, tx: &mut Tx) -> bool {
        let Some(filter) = self.action_screen.as_mut().and_then(ActionScreen::filter_mut) else {
            return false;
        };
        filter.selected = 0;
        tx.scroll_into_view("action-0");
        tx.instant();
        true
    }

    pub fn pick_action(&mut self, key: &str, action: &str, tx: &mut Tx) {
        let Some(screen) = self
            .action_screen
            .as_ref()
            .filter(|screen| screen.key == key && screen.is_current(&self.session))
        else {
            return;
        };
        let Some(item_action) = screen.item.item_action(action) else {
            return;
        };
        if !matches!(screen.stage, ActionStage::List) {
            return;
        }
        let selected = screen
            .item
            .actions
            .iter()
            .position(|candidate| candidate.id == action)
            .unwrap();
        if let Some(dupin_core::Action::ChooseApplication(path)) = screen.item.action(action) {
            let path = path.clone();
            self.next_lookup += 1;
            let token = self.next_lookup;
            let screen = self.action_screen.as_mut().unwrap();
            screen.select(selected);
            screen.stage = ActionStage::Applications {
                parent: action.into(),
                token,
                state: ApplicationState::Loading,
                filter: Filter::default(),
            };
            crate::trace::action_screen("applications loading");
            let me = self.me.clone();
            let key = key.to_owned();
            let running = self.running.clone();
            running.fetch_add(1, Ordering::AcqRel);
            std::thread::spawn(move || {
                let result = dupin_mac::workspace::applications_for(&path);
                me.update(move |ui, _| ui.applications_found(&key, token, result));
                running.fetch_sub(1, Ordering::AcqRel);
            });
        } else if item_action.confirmation().is_some() {
            let screen = self.action_screen.as_mut().unwrap();
            screen.select(selected);
            screen.stage = ActionStage::Confirm {
                action_id: action.into(),
                selected: 0,
                from_list: true,
            };
            crate::trace::action_screen("confirm");
        } else {
            self.action_screen = None;
            let effects = self.session.run_key_action(key, action);
            self.apply(effects, tx);
        }
    }

    fn applications_found(
        &mut self,
        key: &str,
        token: u64,
        result: Result<Vec<dupin_mac::workspace::Application>, String>,
    ) {
        let Some(screen) = self
            .action_screen
            .as_mut()
            .filter(|screen| screen.key == key && screen.is_current(&self.session))
        else {
            return;
        };
        if !screen.accept_applications(key, token, result) {
            return;
        }
        if let (
            ActionStage::Applications {
                state: ApplicationState::Ready(apps),
                ..
            },
            Some(cache),
        ) = (&screen.stage, &self.icon_cache)
        {
            for app in apps {
                self.icons
                    .entry(dupin_core::Icon::File(app.path.clone()))
                    .or_insert_with(|| cache.app_icon(&app.path, ICON_SIZE));
            }
        }
        crate::trace::action_screen(
            if matches!(
                screen.stage,
                ActionStage::Applications {
                    state: ApplicationState::Ready(_),
                    ..
                }
            ) {
                "applications ready"
            } else {
                "applications failed"
            },
        );
    }

    fn confirm_action(&mut self, tx: &mut Tx) {
        let Some(screen) = &self.action_screen else { return };
        let ActionStage::Confirm {
            action_id,
            selected: 1,
            ..
        } = &screen.stage
        else {
            return;
        };
        let effects = self.session.run_confirmed_key_action(&screen.key, action_id);
        self.action_screen = None;
        self.apply(effects, tx);
    }

    pub fn select_confirmation(&mut self, selected: usize, tx: &mut Tx) {
        if let Some(screen) = &mut self.action_screen
            && let ActionStage::Confirm { selected: index, .. } = &mut screen.stage
        {
            *index = selected.min(1);
            if selected == 0 {
                self.action_back(tx);
            } else {
                self.confirm_action(tx);
            }
        }
    }

    pub fn pick_application(&mut self, index: usize, tx: &mut Tx) {
        let Some(screen) = &self.action_screen else { return };
        let ActionStage::Applications {
            parent,
            state: ApplicationState::Ready(apps),
            ..
        } = &screen.stage
        else {
            return;
        };
        let Some(app) = apps.get(index) else { return };
        let Some(dupin_core::Action::ChooseApplication(path)) = screen.item.action(parent) else {
            return;
        };
        let effects = self.session.run_key_choice(
            &screen.key,
            parent,
            dupin_core::Action::OpenWith {
                path: path.clone(),
                application: app.path.clone(),
            },
        );
        self.action_screen = None;
        self.apply(effects, tx);
    }

    pub fn show_receivers(&mut self, tx: &mut Tx) {
        let Some(screen) = self
            .action_screen
            .as_mut()
            .filter(|screen| matches!(screen.stage, ActionStage::List) && screen.is_current(&self.session))
        else {
            return;
        };
        let web = self.web.read().unwrap().clone();
        let held = web.held();
        let actions = crate::receivers::for_payload(
            &self.kinds,
            &screen.item.payload,
            held.as_deref().unwrap_or_default(),
        );
        if actions.is_empty() {
            return;
        }
        screen.select(screen.item.actions.len());
        screen.stage = ActionStage::Receivers {
            actions,
            filter: Filter::default(),
        };
        crate::trace::action_screen("receivers");
        tx.scroll_into_view("action-0");
        if held.is_some() || screen.item.payload.nonblank_text().is_none() {
            return;
        }
        // The catalogues aren't loaded, are being filled, or were loaded for other settings, so
        // their web searches join the list once a package has answered, as typing waits for them.
        let key = screen.key.clone();
        let me = self.me.clone();
        let running = self.running.clone();
        running.fetch_add(1, Ordering::AcqRel);
        std::thread::spawn(move || {
            let searches = web.searches(crate::extensions::deadline_in(crate::extensions::QUERY_DEADLINE));
            me.update(move |ui, _| ui.web_receivers_found(&key, &web, &searches));
            running.fetch_sub(1, Ordering::AcqRel);
        });
    }

    fn web_receivers_found(
        &mut self,
        key: &str,
        web: &crate::web::WebSearches,
        searches: &[(dupin_core::Item, dupin_js_runtime::web_search::WebSearch)],
    ) {
        if *self.web.read().unwrap() != *web {
            return;
        }
        let Some(screen) = self
            .action_screen
            .as_mut()
            .filter(|screen| screen.key == key && screen.is_current(&self.session))
        else {
            return;
        };
        if matches!(screen.stage, ActionStage::Receivers { .. }) {
            let actions = crate::receivers::for_payload(&self.kinds, &screen.item.payload, searches);
            screen.replace_receivers(actions);
            crate::trace::action_screen("receivers with web searches");
        }
    }

    pub fn pick_receiver(&mut self, index: usize, tx: &mut Tx) {
        let Some(screen) = &self.action_screen else { return };
        let ActionStage::Receivers { actions, .. } = &screen.stage else {
            return;
        };
        let Some(action) = actions.get(index) else { return };
        let effects = self
            .session
            .run_key_receiver(&screen.key, &screen.item.payload, action.clone());
        self.apply(effects, tx);
    }

    /// Whether the open action screen takes the key or leaves it to the field; `None` without
    /// one.
    pub(super) fn action_screen_key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> Option<bool> {
        let screen = self.action_screen.as_mut()?;
        match screen.key(ev, tx.key_repeat()) {
            ActionKey::Edit => return Some(false),
            ActionKey::Back => {
                self.action_screen = None;
                tx.focus("query", false);
            }
            ActionKey::Run(key, action) => self.pick_action(&key, &action, tx),
            ActionKey::Confirm => self.confirm_action(tx),
            ActionKey::Choice(index) => self.pick_application(index, tx),
            ActionKey::SendTo => self.show_receivers(tx),
            ActionKey::Receive(index) => self.pick_receiver(index, tx),
            ActionKey::Stay => {
                if screen.filter().is_some() {
                    tx.focus("query", false);
                }
                tx.scroll_into_view(format!("action-{}", screen.selected_index()));
            }
        }
        Some(true)
    }
}

#[cfg(test)]
mod action_screen_tests {
    use super::*;
    use dupin_core::{
        Action, CommandId, CommandRegistry, CommandSpec, Delivery, Effect, History, Item, QueryPresentation,
    };
    use std::assert_matches;
    use std::path::PathBuf;

    fn press(screen: &mut ActionScreen, key: Key, repeat: bool) -> ActionKey {
        let mods = Default::default();
        screen.key(&KeyEvent { key, mods }, repeat)
    }

    fn type_filter(screen: &mut ActionScreen, text: &str) {
        let filter = screen.filter_mut().unwrap();
        filter.query.replace_text(text);
        filter.selected = 0;
    }

    fn shown(screen: &ActionScreen) -> Vec<&str> {
        let titles = screen.titles();
        screen.found().iter().map(|found| titles[found.index]).collect()
    }

    #[test]
    fn typing_narrows_the_actions_and_enter_runs_the_best_match() {
        let (_, mut screen) = fixture();
        assert_eq!(shown(&screen).len(), 3);
        type_filter(&mut screen, "rev");
        assert_eq!(shown(&screen), ["Reveal in Finder"]);
        assert_eq!(screen.found()[0].matched, [0, 1, 2]);
        assert_eq!(press(&mut screen, Key::Down, false), ActionKey::Stay);
        assert_eq!(
            screen.filter.selected, 0,
            "the selection stays among the rows found"
        );
        assert_eq!(
            press(&mut screen, Key::Enter, false),
            ActionKey::Run(screen.key.clone(), "reveal".into())
        );
        type_filter(&mut screen, "send");
        assert_eq!(press(&mut screen, Key::Enter, false), ActionKey::SendTo);
        type_filter(&mut screen, "zzz");
        assert!(shown(&screen).is_empty());
        assert_eq!(press(&mut screen, Key::Enter, false), ActionKey::Stay);
    }

    #[test]
    fn each_stage_has_its_own_filter_and_back_restores_the_one_before() {
        let (_, mut screen) = fixture();
        type_filter(&mut screen, "send");
        screen.stage = ActionStage::Receivers {
            actions: crate::receivers::for_payload(&dupin_mac::kinds::native(), &screen.item.payload, &[]),
            filter: Filter::default(),
        };
        type_filter(&mut screen, "copy");
        assert_eq!(shown(&screen), ["Copy path"]);
        assert_eq!(press(&mut screen, Key::Escape, false), ActionKey::Stay);
        assert_eq!(shown(&screen), [SEND_TO]);
        assert_eq!(screen.filter.query.text, "send");
    }

    #[test]
    fn back_keys_edit_the_filter_first_and_a_held_one_never_leaves() {
        for key in [Key::Left, Key::Backspace] {
            let (_, mut screen) = fixture();
            type_filter(&mut screen, "re");
            assert_eq!(press(&mut screen, key.clone(), false), ActionKey::Edit);
            type_filter(&mut screen, "");
            assert_eq!(press(&mut screen, key.clone(), true), ActionKey::Stay);
            assert_eq!(press(&mut screen, key, false), ActionKey::Back);
        }
    }

    #[test]
    fn rows_that_join_send_to_leave_the_selected_one_selected() {
        let (_, mut screen) = fixture();
        let action =
            |id: &str, title: &str| dupin_core::ItemAction::new(id, title, Action::Open("/fixture".into()));
        screen.stage = ActionStage::Receivers {
            actions: vec![action("copy", "Duplicate copy")],
            filter: Filter::default(),
        };
        type_filter(&mut screen, "copy");
        screen.replace_receivers(vec![
            action("copy", "Duplicate copy"),
            action("web", "Copy search"),
        ]);
        assert_eq!(shown(&screen), ["Copy search", "Duplicate copy"]);
        assert_eq!(press(&mut screen, Key::Enter, false), ActionKey::Receive(0));
    }

    #[test]
    fn enter_never_bypasses_cancel_and_repeats_never_confirm() {
        let (_, mut screen) = fixture();
        screen.item.actions.push(
            dupin_core::ItemAction::new("trash", "Trash", Action::Trash("/fixture".into()))
                .confirm("Trash?", "Trash")
                .consumes(),
        );
        screen.filter.selected = screen.item.actions.len() - 1;
        for _ in 0..50 {
            let action = press(&mut screen, Key::Enter, false);
            assert_ne!(action, ActionKey::Confirm);
            if matches!(action, ActionKey::Run(_, _)) {
                screen.stage = ActionStage::Confirm {
                    action_id: "trash".into(),
                    selected: 0,
                    from_list: true,
                };
            }
        }
        screen.stage = ActionStage::Confirm {
            action_id: "trash".into(),
            selected: 0,
            from_list: true,
        };
        press(&mut screen, Key::Down, false);
        assert_eq!(press(&mut screen, Key::Enter, true), ActionKey::Stay);
        assert_eq!(press(&mut screen, Key::Enter, false), ActionKey::Confirm);
    }

    #[test]
    fn substage_back_and_late_application_replies_keep_the_original_action() {
        let (_, mut screen) = fixture();
        screen.filter.selected = 1;
        for stage in [
            ActionStage::Confirm {
                action_id: "trash".into(),
                selected: 0,
                from_list: true,
            },
            ActionStage::Applications {
                parent: "choose".into(),
                token: 8,
                state: ApplicationState::Loading,
                filter: Filter::default(),
            },
        ] {
            screen.stage = stage;
            assert_eq!(press(&mut screen, Key::Left, false), ActionKey::Stay);
            assert_matches!(screen.stage, ActionStage::List);
            assert_eq!(screen.filter.selected, 1);
        }
        screen.stage = ActionStage::Applications {
            parent: "choose".into(),
            token: 8,
            state: ApplicationState::Loading,
            filter: Filter::default(),
        };
        assert!(!screen.accept_applications("old-key", 8, Ok(vec![])));
        let key = screen.key.clone();
        assert!(!screen.accept_applications(&key, 7, Err("old failure".into())));
        assert!(screen.accept_applications(&key, 8, Ok(vec![])));
        assert_eq!(press(&mut screen, Key::Enter, false), ActionKey::Stay);
        assert!(screen.accept_applications(&key, 8, Err("Lookup failed".into())));
        assert_matches!(
            &screen.stage, ActionStage::Applications { state: ApplicationState::Failed(error), .. } if error == "Lookup failed"
        );
    }

    fn fixture() -> (Session, ActionScreen) {
        fixture_with(Item::path(
            PathBuf::from("/fixture/example"),
            "Example".into(),
            vec![],
        ))
    }

    fn fixture_with(item: Item) -> (Session, ActionScreen) {
        let origin = CommandId::new("sample.search").unwrap();
        let mut registry = CommandRegistry::new(origin.clone(), None);
        registry
            .register(CommandSpec::new(
                origin.clone(),
                10,
                QueryPresentation {
                    placeholder: "Search".into(),
                    chip: None,
                    empty_hint: None,
                    no_results_hint: None,
                    show_searching: false,
                    backdrop: 0.0,
                },
            ))
            .unwrap();
        let mut session = Session::new(History::default(), registry).unwrap();
        let effects = session.set_query("example");
        let generation = effects
            .iter()
            .find_map(|effect| match effect {
                Effect::Search { generation, .. } => Some(*generation),
                _ => None,
            })
            .unwrap();
        session.deliver_from(
            origin,
            Delivery::Batch {
                generation,
                items: vec![item],
            },
        );
        session.intent(Intent::Actions);
        let screen = ActionScreen {
            key: session.result_key(0),
            item: session.items()[0].clone(),
            filter: Filter::default(),
            stage: ActionStage::List,
        };
        (session, screen)
    }

    #[test]
    fn an_action_that_needs_its_app_running_is_offered_only_while_it_runs() {
        use dupin_core::{Action, Condition, ItemAction};
        let safari = PathBuf::from("/Applications/Safari.app");
        let actions = || {
            vec![
                ItemAction::new("open", "Open", Action::Open(safari.clone())),
                ItemAction::new("hide", "Hide", Action::Open(safari.clone()))
                    .when(Condition::Running(safari.clone())),
            ]
        };
        let ids = |actions: Vec<ItemAction>| actions.into_iter().map(|action| action.id).collect::<Vec<_>>();
        let mut running = actions();
        offered(
            &mut running,
            |path| path == safari,
            Some(|_: &std::path::Path| false),
        );
        assert_eq!(ids(running), ["open", "hide"]);
        let mut quit = actions();
        offered(&mut quit, |_| false, Some(|_: &std::path::Path| false));
        assert_eq!(ids(quit), ["open"]);
    }

    #[test]
    fn an_app_offers_pin_or_unpin_by_whether_it_is_pinned_only_while_pins_show() {
        use dupin_core::{Action, Condition, ItemAction};
        let safari = PathBuf::from("/Applications/Safari.app");
        let actions = || {
            vec![
                ItemAction::new("pin", "Pin", Action::Open(safari.clone()))
                    .when(Condition::Unpinned(safari.clone())),
                ItemAction::new("unpin", "Unpin", Action::Open(safari.clone()))
                    .when(Condition::Pinned(safari.clone())),
            ]
        };
        let ids = |actions: Vec<ItemAction>| actions.into_iter().map(|action| action.id).collect::<Vec<_>>();
        let mut pinned = actions();
        offered(
            &mut pinned,
            |_| false,
            Some(|path: &std::path::Path| path == safari),
        );
        assert_eq!(ids(pinned), ["unpin"]);
        let mut unpinned = actions();
        offered(&mut unpinned, |_| false, Some(|_: &std::path::Path| false));
        assert_eq!(ids(unpinned), ["pin"]);
        let mut hidden = actions();
        offered(&mut hidden, |_| false, None::<fn(&std::path::Path) -> bool>);
        assert!(hidden.is_empty());
    }

    #[test]
    fn keyboard_navigation_is_bounded_and_runs_the_captured_key() {
        let (_, mut screen) = fixture();
        press(&mut screen, Key::Up, false);
        assert_eq!(screen.filter.selected, 0);
        for _ in 0..10 {
            press(&mut screen, Key::Down, false);
        }
        assert_eq!(screen.filter.selected, 2);
        press(&mut screen, Key::Up, false);
        assert_eq!(
            press(&mut screen, Key::Enter, false),
            ActionKey::Run(screen.key.clone(), "reveal".into())
        );
        assert_eq!(press(&mut screen, Key::Text("x".into()), false), ActionKey::Edit);
    }

    #[test]
    fn cancel_returns_without_changing_search_or_selection() {
        let (session, mut screen) = fixture();
        let before = (
            session.query().to_owned(),
            session.selected(),
            session.result_key(0),
        );
        for key in [Key::Left, Key::Escape, Key::Enter] {
            screen.stage = ActionStage::Confirm {
                action_id: "restart".into(),
                selected: 0,
                from_list: false,
            };
            assert_eq!(press(&mut screen, key, false), ActionKey::Back);
            assert_eq!(
                (
                    session.query().to_owned(),
                    session.selected(),
                    session.result_key(0)
                ),
                before
            );
        }
    }

    #[test]
    fn generation_changes_and_reset_make_captured_actions_inert() {
        for reset in [false, true] {
            let (mut session, screen) = fixture();
            assert!(screen.is_current(&session));
            if reset {
                session.reset();
            } else {
                session.set_query("another");
            }
            assert!(!screen.is_current(&session));
            assert!(session.run_key_action(&screen.key, "open").is_empty());
        }
    }

    #[test]
    fn enter_uses_the_selected_action_without_running_external_effects() {
        let (mut session, mut screen) = fixture();
        screen.filter.selected = 1;
        let ActionKey::Run(key, action) = press(&mut screen, Key::Enter, false) else {
            panic!("expected action")
        };
        let effects = session.run_key_action(&key, &action);
        assert!(
            effects.iter().any(
                |effect| matches!(effect, Effect::Run(Action::Reveal(path)) if path == std::path::Path::new("/fixture/example"))
            )
        );
    }

    #[test]
    fn send_to_navigation_preserves_the_parent_selection() {
        let (_, mut screen) = fixture();
        screen.filter.selected = screen.item.actions.len();
        assert_eq!(press(&mut screen, Key::Enter, false), ActionKey::SendTo);
        screen.stage = ActionStage::Receivers {
            actions: crate::receivers::for_payload(&dupin_mac::kinds::native(), &screen.item.payload, &[]),
            filter: Filter::default(),
        };
        assert_eq!(press(&mut screen, Key::Enter, true), ActionKey::Stay);
        press(&mut screen, Key::Down, false);
        assert_eq!(press(&mut screen, Key::Enter, false), ActionKey::Receive(1));
        assert_eq!(press(&mut screen, Key::Escape, false), ActionKey::Stay);
        assert_matches!(screen.stage, ActionStage::List);
        assert_eq!(press(&mut screen, Key::Enter, false), ActionKey::SendTo);
    }

    #[test]
    fn a_hidden_action_leaves_the_list_but_keeps_its_route_and_shortcut() {
        use dupin_core::kind::QUICK_LOOK;

        let kinds = dupin_mac::kinds::native();
        kinds.configure(
            &dupin_core::Config::parse(
                "[advanced.kinds.file]\nhide = [\"open\", \"quick-look\"]\norder = [\"reveal\"]",
            )
            .unwrap()
            .advanced
            .kinds,
        );
        let path = PathBuf::from("/fixture/example.txt");
        let item = kinds.file(path.clone(), "example.txt".into(), vec![], false);
        let (mut session, _) = fixture_with(item.clone());
        let key = session.result_key(0);

        let screen = ActionScreen::new(key.clone(), item.clone(), None).unwrap();
        let listed: Vec<_> = screen
            .item
            .actions
            .iter()
            .map(|action| action.id.as_str())
            .collect();
        assert_eq!(
            listed,
            [
                "reveal",
                "open-with",
                "copy",
                "copy-name",
                "rename",
                "move-to",
                "copy-to",
                "duplicate",
                "compress",
                "trash"
            ]
        );
        assert_eq!(
            ActionScreen::new(key.clone(), item, Some("open".into()))
                .unwrap()
                .item
                .item_action("open")
                .map(|action| action.title.as_str()),
            Some("Open"),
            "a hidden action its route confirms is shown for the prompt"
        );

        assert_eq!(
            session.intent(Intent::Open).unwrap().first(),
            Some(&Effect::Run(Action::Open(path.clone()))),
            "Enter still opens"
        );
        let (mut session, _) = fixture_with(kinds.file(path.clone(), "example.txt".into(), vec![], false));
        assert_eq!(
            session.intent(Intent::OpenAlternate).unwrap().first(),
            Some(&Effect::Run(Action::Reveal(path.clone())))
        );
        let (mut session, _) = fixture_with(kinds.file(path.clone(), "example.txt".into(), vec![], false));
        let key = session.result_key(0);
        assert_eq!(
            session.run_key_action(&key, QUICK_LOOK).first(),
            Some(&Effect::Run(Action::Preview(path))),
            "⌘Y still previews"
        );
    }
}
