//! Flatpak (any distro).

use super::*;
use std::collections::HashMap;

fn installed_set() -> HashSet<String> {
    lines_set(&output("flatpak", ["list", "--app", "--columns=application"]))
}

/// Split a tab separated flatpak row; `None` for empty rows.
fn row(l: &str) -> Option<Vec<String>> {
    let f: Vec<String> = l.split('\t').map(|s| s.trim().to_string()).collect();
    (f.len() >= 2 && !f[0].is_empty()).then_some(f)
}

fn get(f: &[String], i: usize) -> String {
    f.get(i).cloned().unwrap_or_default()
}

/// Pretty name if there is one, else the app id.
fn with_display(mut p: Package, name: String) -> Package {
    if !name.is_empty() {
        p.display = name;
    }
    p
}

pub fn search(q: &str) -> Vec<Package> {
    let installed = installed_set();
    let out = output("flatpak", ["search", "--columns=application,name,description,version,remotes", q]);
    out.lines()
        .filter_map(row)
        .map(|f| {
            let remote = get(&f, 4).split(',').next().unwrap_or_default().to_string();
            let remote = if remote.is_empty() { "flathub".into() } else { remote };
            let inst = installed.contains(&f[0]);
            let p = Package::new(Source::Flatpak, remote, &f[0], get(&f, 3), get(&f, 2), inst);
            with_display(p, get(&f, 1))
        })
        .collect()
}

pub fn installed() -> Vec<Package> {
    let out = output("flatpak", ["list", "--app", "--columns=application,name,version,origin,description"]);
    out.lines()
        .filter_map(row)
        .map(|f| {
            let p = Package::new(Source::Flatpak, get(&f, 3), &f[0], get(&f, 2), get(&f, 4), true);
            with_display(p, get(&f, 1))
        })
        .collect()
}

pub fn details(p: &Package) -> Vec<(String, String)> {
    let out = if p.installed {
        output("flatpak", ["info", &p.name])
    } else {
        output("flatpak", ["remote-info", &p.repo, &p.name])
    };
    // flatpak right-aligns its keys: "          ID: org.foo.Bar"
    out.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| match l.split_once(": ") {
            Some((k, v)) => (k.trim().to_string(), v.trim().to_string()),
            None => (String::new(), l.to_string()),
        })
        .collect()
}

/// One `flatpak install` per remote.
pub fn install(pkgs: &[Package]) -> Cmds {
    let mut remotes: Vec<&str> = Vec::new();
    for p in pkgs {
        if !remotes.contains(&p.repo.as_str()) {
            remotes.push(&p.repo);
        }
    }
    remotes
        .into_iter()
        .map(|r| {
            let apps = pkgs.iter().filter(|p| p.repo == r).map(|p| p.name.clone());
            argv(&["flatpak", "install", r], apps)
        })
        .collect()
}

pub fn updates() -> Vec<Package> {
    let current: HashMap<String, String> = output("flatpak", ["list", "--app", "--columns=application,version"])
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .map(|(a, v)| (a.trim().to_string(), v.trim().to_string()))
        .collect();
    let out = output("flatpak", ["remote-ls", "--updates", "--app", "--columns=application,name,version,origin"]);
    out.lines()
        .filter_map(row)
        .map(|f| {
            let old = current.get(&f[0]).cloned().unwrap_or_default();
            let p = Package::update(Source::Flatpak, &get(&f, 3), &f[0], &old, &get(&f, 2));
            with_display(p, get(&f, 1))
        })
        .collect()
}
