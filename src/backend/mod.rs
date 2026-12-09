//! Package sources: the distro's native package manager (pacman, apt, dnf,
//! yum, zypper, apk, xbps), the AUR on Arch, Flatpak and Snap.
//!
//! Every native manager lives in its own module and offers the same set of
//! functions; the `native!` macro dispatches to the one detected at startup.

mod apk;
mod apt;
mod dnf;
mod flatpak;
mod pacman;
mod snap;
mod xbps;
mod yum;
mod zypper;

use std::collections::HashSet;
use std::ffi::OsStr;
use std::process::{Command, Stdio};

/// Max number of search results kept (AUR / apt can return thousands).
const MAX_RESULTS: usize = 500;

/// A list of commands, each one an argv.
pub type Cmds = Vec<Vec<String>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    /// The distro's own repositories (native package manager).
    Repo,
    Aur,
    Flatpak,
    Snap,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Source::Repo => "repo",
            Source::Aur => "aur",
            Source::Flatpak => "flatpak",
            Source::Snap => "snap",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Package {
    pub source: Source,
    /// Repository / remote / channel the package comes from.
    pub repo: String,
    /// Package name, or the flatpak application id.
    pub name: String,
    /// Human friendly name (same as `name` except for flatpak).
    pub display: String,
    pub version: String,
    pub description: String,
    pub installed: bool,
    /// Newer version available (updates view only).
    pub new_version: Option<String>,
}

impl Package {
    pub(crate) fn new(
        source: Source,
        repo: impl Into<String>,
        name: impl Into<String>,
        version: impl Into<String>,
        description: impl Into<String>,
        installed: bool,
    ) -> Self {
        let name = name.into();
        Package {
            source,
            repo: repo.into(),
            display: name.clone(),
            name,
            version: version.into(),
            description: description.into(),
            installed,
            new_version: None,
        }
    }

    /// An installed package with an update from `old` to `new`.
    pub(crate) fn update(source: Source, repo: &str, name: &str, old: &str, new: &str) -> Self {
        let mut p = Package::new(source, repo, name, old, "", true);
        p.new_version = Some(new.to_string());
        p
    }

    pub fn key(&self) -> String {
        format!("{}:{}/{}", self.source.label(), self.repo, self.name)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Native {
    Pacman,
    Apt,
    Dnf,
    Yum,
    Zypper,
    Apk,
    Xbps,
}

impl Native {
    pub fn name(self) -> &'static str {
        match self {
            Native::Pacman => "pacman",
            Native::Apt => "apt",
            Native::Dnf => "dnf",
            Native::Yum => "yum",
            Native::Zypper => "zypper",
            Native::Apk => "apk",
            Native::Xbps => "xbps",
        }
    }

    /// Find the system package manager. `LAIH_PM=apt` (etc.) overrides.
    fn detect() -> Option<Native> {
        const ALL: [(Native, &str); 7] = [
            (Native::Pacman, "pacman"),
            (Native::Apt, "apt-get"),
            (Native::Dnf, "dnf"),
            (Native::Yum, "yum"),
            (Native::Zypper, "zypper"),
            (Native::Apk, "apk"),
            (Native::Xbps, "xbps-install"),
        ];
        if let Ok(want) = std::env::var("LAIH_PM") {
            return ALL.iter().find(|(n, _)| n.name() == want).map(|(n, _)| *n);
        }
        ALL.iter().find(|(_, cmd)| which(cmd)).map(|(n, _)| *n)
    }
}

/// Call `$f` in the module of the detected native package manager.
macro_rules! native {
    ($n:expr, $f:ident($($arg:expr),*)) => {
        match $n {
            Native::Pacman => pacman::$f($($arg),*),
            Native::Apt => apt::$f($($arg),*),
            Native::Dnf => dnf::$f($($arg),*),
            Native::Yum => yum::$f($($arg),*),
            Native::Zypper => zypper::$f($($arg),*),
            Native::Apk => apk::$f($($arg),*),
            Native::Xbps => xbps::$f($($arg),*),
        }
    };
}

#[derive(Clone, Debug)]
pub struct Backends {
    pub native: Option<Native>,
    /// "yay" or "paru" (Arch only).
    pub aur_helper: Option<String>,
    pub flatpak: bool,
    pub snap: bool,
    /// `checkupdates` (pacman-contrib) checks a fresh copy of the sync
    /// databases without root. Without it we fall back to `pacman -Qu`.
    pub checkupdates: bool,
    /// Prefix for commands that need root: ["sudo"], ["doas"], or nothing
    /// when already root.
    pub root_cmd: Vec<String>,
    /// Pretty distro name from /etc/os-release.
    pub distro: String,
    /// openSUSE Tumbleweed upgrades with `zypper dup`.
    pub tumbleweed: bool,
}

impl Backends {
    pub fn detect() -> Self {
        let native = Native::detect();
        let aur_helper = if native == Some(Native::Pacman) {
            ["yay", "paru"].into_iter().find(|h| which(h)).map(str::to_string)
        } else {
            None
        };
        let root = output("id", ["-u"]).trim() == "0";
        let root_cmd = if root {
            Vec::new()
        } else if !which("sudo") && which("doas") {
            vec!["doas".to_string()]
        } else {
            vec!["sudo".to_string()]
        };
        let os = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
        let field = |k: &str| {
            os.lines()
                .find_map(|l| l.strip_prefix(k)?.strip_prefix('='))
                .map(|v| v.trim_matches('"').to_string())
        };
        Backends {
            native,
            aur_helper,
            flatpak: which("flatpak"),
            snap: which("snap"),
            checkupdates: which("checkupdates"),
            root_cmd,
            distro: field("NAME").unwrap_or_else(|| "Linux".into()),
            tumbleweed: field("ID").is_some_and(|id| id.contains("tumbleweed")),
        }
    }

    /// Is there anything at all we can manage?
    pub fn any(&self) -> bool {
        self.native.is_some() || self.flatpak || self.snap
    }

    /// argv that runs as root: `sudo` + `args` + `rest`.
    pub(crate) fn sudo(&self, args: &[&str], rest: impl IntoIterator<Item = String>) -> Vec<String> {
        self.root_cmd.iter().cloned().chain(argv(args, rest)).collect()
    }
}

// ---- helpers shared by the modules ----------------------------------------

pub fn which(cmd: &str) -> bool {
    std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).any(|d| d.join(cmd).is_file()))
        .unwrap_or(false)
}

/// Run a command quietly and return its stdout (ANSI colors stripped).
pub(crate) fn output<I, S>(cmd: &str, args: I) -> String
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    Command::new(cmd)
        .args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map(|o| strip_ansi(&String::from_utf8_lossy(&o.stdout)))
        .unwrap_or_default()
}

fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for c in chars.by_ref() {
                    if c.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Escape regex characters so searches like "c++" work with tools that
/// take regular expressions (pacman -Ss, apt-cache search).
pub(crate) fn regex_escape(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if ".^$*+?()[]{}|\\".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

pub(crate) fn lines_set(s: &str) -> HashSet<String> {
    s.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect()
}

pub(crate) fn argv(parts: &[&str], rest: impl IntoIterator<Item = String>) -> Vec<String> {
    parts.iter().map(|s| s.to_string()).chain(rest).collect()
}

pub(crate) fn names(pkgs: &[Package]) -> Vec<String> {
    pkgs.iter().map(|p| p.name.clone()).collect()
}

/// Parse "Key : value" output (pacman, apt, dnf, zypper, xbps, snap).
/// Indented lines continue the previous value. Keys in `skip` are dropped
/// together with their continuation lines.
pub(crate) fn parse_kv(out: &str, skip: &[&str]) -> Vec<(String, String)> {
    let mut v = Vec::new();
    let mut skipping = false;
    for line in out.lines() {
        if line.trim().is_empty() {
            continue;
        }
        if line.starts_with(char::is_whitespace) {
            if skipping {
                continue;
            }
            let t = line.trim();
            let t = t.strip_prefix(':').map(str::trim).unwrap_or(t);
            v.push((String::new(), if t == "." { String::new() } else { t.to_string() }));
            continue;
        }
        match line.split_once(':') {
            Some((k, val)) => {
                let k = k.trim();
                skipping = skip.iter().any(|s| s.eq_ignore_ascii_case(k));
                if !skipping {
                    v.push((k.to_string(), val.trim().to_string()));
                }
            }
            None => {
                skipping = false;
                v.push((String::new(), line.trim().to_string()));
            }
        }
    }
    v
}

/// Keep one entry per name (the last one: usually the newest version).
pub(crate) fn dedupe(pkgs: Vec<Package>) -> Vec<Package> {
    let mut out: Vec<Package> = Vec::with_capacity(pkgs.len());
    let mut index = std::collections::HashMap::new();
    for p in pkgs {
        match index.get(&p.name) {
            Some(&i) => out[i] = p,
            None => {
                index.insert(p.name.clone(), out.len());
                out.push(p);
            }
        }
    }
    out
}

// ---- public API used by the app -------------------------------------------

/// Sources that can be searched on this machine.
pub fn search_sources(b: &Backends) -> Vec<Source> {
    let mut s = Vec::new();
    if b.native.is_some() {
        s.push(Source::Repo);
    }
    if b.aur_helper.is_some() {
        s.push(Source::Aur);
    }
    if b.flatpak {
        s.push(Source::Flatpak);
    }
    if b.snap {
        s.push(Source::Snap);
    }
    s
}

/// Search a single source (each source runs on its own thread so fast
/// ones can be shown before slow ones finish).
pub fn search_source(b: &Backends, source: Source, query: &str) -> Vec<Package> {
    let query = query.trim();
    if query.is_empty() {
        return Vec::new();
    }
    match source {
        Source::Repo => match b.native {
            Some(n) => native!(n, search(b, query)),
            None => Vec::new(),
        },
        Source::Aur => pacman::aur_search(b, query),
        Source::Flatpak => flatpak::search(query),
        Source::Snap => snap::search(query),
    }
}

/// Rank merged results and cap their number.
pub fn sort_results(pkgs: &mut Vec<Package>, query: &str) {
    let q = query.trim().to_lowercase();
    pkgs.sort_by_cached_key(|p| rank(p, &q));
    pkgs.truncate(MAX_RESULTS);
}

/// Lower is better: exact name, then prefix, then substring; distro repo
/// before flatpak / snap before AUR; shorter names first.
fn rank(p: &Package, q: &str) -> (u8, u8, usize, String) {
    let tier = |n: &str| {
        if n == q {
            0
        } else if n.starts_with(q) {
            1
        } else if n.contains(q) {
            2
        } else {
            3
        }
    };
    let name = p.name.to_lowercase();
    let display = p.display.to_lowercase();
    let src = match p.source {
        Source::Repo => 0,
        Source::Flatpak => 1,
        Source::Snap => 2,
        Source::Aur => 3,
    };
    (tier(&name).min(tier(&display)), src, name.len(), name)
}

/// Apps the user installed (explicitly, where the manager knows).
pub fn installed(b: &Backends) -> Vec<Package> {
    let mut pkgs = match b.native {
        Some(n) => native!(n, installed(b)),
        None => Vec::new(),
    };
    if b.flatpak {
        pkgs.extend(flatpak::installed());
    }
    if b.snap {
        pkgs.extend(snap::installed());
    }
    pkgs.sort_by_cached_key(|p| p.display.to_lowercase());
    pkgs
}

/// Full package information as (key, value) pairs. An empty key marks a
/// continuation line of the previous value.
pub fn details(b: &Backends, p: &Package) -> Vec<(String, String)> {
    match p.source {
        Source::Repo => match b.native {
            Some(n) => native!(n, details(b, p)),
            None => Vec::new(),
        },
        Source::Aur => pacman::details(b, p),
        Source::Flatpak => flatpak::details(p),
        Source::Snap => snap::details(p),
    }
}

fn split(pkgs: &[Package]) -> (Vec<Package>, Vec<Package>, Vec<Package>) {
    let of = |f: fn(Source) -> bool| pkgs.iter().filter(|p| f(p.source)).cloned().collect::<Vec<_>>();
    (
        of(|s| matches!(s, Source::Repo | Source::Aur)),
        of(|s| s == Source::Flatpak),
        of(|s| s == Source::Snap),
    )
}

/// Commands that install all `pkgs`, grouped so each tool runs once.
pub fn install_cmds(b: &Backends, pkgs: &[Package]) -> Result<Cmds, String> {
    let (native_pkgs, flat, snaps) = split(pkgs);
    if pkgs.iter().any(|p| p.source == Source::Aur) && b.aur_helper.is_none() {
        return Err("No AUR helper (yay/paru) found".into());
    }
    let mut cmds = Vec::new();
    if let (Some(n), false) = (b.native, native_pkgs.is_empty()) {
        cmds.extend(native!(n, install(b, &native_pkgs)));
    }
    cmds.extend(flatpak::install(&flat));
    cmds.extend(snap::install(b, &snaps));
    Ok(cmds)
}

/// Commands that remove all `pkgs`.
pub fn remove_cmds(b: &Backends, pkgs: &[Package]) -> Cmds {
    let (native_pkgs, flat, snaps) = split(pkgs);
    let mut cmds = Vec::new();
    if let (Some(n), false) = (b.native, native_pkgs.is_empty()) {
        cmds.extend(native!(n, remove(b, &native_pkgs)));
    }
    if !flat.is_empty() {
        cmds.push(argv(&["flatpak", "uninstall"], names(&flat)));
    }
    if !snaps.is_empty() {
        cmds.push(b.sudo(&["snap", "remove"], names(&snaps)));
    }
    cmds
}

/// Packages from one source that have a newer version available.
pub fn updates_source(b: &Backends, source: Source) -> Vec<Package> {
    match source {
        Source::Repo => match b.native {
            Some(n) => native!(n, updates(b)),
            None => Vec::new(),
        },
        Source::Aur => pacman::aur_updates(b),
        Source::Flatpak => flatpak::updates(),
        Source::Snap => snap::updates(),
    }
}

/// Commands that update `pkgs`, plus an optional note for the user.
pub fn update_cmds(b: &Backends, pkgs: &[Package]) -> (Cmds, Option<String>) {
    let (native_pkgs, flat, snaps) = split(pkgs);
    let mut cmds = Vec::new();
    let mut note = None;
    if let (Some(n), false) = (b.native, native_pkgs.is_empty()) {
        if n == Native::Pacman && native_pkgs.iter().any(|p| p.source == Source::Repo) {
            note = Some(
                "Arch can't update repo packages one at a time (partial upgrades break \
                 things), so this runs a full system update: every repo and AUR update \
                 gets installed."
                    .to_string(),
            );
        }
        cmds.extend(native!(n, update(b, &native_pkgs)));
    }
    if !flat.is_empty() {
        cmds.push(argv(&["flatpak", "update"], names(&flat)));
    }
    if !snaps.is_empty() {
        cmds.push(b.sudo(&["snap", "refresh"], names(&snaps)));
    }
    (cmds, note)
}

/// Update everything: system packages, Flatpak apps and snaps.
pub fn full_update_cmds(b: &Backends) -> Cmds {
    let mut cmds = match b.native {
        Some(n) => native!(n, full_update(b)),
        None => Vec::new(),
    };
    if b.flatpak {
        cmds.push(argv(&["flatpak", "update"], []));
    }
    if b.snap {
        cmds.push(b.sudo(&["snap", "refresh"], []));
    }
    cmds
}
