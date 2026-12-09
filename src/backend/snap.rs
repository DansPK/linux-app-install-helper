//! Snap (Ubuntu and anywhere snapd is installed).
//!
//! `repo` is "classic" for snaps that need `--classic` confinement and
//! "snap" otherwise.

use super::*;
use std::collections::HashMap;

/// Rows of `snap list` / `snap find` / `snap refresh --list`, header
/// removed, split on whitespace.
fn rows(out: &str) -> Vec<Vec<&str>> {
    out.lines()
        .filter(|l| !l.starts_with("Name ") && !l.trim().is_empty())
        .map(|l| l.split_whitespace().collect::<Vec<_>>())
        .filter(|r| r.len() >= 2)
        .collect()
}

/// `snap list`: Name Version Rev Tracking Publisher Notes -> name -> (version, notes)
fn installed_map() -> HashMap<String, (String, String)> {
    let out = output("snap", ["list"]);
    rows(&out)
        .into_iter()
        .map(|r| (r[0].to_string(), (r[1].to_string(), r.get(5).copied().unwrap_or("").to_string())))
        .collect()
}

/// `snap find`: Name Version Publisher Notes Summary...
pub fn search(q: &str) -> Vec<Package> {
    let installed = installed_map();
    let out = output("snap", ["find", q]);
    rows(&out)
        .into_iter()
        .filter(|r| r.len() >= 4)
        .map(|r| {
            let repo = if r[3].contains("classic") { "classic" } else { "snap" };
            let summary = r[4..].join(" ");
            Package::new(Source::Snap, repo, r[0], r[1], summary, installed.contains_key(r[0]))
        })
        .collect()
}

/// Installed snaps, without bases, snapd and core runtimes.
pub fn installed() -> Vec<Package> {
    installed_map()
        .into_iter()
        .filter(|(_, (_, notes))| !notes.contains("base") && !notes.contains("snapd") && !notes.contains("core"))
        .map(|(name, (ver, notes))| {
            let repo = if notes.contains("classic") { "classic" } else { "snap" };
            Package::new(Source::Snap, repo, name, ver, "", true)
        })
        .collect()
}

pub fn details(p: &Package) -> Vec<(String, String)> {
    parse_kv(&output("snap", ["info", &p.name]), &["name"])
}

/// Normal snaps in one command; classic ones each need `--classic`.
pub fn install(b: &Backends, pkgs: &[Package]) -> Cmds {
    let (classic, normal): (Vec<&Package>, Vec<&Package>) = pkgs.iter().partition(|p| p.repo == "classic");
    let mut cmds = Vec::new();
    if !normal.is_empty() {
        cmds.push(b.sudo(&["snap", "install"], normal.iter().map(|p| p.name.clone())));
    }
    for p in classic {
        cmds.push(b.sudo(&["snap", "install", "--classic"], [p.name.clone()]));
    }
    cmds
}

/// `snap refresh --list`: Name Version Rev Size Publisher Notes
pub fn updates() -> Vec<Package> {
    let current = installed_map();
    let out = output("snap", ["refresh", "--list"]);
    rows(&out)
        .into_iter()
        .map(|r| {
            let old = current.get(r[0]).map(|(v, _)| v.as_str()).unwrap_or("");
            Package::update(Source::Snap, "snap", r[0], old, r[1])
        })
        .collect()
}
