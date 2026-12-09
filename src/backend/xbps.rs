//! Void Linux: xbps.

use super::*;
use std::collections::HashMap;

/// "neovim-0.12.7_1" -> ("neovim", "0.12.7_1")
fn split_pkgver(s: &str) -> (String, String) {
    match s.rsplit_once('-') {
        Some((n, v)) => (n.to_string(), v.to_string()),
        None => (s.to_string(), String::new()),
    }
}

/// `xbps-query -l`: "ii pkgver   description" -> name -> (version, description)
fn installed_map() -> HashMap<String, (String, String)> {
    output("xbps-query", ["-l"])
        .lines()
        .filter_map(|l| {
            let mut f = l.trim().splitn(3, char::is_whitespace);
            let (_state, pkgver) = (f.next()?, f.next()?);
            let (name, ver) = split_pkgver(pkgver);
            Some((name, (ver, f.next().unwrap_or_default().trim().to_string())))
        })
        .collect()
}

/// `xbps-query -Rs`: "[*] neovim-0.12.7_1   Fork of Vim ..." ([*] = installed)
pub fn search(_b: &Backends, q: &str) -> Vec<Package> {
    output("xbps-query", ["-Rs", q])
        .lines()
        .filter_map(|l| {
            let installed = l.starts_with("[*]");
            let rest = l.get(3..)?.trim();
            let (pkgver, desc) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
            let (name, ver) = split_pkgver(pkgver);
            Some(Package::new(Source::Repo, "xbps", name, ver, desc.trim(), installed))
        })
        .collect()
}

/// Manually installed packages (`xbps-query -m`).
pub fn installed(_b: &Backends) -> Vec<Package> {
    let all = installed_map();
    output("xbps-query", ["-m"])
        .lines()
        .map(|l| split_pkgver(l.trim()).0)
        .filter(|n| !n.is_empty())
        .map(|n| {
            let (ver, desc) = all.get(&n).cloned().unwrap_or_default();
            Package::new(Source::Repo, "xbps", n, ver, desc, true)
        })
        .collect()
}

pub fn details(_b: &Backends, p: &Package) -> Vec<(String, String)> {
    parse_kv(&output("xbps-query", ["-R", &p.name]), &["pkgname", "short_desc"])
}

pub fn install(b: &Backends, pkgs: &[Package]) -> Cmds {
    vec![b.sudo(&["xbps-install"], names(pkgs))]
}

pub fn remove(b: &Backends, pkgs: &[Package]) -> Cmds {
    vec![b.sudo(&["xbps-remove", "-R"], names(pkgs))]
}

/// Dry run of an update: "pkgver update arch repo ..." lines.
pub fn updates(_b: &Backends) -> Vec<Package> {
    let current = installed_map();
    output("xbps-install", ["-un"])
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            if f.len() < 2 || f[1] != "update" {
                return None;
            }
            let (name, new) = split_pkgver(f[0]);
            let old = current.get(&name).map(|(v, _)| v.as_str()).unwrap_or("");
            Some(Package::update(Source::Repo, "xbps", &name, old, &new))
        })
        .collect()
}

pub fn update(b: &Backends, pkgs: &[Package]) -> Cmds {
    vec![b.sudo(&["xbps-install", "-u"], names(pkgs))]
}

pub fn full_update(b: &Backends) -> Cmds {
    vec![b.sudo(&["xbps-install", "-Su"], [])]
}
