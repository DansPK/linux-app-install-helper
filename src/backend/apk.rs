//! Alpine Linux: apk.

use super::*;

/// "py3-foo-1.2.3-r0" -> ("py3-foo", "1.2.3-r0")
fn split_pkgver(s: &str) -> (String, String) {
    let mut it = s.rsplitn(3, '-');
    match (it.next(), it.next(), it.next()) {
        (Some(rel), Some(ver), Some(name)) => (name.to_string(), format!("{ver}-{rel}")),
        _ => (s.to_string(), String::new()),
    }
}

fn installed_set() -> HashSet<String> {
    lines_set(&output("apk", ["info"]))
}

/// `apk search -v`: "neovim-0.12.2-r1 - Vim-fork focused on ..."
pub fn search(_b: &Backends, q: &str) -> Vec<Package> {
    let installed = installed_set();
    let args = ["search", "-v"].into_iter().chain(q.split_whitespace());
    let pkgs = output("apk", args)
        .lines()
        .filter_map(|l| {
            let (pkgver, desc) = l.split_once(" - ")?;
            let (name, ver) = split_pkgver(pkgver.trim());
            let inst = installed.contains(&name);
            Some(Package::new(Source::Repo, "apk", name, ver, desc.trim(), inst))
        })
        .collect();
    dedupe(pkgs)
}

/// Packages in /etc/apk/world (what the user asked for).
pub fn installed(_b: &Backends) -> Vec<Package> {
    let versions: std::collections::HashMap<String, String> =
        output("apk", ["info", "-v"]).lines().map(|l| split_pkgver(l.trim())).collect();
    std::fs::read_to_string("/etc/apk/world")
        .unwrap_or_default()
        .split_whitespace()
        .map(|w| w.split(['<', '>', '=', '~', '@']).next().unwrap_or(w).to_string())
        .filter(|n| !n.is_empty())
        .map(|n| {
            let ver = versions.get(&n).cloned().unwrap_or_default();
            Package::new(Source::Repo, "apk", n, ver, "", true)
        })
        .collect()
}

/// `apk info -a` prints blocks like:
/// ```text
/// neovim-0.12.2-r1 webpage:
/// https://neovim.io/
/// ```
pub fn details(_b: &Backends, p: &Package) -> Vec<(String, String)> {
    let out = output("apk", ["info", "-a", &p.name]);
    let mut v = Vec::new();
    let mut key: Option<String> = None;
    let mut first = true;
    for line in out.lines() {
        let t = line.trim();
        if t.is_empty() {
            key = None;
            continue;
        }
        if key.is_none() && t.ends_with(':') {
            if let Some((_, k)) = t.split_once(' ') {
                let k = k.trim_end_matches(':');
                let mut c = k.chars();
                key = Some(c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default());
                first = true;
                continue;
            }
        }
        match &key {
            Some(k) if k == "Description" => {}
            Some(k) => {
                v.push((if first { k.clone() } else { String::new() }, t.to_string()));
                first = false;
            }
            None => v.push((String::new(), t.to_string())),
        }
    }
    v
}

pub fn install(b: &Backends, pkgs: &[Package]) -> Cmds {
    vec![b.sudo(&["apk", "add"], names(pkgs))]
}

pub fn remove(b: &Backends, pkgs: &[Package]) -> Cmds {
    vec![b.sudo(&["apk", "del"], names(pkgs))]
}

/// `apk version -l '<'`: "name-oldver   <  newver"
pub fn updates(_b: &Backends) -> Vec<Package> {
    output("apk", ["version", "-l", "<"])
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            if f.len() != 3 || f[1] != "<" {
                return None;
            }
            let (name, old) = split_pkgver(f[0]);
            Some(Package::update(Source::Repo, "apk", &name, &old, f[2]))
        })
        .collect()
}

pub fn update(b: &Backends, pkgs: &[Package]) -> Cmds {
    vec![b.sudo(&["apk", "add", "--upgrade"], names(pkgs))]
}

pub fn full_update(b: &Backends) -> Cmds {
    vec![b.sudo(&["apk", "update"], []), b.sudo(&["apk", "upgrade"], [])]
}
