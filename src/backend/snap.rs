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
    parse_list(&output("snap", ["list"]))
}

fn parse_list(out: &str) -> HashMap<String, (String, String)> {
    rows(out)
        .into_iter()
        .map(|r| (r[0].to_string(), (r[1].to_string(), r.get(5).copied().unwrap_or("").to_string())))
        .collect()
}

/// `snap find`: Name Version Publisher Notes Summary...
pub fn search(q: &str) -> Vec<Package> {
    parse_find(&output("snap", ["find", q]), &installed_map())
}

fn parse_find(out: &str, installed: &HashMap<String, (String, String)>) -> Vec<Package> {
    rows(out)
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
    user_snaps(installed_map())
}

fn user_snaps(map: HashMap<String, (String, String)>) -> Vec<Package> {
    map.into_iter()
        .filter(|(_, (_, notes))| {
            !notes.contains("base") && !notes.contains("snapd") && !notes.contains("core")
        })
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
    parse_refresh(&output("snap", ["refresh", "--list"]), &installed_map())
}

/// Only rows for installed snaps count, so messages like "All snaps up
/// to date." are never mistaken for a package.
fn parse_refresh(out: &str, current: &HashMap<String, (String, String)>) -> Vec<Package> {
    rows(out)
        .into_iter()
        .filter(|r| current.contains_key(r[0]))
        .map(|r| {
            let old = current.get(r[0]).map(|(v, _)| v.as_str()).unwrap_or("");
            Package::update(Source::Snap, "snap", r[0], old, r[1])
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = "Name     Version   Rev    Tracking       Publisher   Notes\n\
                        core22   20240111  1122   latest/stable  canonical✓  base\n\
                        firefox  133.0     5000   latest/stable  mozilla✓    -\n\
                        code     1.95      170    latest/stable  vscode✓     classic\n\
                        snapd    2.61      20671  latest/stable  canonical✓  snapd\n";

    #[test]
    fn list_and_user_snaps() {
        let map = parse_list(LIST);
        assert_eq!(map.len(), 4);
        let mut user = user_snaps(map);
        user.sort_by(|a, b| a.name.cmp(&b.name));
        assert_eq!(user.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["code", "firefox"]);
        assert_eq!(user[0].repo, "classic");
    }

    #[test]
    fn find_output() {
        let out = "Name     Version  Publisher  Notes    Summary\n\
                   firefox  134.0    mozilla✓   -        Mozilla Firefox web browser\n\
                   code     1.96     vscode✓    classic  Code editing. Redefined.\n";
        let p = parse_find(out, &parse_list(LIST));
        assert_eq!(p.len(), 2);
        assert_eq!((p[0].name.as_str(), p[0].repo.as_str(), p[0].installed), ("firefox", "snap", true));
        assert_eq!(p[0].description, "Mozilla Firefox web browser");
        assert_eq!(p[1].repo, "classic");
    }

    #[test]
    fn refresh_list() {
        let out =
            "Name     Version  Rev   Size   Publisher  Notes\nfirefox  134.0    5100  250MB  mozilla✓   -\n";
        let p = parse_refresh(out, &parse_list(LIST));
        assert_eq!((p[0].version.as_str(), p[0].new_version.as_deref()), ("133.0", Some("134.0")));
        assert!(parse_refresh("All snaps up to date.\n", &parse_list(LIST)).is_empty());
    }

    #[test]
    fn classic_snaps_install_separately() {
        let b = test_backends(Native::Apt);
        let a = Package::new(Source::Snap, "snap", "firefox", "", "", false);
        let c = Package::new(Source::Snap, "classic", "code", "", "", false);
        assert_eq!(
            install(&b, &[a, c]),
            vec![
                argv(&["sudo", "snap", "install", "firefox"], []),
                argv(&["sudo", "snap", "install", "--classic", "code"], [])
            ]
        );
    }
}
