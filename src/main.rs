mod backend;
mod ui;

use backend::{Backends, Job, Package, Source};
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::widgets::ListState;
use ratatui::DefaultTerminal;
use std::collections::{HashMap, HashSet};
use std::io::{self, Write};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

const SEARCH_DEBOUNCE: Duration = Duration::from_millis(150);
const DETAILS_DEBOUNCE: Duration = Duration::from_millis(120);
const MIN_QUERY: usize = 2;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Search,
    List,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum View {
    Search,
    Installed,
    Updates,
}

impl View {
    pub const ALL: [View; 3] = [View::Search, View::Installed, View::Updates];

    fn index(self) -> usize {
        self as usize
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    All,
    Repo,
    Aur,
    Flatpak,
    Snap,
    Brew,
    Npm,
    Pip,
    Choco,
}

impl Filter {
    pub fn label(self) -> &'static str {
        match self {
            Filter::All => "all",
            Filter::Repo => "repo",
            Filter::Aur => "aur",
            Filter::Flatpak => "flatpak",
            Filter::Snap => "snap",
            Filter::Brew => "brew",
            Filter::Npm => "npm",
            Filter::Pip => "pip",
            Filter::Choco => "choco",
        }
    }

    fn matches(self, s: Source) -> bool {
        match self {
            Filter::All => true,
            Filter::Repo => s == Source::Repo,
            Filter::Aur => s == Source::Aur,
            Filter::Flatpak => s == Source::Flatpak,
            Filter::Snap => s == Source::Snap,
            Filter::Brew => s == Source::Brew,
            Filter::Npm => s == Source::Npm,
            Filter::Pip => s == Source::Pip,
            Filter::Choco => s == Source::Choco,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ActionKind {
    Install,
    Remove,
    Update,
    /// Check installed files against the package manager's checksums.
    Verify,
}

pub struct Confirm {
    pub kind: ActionKind,
    pub pkgs: Vec<Package>,
    /// Marked packages left out (already installed / not installed).
    pub skipped: usize,
    pub cmds: Vec<Vec<String>>,
    /// Extra explanation shown in the confirm popup.
    pub note: Option<String>,
    /// Answer the package manager's own yes/no prompts automatically.
    pub auto: bool,
}

impl Confirm {
    /// The commands as they will run, with auto-yes flags if enabled.
    pub fn commands(&self) -> Vec<Vec<String>> {
        if self.auto {
            backend::auto_yes(&self.cmds)
        } else {
            self.cmds.clone()
        }
    }
}

pub struct Status {
    pub text: String,
    pub error: bool,
    pub at: Instant,
}

impl Status {
    /// Messages fade after a while; errors stay a bit longer.
    pub fn visible(&self) -> bool {
        self.at.elapsed() < Duration::from_secs(if self.error { 12 } else { 5 })
    }
}

enum Msg {
    /// Full replacement of the list (installed view).
    Results {
        gen: u64,
        pkgs: Vec<Package>,
        errors: Vec<String>,
    },
    /// Results from one search source; merged as they arrive.
    Partial {
        gen: u64,
        source: Source,
        pkgs: Vec<Package>,
        errors: Vec<String>,
    },
    Details {
        key: String,
        info: Vec<(String, String)>,
        errors: Vec<String>,
    },
    /// Result of the quiet update check done at startup.
    UpdateCount(usize),
}

enum Action {
    None,
    Quit,
    Run(Confirm),
}

pub struct App {
    pub backends: Backends,
    pub query: String,
    /// Cursor position in `query`, in characters.
    pub cursor: usize,
    pub focus: Focus,
    pub view: View,
    pub filter: Filter,
    pub results: Vec<Package>,
    pub visible: Vec<usize>,
    pub list_state: ListState,
    pub details: HashMap<String, Vec<(String, String)>>,
    pub detail_scroll: u16,
    pub loading: bool,
    /// How many results the sources returned before capping the list.
    pub found: usize,
    pub status: Option<Status>,
    pub confirm: Option<Confirm>,
    pub show_help: bool,
    /// Packages marked with space for a batch install / remove.
    pub marked: Vec<Package>,
    pending: HashSet<String>,
    gen: u64,
    /// Shared copy of `gen` so background commands for old work get killed.
    live_gen: Arc<AtomicU64>,
    /// Generation the current `results` belong to.
    results_gen: u64,
    /// Search sources still running for the current generation.
    searching: usize,
    query_dirty: Option<Instant>,
    last_searched: String,
    sel_changed: Instant,
    reselect: Option<(String, usize)>,
    /// Number of available updates from the last check.
    pub update_count: Option<usize>,
    /// Query and results of each view while it is not shown.
    saved: [(String, Vec<Package>); 3],
    /// Answer yes/no prompts of the package manager automatically.
    pub auto_yes: bool,
    /// Ways the system accepts unsigned / unchecked packages (empty = fine).
    pub trust_warnings: Vec<String>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
}

impl App {
    fn new(backends: Backends, initial_query: String, auto_yes: bool) -> Self {
        let (tx, rx) = mpsc::channel();
        let trust_warnings = backend::trust_warnings(&backends);
        let mut app = App {
            backends,
            cursor: initial_query.chars().count(),
            query: initial_query,
            focus: Focus::Search,
            view: View::Search,
            filter: Filter::All,
            results: Vec::new(),
            visible: Vec::new(),
            list_state: ListState::default(),
            details: HashMap::new(),
            detail_scroll: 0,
            loading: false,
            found: 0,
            status: None,
            confirm: None,
            show_help: false,
            marked: Vec::new(),
            pending: HashSet::new(),
            gen: 0,
            live_gen: Arc::new(AtomicU64::new(0)),
            results_gen: 0,
            searching: 0,
            query_dirty: None,
            last_searched: String::new(),
            sel_changed: Instant::now(),
            reselect: None,
            update_count: None,
            saved: Default::default(),
            auto_yes,
            trust_warnings,
            tx,
            rx,
        };
        app.spawn_update_count();
        if !app.query.is_empty() {
            app.start_search();
            app.focus = Focus::List;
        }
        app
    }

    pub fn available_filters(&self) -> Vec<Filter> {
        let mut f = vec![Filter::All];
        for s in backend::search_sources(&self.backends) {
            f.push(match s {
                Source::Repo => Filter::Repo,
                Source::Aur => Filter::Aur,
                Source::Flatpak => Filter::Flatpak,
                Source::Snap => Filter::Snap,
                Source::Brew => Filter::Brew,
                Source::Npm => Filter::Npm,
                Source::Pip => Filter::Pip,
                Source::Choco => Filter::Choco,
            });
        }
        f
    }

    pub fn selected(&self) -> Option<&Package> {
        self.list_state.selected().and_then(|i| self.visible.get(i)).map(|&j| &self.results[j])
    }

    fn set_status(&mut self, text: impl Into<String>, error: bool) {
        self.status = Some(Status { text: text.into(), error, at: Instant::now() });
    }

    /// Show the first error from a background job, if any.
    fn show_errors(&mut self, what: &str, errors: &[String]) {
        if let Some(e) = errors.first() {
            let more =
                if errors.len() > 1 { format!(" (+{} more)", errors.len() - 1) } else { String::new() };
            self.set_status(format!("{what}: {e}{more}"), true);
        }
    }

    /// Start new background work; everything still running for older
    /// work is cancelled.
    fn bump_gen(&mut self) -> u64 {
        self.gen += 1;
        self.live_gen.store(self.gen, Ordering::SeqCst);
        self.gen
    }

    /// Count available updates in the background so the tab can show it.
    fn spawn_update_count(&self) {
        let (b, tx) = (self.backends.clone(), self.tx.clone());
        thread::spawn(move || {
            let n = thread::scope(|sc| {
                let jobs: Vec<_> = backend::search_sources(&b)
                    .into_iter()
                    .map(|src| {
                        let b = &b;
                        sc.spawn(move || backend::updates_source(b, src).len())
                    })
                    .collect();
                jobs.into_iter().map(|j| j.join().unwrap_or(0)).sum()
            });
            let _ = tx.send(Msg::UpdateCount(n));
        });
    }

    // ---- background work -------------------------------------------------

    fn start_search(&mut self) {
        self.query_dirty = None;
        let q = self.query.trim().to_string();
        self.last_searched = q.clone();
        self.bump_gen();
        if q.chars().count() < MIN_QUERY {
            self.loading = false;
            self.results.clear();
            self.refilter();
            return;
        }
        let sources = backend::search_sources(&self.backends);
        self.searching = sources.len();
        self.loading = true;
        for source in sources {
            let (gen, b, tx, q) = (self.gen, self.backends.clone(), self.tx.clone(), q.clone());
            let job = Job::new(&self.live_gen);
            thread::spawn(move || {
                let (pkgs, errors) = backend::within(Some(job), || backend::search_source(&b, source, &q));
                let _ = tx.send(Msg::Partial { gen, source, pkgs, errors });
            });
        }
    }

    fn load_installed(&mut self) {
        let gen = self.bump_gen();
        self.loading = true;
        let (b, tx, job) = (self.backends.clone(), self.tx.clone(), Job::new(&self.live_gen));
        thread::spawn(move || {
            let (pkgs, errors) = backend::within(Some(job), || backend::installed(&b));
            let _ = tx.send(Msg::Results { gen, pkgs, errors });
        });
    }

    fn load_updates(&mut self) {
        self.bump_gen();
        self.results.clear();
        self.refilter();
        let sources = backend::search_sources(&self.backends);
        self.searching = sources.len();
        self.loading = true;
        for source in sources {
            let (gen, b, tx) = (self.gen, self.backends.clone(), self.tx.clone());
            let job = Job::new(&self.live_gen);
            thread::spawn(move || {
                let (pkgs, errors) = backend::within(Some(job), || backend::updates_source(&b, source));
                let _ = tx.send(Msg::Partial { gen, source, pkgs, errors });
            });
        }
    }

    fn refresh(&mut self) {
        match self.view {
            View::Search => self.start_search(),
            View::Installed => self.load_installed(),
            View::Updates => self.load_updates(),
        }
    }

    fn tick(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Results { gen, pkgs, errors } if gen == self.gen => {
                    self.loading = false;
                    self.results_gen = gen;
                    self.found = pkgs.len();
                    self.results = pkgs;
                    self.show_errors("Couldn't list installed apps", &errors);
                    self.refilter();
                    self.restore_selection(None, true);
                }
                Msg::Partial { gen, source, pkgs, errors } if gen == self.gen => {
                    self.searching = self.searching.saturating_sub(1);
                    self.loading = self.searching > 0;
                    self.show_errors(source.label(), &errors);
                    // Keep the cursor on the same package if the user moved it.
                    let keep = match self.list_state.selected() {
                        Some(i) if i > 0 && self.results_gen == gen => self.selected().map(|p| p.key()),
                        _ => None,
                    };
                    if self.results_gen == gen {
                        self.found += pkgs.len();
                        self.results.extend(pkgs);
                    } else {
                        self.results_gen = gen;
                        self.found = pkgs.len();
                        self.results = pkgs;
                    }
                    if self.view == View::Search {
                        backend::sort_results(&mut self.results, &self.last_searched);
                    } else {
                        self.results.sort_by_cached_key(|p| p.display.to_lowercase());
                    }
                    if self.view == View::Updates && !self.loading {
                        self.update_count = Some(self.results.len());
                    }
                    self.refilter();
                    self.restore_selection(keep, !self.loading);
                }
                Msg::Results { .. } | Msg::Partial { .. } => {}
                Msg::UpdateCount(n) => {
                    if self.update_count.is_none() {
                        self.update_count = Some(n);
                    }
                }
                Msg::Details { key, mut info, errors } => {
                    self.pending.remove(&key);
                    if info.is_empty() {
                        // "!" rows are drawn as errors in the details pane.
                        info = errors.into_iter().map(|e| ("!".to_string(), e)).collect();
                    }
                    self.details.insert(key, info);
                }
            }
        }

        if self.view == View::Search && self.query_dirty.is_some_and(|t| t.elapsed() >= SEARCH_DEBOUNCE) {
            self.start_search();
        }

        if self.sel_changed.elapsed() >= DETAILS_DEBOUNCE {
            if let Some(p) = self.selected().cloned() {
                self.request_details(p);
            }
        }
    }

    /// Load the details of `p` in the background unless known or loading.
    fn request_details(&mut self, p: Package) {
        let key = p.key();
        if !self.details.contains_key(&key) && !self.pending.contains(&key) {
            self.pending.insert(key.clone());
            let (b, tx) = (self.backends.clone(), self.tx.clone());
            thread::spawn(move || {
                let (info, errors) = backend::within(None, || backend::details(&b, &p));
                let _ = tx.send(Msg::Details { key, info, errors });
            });
        }
    }

    // ---- list / filtering --------------------------------------------------

    fn refilter(&mut self) {
        let q = self.query.trim().to_lowercase();
        let local = self.view != View::Search && !q.is_empty();
        let visible: Vec<usize> = self
            .results
            .iter()
            .enumerate()
            .filter(|(_, p)| self.filter.matches(p.source))
            .filter(|(_, p)| {
                !local
                    || p.name.to_lowercase().contains(&q)
                    || p.display.to_lowercase().contains(&q)
                    || p.description.to_lowercase().contains(&q)
            })
            .map(|(i, _)| i)
            .collect();
        self.visible = visible;
        if self.visible.is_empty() {
            self.list_state.select(None);
        } else {
            self.select(0);
        }
    }

    /// Put the cursor back on `keep`, or on the package that was just
    /// installed/removed. `done` = no more results are coming.
    fn restore_selection(&mut self, keep: Option<String>, done: bool) {
        let find = |app: &App, key: &str| app.visible.iter().position(|&i| app.results[i].key() == key);
        if let Some(pos) = keep.and_then(|k| find(self, &k)) {
            self.select(pos);
            return;
        }
        if let Some((key, idx)) = self.reselect.clone() {
            if let Some(pos) = find(self, &key) {
                self.reselect = None;
                self.select(pos);
            } else if done {
                self.reselect = None;
                if !self.visible.is_empty() {
                    self.select(idx.min(self.visible.len() - 1));
                }
            }
        }
    }

    fn select(&mut self, i: usize) {
        self.list_state.select(Some(i));
        self.detail_scroll = 0;
        self.sel_changed = Instant::now();
    }

    fn move_sel(&mut self, delta: isize) {
        if self.visible.is_empty() {
            return;
        }
        let cur = self.list_state.selected().unwrap_or(0) as isize;
        let max = self.visible.len() as isize - 1;
        self.select((cur + delta).clamp(0, max) as usize);
    }

    fn cycle_filter(&mut self) {
        let f = self.available_filters();
        let i = f.iter().position(|&x| x == self.filter).unwrap_or(0);
        self.filter = f[(i + 1) % f.len()];
        self.refilter();
    }

    fn set_filter(&mut self, n: usize) {
        if let Some(&f) = self.available_filters().get(n) {
            self.filter = f;
            self.refilter();
        }
    }

    /// Move to the next (+1) or previous (-1) tab.
    fn switch_view(&mut self, dir: isize) {
        let n = View::ALL.len() as isize;
        let next = View::ALL[(self.view.index() as isize + dir).rem_euclid(n) as usize];
        let slot = &mut self.saved[self.view.index()];
        slot.0 = std::mem::take(&mut self.query);
        slot.1 = std::mem::take(&mut self.results);
        let (q, r) = std::mem::take(&mut self.saved[next.index()]);
        self.query = q;
        self.results = r;
        self.view = next;

        self.bump_gen(); // cancel anything still in flight
        self.cursor = self.query.chars().count();
        self.loading = false;
        self.searching = 0;
        self.query_dirty = None;
        self.refilter();
        match self.view {
            View::Installed => self.load_installed(),
            View::Updates if self.results.is_empty() => self.load_updates(),
            View::Search if self.query.trim() != self.last_searched => {
                self.query_dirty = Some(Instant::now())
            }
            _ => {}
        }
    }

    fn on_query_changed(&mut self) {
        match self.view {
            View::Search => self.query_dirty = Some(Instant::now()),
            _ => self.refilter(),
        }
    }

    pub fn is_marked(&self, p: &Package) -> bool {
        let key = p.key();
        self.marked.iter().any(|m| m.key() == key)
    }

    fn toggle_mark(&mut self) {
        let Some(p) = self.selected().cloned() else { return };
        let key = p.key();
        if self.is_marked(&p) {
            self.marked.retain(|m| m.key() != key);
        } else {
            self.marked.push(p);
        }
        self.move_sel(1);
    }

    /// Install / remove the marked packages, or the selected one if none
    /// are marked.
    fn prepare(&mut self, kind: ActionKind) {
        if kind == ActionKind::Update {
            return self.prepare_update();
        }
        let targets: Vec<Package> = if self.marked.is_empty() {
            self.selected().cloned().into_iter().collect()
        } else {
            self.marked.clone()
        };
        if targets.is_empty() {
            return;
        }
        let wanted = |p: &Package| match kind {
            ActionKind::Install => !p.installed,
            ActionKind::Remove | ActionKind::Update | ActionKind::Verify => p.installed,
        };
        let total = targets.len();
        let pkgs: Vec<Package> = targets.into_iter().filter(wanted).collect();
        if pkgs.is_empty() {
            let what = match (kind, total) {
                (ActionKind::Install, 1) => "Already installed",
                (ActionKind::Install, _) => "All marked apps are already installed",
                (ActionKind::Remove, 1) => "Not installed",
                (_, _) => "None of the marked apps are installed",
            };
            return self.set_status(what, false);
        }
        let cmds = match kind {
            ActionKind::Install => match backend::install_cmds(&self.backends, &pkgs) {
                Ok(c) => c,
                Err(e) => return self.set_status(e, true),
            },
            ActionKind::Remove => backend::remove_cmds(&self.backends, &pkgs),
            ActionKind::Update | ActionKind::Verify => unreachable!(),
        };
        let skipped = total - pkgs.len();
        self.ask(Confirm { kind, pkgs, skipped, cmds, note: None, auto: self.auto_yes });
    }

    /// Update the marked apps from the Updates tab, or the selected one.
    fn prepare_update(&mut self) {
        if self.view != View::Updates {
            return self.set_status("Open the Updates tab to pick updates (U updates everything)", false);
        }
        let pkgs: Vec<Package> = if self.marked.is_empty() {
            self.selected().cloned().into_iter().collect()
        } else {
            self.results.iter().filter(|p| self.is_marked(p)).cloned().collect()
        };
        if pkgs.is_empty() {
            return self.set_status("Nothing to update", false);
        }
        let skipped = if self.marked.is_empty() { 0 } else { self.marked.len() - pkgs.len() };
        let (cmds, note) = backend::update_cmds(&self.backends, &pkgs);
        self.ask(Confirm { kind: ActionKind::Update, pkgs, skipped, cmds, note, auto: self.auto_yes });
    }

    /// Full system update: system packages plus all Flatpak apps / snaps.
    fn prepare_update_all(&mut self) {
        let pkgs = if self.view == View::Updates { self.results.clone() } else { Vec::new() };
        let cmds = backend::full_update_cmds(&self.backends);
        self.ask(Confirm {
            kind: ActionKind::Update,
            pkgs,
            skipped: 0,
            cmds,
            note: None,
            auto: self.auto_yes,
        });
    }

    /// Show the confirm popup, fetching the details of AUR packages so their
    /// checksum check shows up in it.
    fn ask(&mut self, c: Confirm) {
        for p in c.pkgs.iter().filter(|p| p.source == Source::Aur && c.kind != ActionKind::Remove) {
            self.request_details(p.clone());
        }
        self.confirm = Some(c);
    }

    /// Check the files of the marked (or selected) installed packages.
    fn prepare_verify(&mut self) -> Action {
        let pkgs: Vec<Package> = if self.marked.is_empty() {
            self.selected().cloned().into_iter().collect()
        } else {
            self.marked.clone()
        };
        let pkgs: Vec<Package> = pkgs.into_iter().filter(|p| p.installed).collect();
        if pkgs.is_empty() {
            self.set_status("Only installed apps can be verified", false);
            return Action::None;
        }
        match backend::verify_cmds(&self.backends, &pkgs) {
            Ok(cmds) => Action::Run(Confirm {
                kind: ActionKind::Verify,
                pkgs,
                skipped: 0,
                cmds,
                note: None,
                auto: false,
            }),
            Err(e) => {
                self.set_status(e, false);
                Action::None
            }
        }
    }

    fn after_run(&mut self, c: &Confirm, ok: bool) {
        let what = match c.pkgs.as_slice() {
            [] => "the system".to_string(),
            [p] => p.display.clone(),
            many => format!("{} apps", many.len()),
        };
        let verb = match c.kind {
            ActionKind::Install => "Installed",
            ActionKind::Remove => "Removed",
            ActionKind::Update => "Updated",
            ActionKind::Verify => {
                return if ok {
                    self.set_status(format!("✓ Files of {what} match their checksums"), false)
                } else {
                    self.set_status(format!("Some files of {what} differ from the package"), true)
                };
            }
        };
        if ok {
            self.set_status(format!("{verb} {what}"), false);
            let done: HashSet<String> = c.pkgs.iter().map(Package::key).collect();
            self.marked.retain(|m| !done.contains(&m.key()));
        } else {
            self.set_status(format!("Something went wrong ({what})"), true);
        }
        self.details.clear();
        for slot in &mut self.saved {
            slot.1.clear();
        }
        self.update_count = None;
        self.spawn_update_count();
        if let Some(p) = self.selected() {
            self.reselect = Some((p.key(), self.list_state.selected().unwrap_or(0)));
        }
        self.refresh();
    }

    // ---- keys --------------------------------------------------------------

    fn on_key(&mut self, k: KeyEvent) -> Action {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && k.code == KeyCode::Char('c') {
            return Action::Quit;
        }
        if self.show_help {
            self.show_help = false;
            return Action::None;
        }
        if let Some(mut c) = self.confirm.take() {
            if matches!(k.code, KeyCode::Char('y') | KeyCode::Char('Y')) {
                return Action::Run(c);
            }
            if k.code == KeyCode::Char('a') {
                self.auto_yes = !self.auto_yes;
                c.auto = self.auto_yes;
                self.confirm = Some(c);
                return Action::None;
            }
            self.set_status("Cancelled", false);
            return Action::None;
        }

        match k.code {
            KeyCode::Up => self.move_sel(-1),
            KeyCode::Down => self.move_sel(1),
            KeyCode::PageUp => self.detail_scroll = self.detail_scroll.saturating_sub(5),
            KeyCode::PageDown => self.detail_scroll = self.detail_scroll.saturating_add(5),
            KeyCode::Tab => self.switch_view(1),
            KeyCode::BackTab => self.switch_view(-1),
            KeyCode::Char('f') if ctrl => self.cycle_filter(),
            _ => {
                return match self.focus {
                    Focus::Search => self.on_search_key(k, ctrl),
                    Focus::List => self.on_list_key(k),
                }
            }
        }
        Action::None
    }

    fn on_search_key(&mut self, k: KeyEvent, ctrl: bool) -> Action {
        match k.code {
            KeyCode::Enter => {
                if self.view == View::Search && self.query.trim() != self.last_searched {
                    self.start_search();
                }
                if self.loading || !self.visible.is_empty() {
                    self.focus = Focus::List;
                }
            }
            KeyCode::Esc => {
                if self.query.is_empty() {
                    return Action::Quit;
                }
                self.edit_query(|q, _| {
                    q.clear();
                    0
                });
            }
            KeyCode::Left => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Right => self.cursor = (self.cursor + 1).min(self.query.chars().count()),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.query.chars().count(),
            KeyCode::Char('a') if ctrl => self.cursor = 0,
            KeyCode::Char('e') if ctrl => self.cursor = self.query.chars().count(),
            KeyCode::Backspace => self.edit_query(|q, c| {
                if c > 0 {
                    q.remove(byte_index(q, c - 1));
                    c - 1
                } else {
                    c
                }
            }),
            KeyCode::Delete => self.edit_query(|q, c| {
                if c < q.chars().count() {
                    q.remove(byte_index(q, c));
                }
                c
            }),
            // Delete everything before the cursor.
            KeyCode::Char('u') if ctrl => self.edit_query(|q, c| {
                q.replace_range(..byte_index(q, c), "");
                0
            }),
            // Delete the word before the cursor.
            KeyCode::Char('w') if ctrl => self.edit_query(|q, c| {
                let end = byte_index(q, c);
                let head = q[..end].trim_end();
                let start = head.rfind(char::is_whitespace).map_or(0, |i| i + 1);
                let removed = q[start..end].chars().count();
                q.replace_range(start..end, "");
                c - removed
            }),
            KeyCode::Char(c) if !ctrl => self.edit_query(|q, cur| {
                q.insert(byte_index(q, cur), c);
                cur + 1
            }),
            _ => {}
        }
        Action::None
    }

    /// Change the query with `f(query, cursor) -> new cursor`.
    fn edit_query(&mut self, f: impl FnOnce(&mut String, usize) -> usize) {
        let before = self.query.clone();
        let cursor = self.cursor.min(self.query.chars().count());
        self.cursor = f(&mut self.query, cursor);
        if self.query != before {
            self.on_query_changed();
        }
    }

    fn on_list_key(&mut self, k: KeyEvent) -> Action {
        match k.code {
            KeyCode::Char('q') | KeyCode::Esc => return Action::Quit,
            KeyCode::Char('j') => self.move_sel(1),
            KeyCode::Char('k') => self.move_sel(-1),
            KeyCode::Char('g') | KeyCode::Home => self.move_sel(isize::MIN / 2),
            KeyCode::Char('G') | KeyCode::End => self.move_sel(isize::MAX / 2),
            KeyCode::Char('/') | KeyCode::Char('s') => self.focus = Focus::Search,
            KeyCode::Char('i') => self.prepare(ActionKind::Install),
            KeyCode::Char('r') | KeyCode::Char('x') | KeyCode::Delete => self.prepare(ActionKind::Remove),
            KeyCode::Enter if self.view == View::Updates => self.prepare(ActionKind::Update),
            KeyCode::Char('u') => self.prepare(ActionKind::Update),
            KeyCode::Char('U') => self.prepare_update_all(),
            KeyCode::Char('v') => return self.prepare_verify(),
            KeyCode::Enter => {
                let install = if self.marked.is_empty() {
                    self.selected().is_some_and(|p| !p.installed)
                } else {
                    self.marked.iter().any(|p| !p.installed)
                };
                self.prepare(if install { ActionKind::Install } else { ActionKind::Remove });
            }
            KeyCode::Char(' ') => self.toggle_mark(),
            KeyCode::Char('c') => {
                if !self.marked.is_empty() {
                    let n = self.marked.len();
                    self.marked.clear();
                    self.set_status(format!("Cleared {n} marks"), false);
                }
            }
            KeyCode::Char('f') => self.cycle_filter(),
            KeyCode::Char(c @ '1'..='9') => self.set_filter(c as usize - '1' as usize),
            KeyCode::Char('R') => {
                self.details.clear();
                self.refresh();
            }
            KeyCode::Char('?') => self.show_help = true,
            _ => {}
        }
        Action::None
    }
}

/// Byte offset of the `chars`-th character of `s`.
fn byte_index(s: &str, chars: usize) -> usize {
    s.char_indices().nth(chars).map_or(s.len(), |(i, _)| i)
}

/// Leave the TUI, run a command in the real terminal (so sudo can ask for a
/// password and the output is visible), then come back.
/// Run a verify command, showing its output. dpkg, rpm, apk and xbps only
/// print problems (and dpkg exits 0 anyway), so any output means a failed
/// check; pacman prints a summary and has a reliable exit code.
fn run_verify(argv: &[String]) -> io::Result<std::process::ExitStatus> {
    use std::io::BufRead;
    #[cfg(unix)]
    use std::os::unix::process::ExitStatusExt;
    #[cfg(windows)]
    use std::os::windows::process::ExitStatusExt;
    let mut child = Command::new(backend::program(&argv[0]))
        .args(&argv[1..])
        .stdout(std::process::Stdio::piped())
        .spawn()?;
    let mut problems = 0;
    if let Some(out) = child.stdout.take() {
        for line in io::BufReader::new(out).lines() {
            let line = line?;
            println!("{line}");
            problems += usize::from(!line.trim().is_empty());
        }
    }
    let status = child.wait()?;
    let summary_tool = argv.iter().any(|a| a == "pacman");
    Ok(if status.success() && problems > 0 && !summary_tool {
        // Exit code 1: a wait status on Unix, the code itself on Windows.
        ExitStatusExt::from_raw(if cfg!(unix) { 1 << 8 } else { 1 })
    } else {
        status
    })
}

/// After a successful run it goes back by itself unless `always_wait`; after
/// a failure it waits for Enter so the error can be read.
fn run_external(terminal: &mut DefaultTerminal, cmds: &[Vec<String>], verify: bool) -> io::Result<bool> {
    let always_wait = verify;
    use ratatui::crossterm::{
        cursor::Show,
        execute,
        terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
    };
    disable_raw_mode()?;
    execute!(io::stdout(), LeaveAlternateScreen, Show)?;

    let mut ok = true;
    for argv in cmds {
        println!("\n\x1b[1;34m::\x1b[0m \x1b[1m{}\x1b[0m\n", argv.join(" "));
        let result = if verify {
            run_verify(argv)
        } else {
            Command::new(backend::program(&argv[0])).args(&argv[1..]).status()
        };
        ok = match result {
            Ok(s) => s.success(),
            Err(e) => {
                eprintln!("failed to run {}: {e}", argv[0]);
                false
            }
        };
        if !ok {
            break;
        }
    }
    if verify {
        if ok {
            print!("\n\x1b[32m✓ Every file matches the checksum its package recorded.\x1b[0m");
        } else {
            print!(
                "\n\x1b[33mThe files listed above differ from their package.\x1b[0m Edited config \
                 files are normal; changed programs or libraries are not:\nreinstall the package \
                 to restore them."
            );
        }
    }
    if ok && !always_wait {
        print!("\n\x1b[32mDone.\x1b[0m Going back in 3s (any key: now, s: stay)...");
        io::stdout().flush()?;
        enable_raw_mode()?;
        let mut stay = false;
        let start = std::time::Instant::now();
        while let Some(left) = Duration::from_secs(3).checked_sub(start.elapsed()) {
            if event::poll(left)? {
                if let Event::Key(k) = event::read()? {
                    if k.kind == KeyEventKind::Press {
                        stay = k.code == KeyCode::Char('s');
                        break;
                    }
                }
            }
        }
        if stay {
            disable_raw_mode()?;
            print!("\r\n\x1b[32mDone.\x1b[0m Press Enter to go back...");
            io::stdout().flush()?;
            io::stdin().read_line(&mut String::new())?;
        }
    } else {
        if verify {
            print!("\n\nPress Enter to go back...");
        } else if ok {
            print!("\n\x1b[32mDone.\x1b[0m Press Enter to go back...");
        } else {
            print!("\n\x1b[31mSomething went wrong.\x1b[0m Press Enter to go back...");
        }
        io::stdout().flush()?;
        io::stdin().read_line(&mut String::new())?;
    }

    enable_raw_mode()?;
    execute!(io::stdout(), EnterAlternateScreen)?;
    // Drop keys typed while the command ran so they don't trigger actions.
    while event::poll(Duration::ZERO)? {
        let _ = event::read()?;
    }
    terminal.clear()?;
    Ok(ok)
}

fn run(
    terminal: &mut DefaultTerminal,
    backends: Backends,
    initial_query: String,
    auto_yes: bool,
) -> io::Result<()> {
    let mut app = App::new(backends, initial_query, auto_yes);
    loop {
        terminal.draw(|f| ui::draw(f, &mut app))?;
        if event::poll(Duration::from_millis(50))? {
            if let Event::Key(k) = event::read()? {
                if k.kind == KeyEventKind::Press {
                    match app.on_key(k) {
                        Action::None => {}
                        Action::Quit => return Ok(()),
                        Action::Run(c) => {
                            let ok = run_external(terminal, &c.commands(), c.kind == ActionKind::Verify)?;
                            app.after_run(&c, ok);
                        }
                    }
                }
            }
        }
        app.tick();
    }
}

const USAGE: &str = "\
linux-app-install-helper (laih) - search, install, update and remove apps on
Linux, macOS and Windows

Usage: laih [--ask] [QUERY]

  --ask   let the package manager ask its own yes/no questions
          (default: answered for you after laih's confirm popup;
          also toggled with 'a' in that popup, or LAIH_ASK=1)

Package managers: pacman (+ yay/paru for the AUR), apt, dnf, yum, zypper,
apk and xbps, plus Flatpak, Snap, Homebrew, Chocolatey (Windows), npm (global
packages) and pipx/pip. The system one is detected automatically; set
LAIH_PM=apt (etc.) to force one. On Windows, run laih as administrator or
install gsudo so Chocolatey can install.
Press ? inside the app for key bindings.";

fn main() -> io::Result<()> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let ask = args.iter().any(|a| a == "--ask") || std::env::var_os("LAIH_ASK").is_some_and(|v| v != "0");
    args.retain(|a| a != "--ask");
    match args.first().map(String::as_str) {
        Some("-h" | "--help") => {
            println!("{USAGE}");
            return Ok(());
        }
        Some("-V" | "--version") => {
            println!("linux-app-install-helper {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        _ => {}
    }
    let backends = Backends::detect();
    if !backends.any() {
        eprintln!(
            "No supported package manager found (pacman, apt, dnf, yum, zypper, apk, xbps, flatpak, snap, brew, choco, npm, pipx, pip)."
        );
        std::process::exit(1);
    }

    // Ctrl-C while an install runs must stop the install, not this program.
    // In the TUI itself Ctrl-C arrives as a key press (raw mode).
    let _ = signal_hook::flag::register(signal_hook::consts::SIGINT, Arc::new(AtomicBool::new(false)));

    use std::io::IsTerminal;
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        eprintln!("laih needs an interactive terminal.");
        std::process::exit(1);
    }
    let mut terminal = match ratatui::try_init() {
        Ok(t) => t,
        Err(e) => {
            ratatui::restore();
            eprintln!("Couldn't start the terminal UI: {e}");
            std::process::exit(1);
        }
    };
    let result = run(&mut terminal, backends, args.join(" "), !ask);
    backend::shutdown();
    ratatui::restore();
    result
}
