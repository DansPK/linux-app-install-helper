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
    parse_list(&output("xbps-query", ["-l"]))
}

fn parse_list(out: &str) -> HashMap<String, (String, String)> {
    out.lines()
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
    parse_search(&output("xbps-query", ["-Rs", q]))
}

fn parse_search(out: &str) -> Vec<Package> {
    out.lines()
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
    parse_updates(&output("xbps-install", ["-un"]), &installed_map())
}

fn parse_updates(out: &str, current: &HashMap<String, (String, String)>) -> Vec<Package> {
    out.lines()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_output() {
        let out = "[-] bob-4.1.7_1            Version manager for neovim\n\
                   [*] neovim-0.12.7_1        Fork of Vim aiming to improve user experience\n";
        let p = parse_search(out);
        assert_eq!(p.len(), 2);
        assert_eq!((p[1].name.as_str(), p[1].version.as_str(), p[1].installed), ("neovim", "0.12.7_1", true));
        assert_eq!(p[0].description, "Version manager for neovim");
        assert!(!p[0].installed);
    }

    #[test]
    fn list_and_updates() {
        let list = parse_list(
            "ii acl-2.4.0_1                      Access Control List\n\
                               ii libssl3-3.5.9_1                  OpenSSL\n",
        );
        assert_eq!(list["acl"], ("2.4.0_1".into(), "Access Control List".into()));
        let out =
            "libssl3-3.5.10_1 update x86_64 https://repo-default.voidlinux.org/current 1065048 444175\n\
                   other-1_1 install x86_64 repo 1 1\n";
        let p = parse_updates(out, &list);
        assert_eq!(p.len(), 1, "only updates, not new installs");
        assert_eq!((p[0].name.as_str(), p[0].version.as_str()), ("libssl3", "3.5.9_1"));
        assert_eq!(p[0].new_version.as_deref(), Some("3.5.10_1"));
    }
}
