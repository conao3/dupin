mod actions;
mod intents;
mod keywords;
mod navigation;
mod paths;
mod search;
mod selection;
mod snapshots;

pub use keywords::keyword_tag;
pub use navigation::{Anchor, Navigated};

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock, RwLockReadGuard};

use crate::item::Transfer;
use crate::{Action, CommandId, CommandRegistry, Detail, History, Item, Page};

use self::search::{Presentation, ProviderState};

const QUERY_HISTORY_LIMIT: usize = 100;
const MAX_PAGE_DEPTH: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Intent {
    Space,
    Backspace,
    Up,
    Down,
    Complete,
    Open,
    OpenAlternate,
    Actions,
    Dismiss,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    Search {
        command: CommandId,
        generation: u64,
        query: String,
        folder: Option<PathBuf>,
        page: Option<Page>,
    },
    CancelSearch,
    Run(Action),
    RunConsuming {
        id: String,
        action: Action,
    },
    ShowActions {
        id: String,
        generation: u64,
        confirmation: Option<String>,
    },
    Hide,
    RevealSelection,
    ClearQuery,
    ReplaceQuery(String),
    SelectQuery(Range<usize>),
    SelectRenameStem(PathBuf),
    Rename {
        row: String,
        path: PathBuf,
        name: String,
    },
    Transfer {
        transfer: Transfer,
        path: PathBuf,
        folder: PathBuf,
    },
    SaveHistory,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Results {
    Idle,
    Searching { replaced: bool },
    Done,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Renaming {
    layout_key: String,
    path: PathBuf,
    name: String,
    query: String,
}

#[derive(Debug)]
pub struct Destination {
    path: PathBuf,
    transfer: Transfer,
    original: SearchState,
}

#[derive(Debug)]
pub struct Session {
    commands: CommandRegistry,
    search: SearchState,
    last_generation: u64,
    history: Arc<RwLock<History>>,
    own: History,
    others: History,
    clock: fn() -> u64,
    queries: VecDeque<(CommandId, String)>,
    renaming: Option<Renaming>,
    destination: Option<Destination>,
    visits: Vec<Visit>,
    navigation: u64,
}

#[derive(Debug)]
enum SearchLocation {
    Command,
    Folder(PathBuf),
    Page(Page),
}

#[derive(Debug)]
struct Visit {
    location: SearchLocation,
    command: CommandId,
    explicit: bool,
    query: String,
    selected: Option<(CommandId, String)>,
}

#[derive(Debug)]
struct SearchState {
    generation: u64,
    command: CommandId,
    explicit: bool,
    query: String,
    location: SearchLocation,
    items: Vec<Item>,
    origins: Vec<CommandId>,
    presentations: HashMap<CommandId, HashMap<String, Presentation>>,
    providers: BTreeMap<CommandId, ProviderState>,
    active_order: Vec<CommandId>,
    active_pin: Option<CommandId>,
    active_limit: usize,
    suggestions: Vec<Item>,
    leading: usize,
    selected: usize,
    selection_held: bool,
    results: Results,
    refresh_selection: Option<(CommandId, String)>,
    recalled: Option<Recall>,
    deleting: bool,
    before_deletion: Option<String>,
}

#[derive(Debug)]
struct Recall {
    index: usize,
    from: CommandId,
    explicit: bool,
}

#[derive(Debug)]
pub struct RecentHistory {
    history: Arc<RwLock<History>>,
    clock: fn() -> u64,
}

impl RecentHistory {
    pub fn ranked_ids(&self) -> Vec<String> {
        self.history
            .read()
            .unwrap()
            .ranked_ids(usize::MAX, (self.clock)())
    }
}

pub struct FollowupTarget {
    item: Item,
    command: CommandId,
    query: String,
}

pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl SearchState {
    fn new(command: CommandId, explicit: bool) -> Self {
        Self {
            generation: 0,
            command,
            explicit,
            query: String::new(),
            location: SearchLocation::Command,
            items: Vec::new(),
            origins: Vec::new(),
            presentations: HashMap::new(),
            providers: BTreeMap::new(),
            active_order: Vec::new(),
            active_pin: None,
            active_limit: 0,
            suggestions: Vec::new(),
            leading: 0,
            selected: 0,
            selection_held: false,
            results: Results::Idle,
            refresh_selection: None,
            recalled: None,
            deleting: false,
            before_deletion: None,
        }
    }
}

impl Session {
    pub fn new(history: History, commands: CommandRegistry) -> Result<Session, crate::CommandError> {
        commands.validate()?;
        let command = commands.default().clone();
        Ok(Session {
            commands,
            search: SearchState::new(command, false),
            last_generation: 0,
            history: Arc::new(RwLock::new(history.clone())),
            own: history,
            others: History::default(),
            clock: unix_now,
            queries: VecDeque::new(),
            renaming: None,
            destination: None,
            visits: Vec::new(),
            navigation: 0,
        })
    }

    pub fn set_commands(&mut self, commands: CommandRegistry) -> Result<Vec<Effect>, crate::CommandError> {
        commands.validate()?;
        let keeps = |search: &SearchState| {
            commands.contains(&search.command)
                && search
                    .recalled
                    .as_ref()
                    .is_none_or(|recall| commands.contains(&recall.from))
        };
        if keeps(&self.search)
            && self.visits.iter().all(|visit| commands.contains(&visit.command))
            && self
                .destination
                .as_ref()
                .is_none_or(|destination| keeps(&destination.original))
        {
            let previous = self.provider_ids();
            self.commands = commands;
            return Ok(if self.provider_ids() == previous {
                Vec::new()
            } else {
                self.refresh()
            });
        }
        let mut effects = vec![Effect::ClearQuery];
        effects.extend(self.reset_to_default(Some(commands)));
        Ok(effects)
    }

    pub fn with_clock(
        history: History,
        commands: CommandRegistry,
        clock: fn() -> u64,
    ) -> Result<Session, crate::CommandError> {
        Ok(Session {
            clock,
            ..Session::new(history, commands)?
        })
    }

    pub fn history(&self) -> RwLockReadGuard<'_, History> {
        self.history.read().unwrap()
    }

    pub fn own_history(&self) -> &History {
        &self.own
    }

    pub fn load_own(&mut self, saved: &History) {
        self.own = History::merged([saved, &self.own], (self.clock)());
        self.rerank();
    }

    pub fn absorb(&mut self, other: &History) {
        self.load_own(other);
    }

    pub fn restart_own(&mut self) {
        self.own = History::default();
        self.rerank();
    }

    pub fn set_others(&mut self, others: History) {
        self.others = others;
        self.rerank();
    }

    fn rerank(&mut self) {
        let ranking = match self.others.is_empty() {
            true => self.own.clone(),
            false => History::merged([&self.own, &self.others], (self.clock)()),
        };
        *self.history.write().unwrap() = ranking;
    }

    pub fn recent_history(&self) -> RecentHistory {
        RecentHistory {
            history: self.history.clone(),
            clock: self.clock,
        }
    }

    pub fn command_id(&self) -> &CommandId {
        &self.search.command
    }

    pub fn command_ids(&self) -> Vec<String> {
        self.commands.ids()
    }

    pub fn web_search(&self, alias: &str) -> Option<&str> {
        self.commands.web_search(alias)
    }

    pub fn command(&self) -> &crate::CommandSpec {
        self.commands
            .command(&self.search.command)
            .expect("current command remains registered")
    }

    pub fn query(&self) -> &str {
        &self.search.query
    }

    pub fn folder(&self) -> Option<&Path> {
        match &self.search.location {
            SearchLocation::Folder(folder) => Some(folder),
            _ => None,
        }
    }

    pub fn page(&self) -> Option<&Page> {
        match &self.search.location {
            SearchLocation::Page(page) => Some(page),
            _ => None,
        }
    }

    pub fn items(&self) -> &[Item] {
        &self.search.items
    }

    pub fn origins(&self) -> &[CommandId] {
        &self.search.origins
    }

    pub fn selected(&self) -> usize {
        self.search.selected
    }

    pub fn selected_item(&self) -> Option<&Item> {
        self.search.items.get(self.search.selected)
    }

    fn presentation(&self, index: usize) -> Option<&Presentation> {
        let origin = self.search.origins.get(index)?;
        let item = self.search.items.get(index)?;
        self.search.presentations.get(origin)?.get(&item.id)
    }

    fn section(&self, index: usize) -> Option<&str> {
        self.presentation(index)?.section.as_deref()
    }

    pub fn section_start(&self, index: usize) -> Option<&str> {
        let section = self.section(index)?;
        (index == 0 || self.section(index - 1) != Some(section)).then_some(section)
    }

    pub fn detail(&self, index: usize) -> Option<&Detail> {
        let presentation = self.presentation(index)?;
        if presentation.detail_when_selected && index != self.search.selected {
            return None;
        }
        presentation.detail.as_deref()
    }

    pub fn accessories(&self, index: usize) -> &[crate::Accessory] {
        self.presentation(index)
            .map_or(&[], |presentation| &presentation.accessories)
    }

    pub fn form(&self) -> Option<&Arc<crate::form::Form>> {
        self.page()?;
        self.presentation(0)?.form.as_ref()
    }

    pub fn empty_text(&self) -> Option<&str> {
        if !self.search.items.is_empty() {
            return None;
        }
        self.search
            .providers
            .values()
            .find_map(|provider| provider.empty_text.as_deref())
    }

    pub fn renaming(&self) -> Option<&Renaming> {
        self.renaming.as_ref()
    }

    pub fn destination(&self) -> Option<&Destination> {
        self.destination.as_ref()
    }

    pub fn results(&self) -> Results {
        self.search.results
    }

    pub fn provider_spec(&self, id: &CommandId) -> Option<&crate::CommandSpec> {
        self.commands.command(id)
    }

    #[cfg(test)]
    fn deliver(&mut self, delivery: crate::searcher::Delivery) -> bool {
        self.deliver_from(self.search.command.clone(), delivery)
    }

    pub fn reset(&mut self) -> Vec<Effect> {
        self.reset_to_default(None)
    }

    pub fn enter_command(&mut self, command: &CommandId, query: &str) -> Option<Vec<Effect>> {
        self.commands.command(command)?;
        let mut effects = vec![Effect::ReplaceQuery(query.to_owned())];
        effects.extend(self.start_over(None, Some(command.clone()), query));
        Some(effects)
    }

    pub fn search_main(&mut self, query: &str) -> Vec<Effect> {
        let mut effects = vec![Effect::ReplaceQuery(query.to_owned())];
        effects.extend(self.start_over(None, None, query));
        effects
    }

    fn reset_to_default(&mut self, commands: Option<CommandRegistry>) -> Vec<Effect> {
        self.start_over(commands, None, "")
    }

    fn start_over(
        &mut self,
        commands: Option<CommandRegistry>,
        command: Option<CommandId>,
        query: &str,
    ) -> Vec<Effect> {
        let was_searching = matches!(self.search.results, Results::Searching { .. });
        if let Some(destination) = self.destination.take() {
            self.search = destination.original;
        }
        self.remember_query(false);
        self.visits.clear();
        self.navigation += 1;
        if let Some(commands) = commands {
            self.commands = commands;
        }
        self.renaming = None;
        let explicit = command.is_some();
        let command = command.unwrap_or_else(|| self.commands.default().clone());
        self.search = SearchState::new(command, explicit);
        self.search.query = query.to_owned();
        let effects = self.search();
        if effects.is_empty() && was_searching {
            vec![Effect::CancelSearch]
        } else {
            effects
        }
    }
}

#[cfg(test)]
mod tests;
