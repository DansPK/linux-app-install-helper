//! Arch Linux: pacman, plus the AUR through yay / paru.

use super::*;

/// Parse `pacman -Ss` / `yay -Ssa` style output:
/// ```text
/// extra/firefox 161.0.1-1 [installed]
///     Fast, Private & Safe Web Browser
/// ```
fn parse_ss(out: &str, source: Source, installed: &HashSet<String>) -> Vec<Package> {
    let mut pkgs: Vec<Package> = Vec::new();
    for line in out.lines() {
        if line.starts_with(char::is_whitespace) {
            if let Some(p) = pkgs.last_mut() {
                if !p.description.is_empty() {
                    p.description.push(' ');
                }
                p.description.push_str(line.trim());
            }
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some((repo, name)) = parts.next().and_then(|id| id.split_once('/')) else {
            continue;
        };
        let version = parts.next().unwrap_or_default();
        pkgs.push(Package::new(source, repo, name, version, "", installed.contains(name)));
    }
    pkgs
}

fn installed_set() -> HashSet<String> {
    lines_set(&output("pacman", ["-Qq"]))
}

pub fn search(_b: &Backends, q: &str) -> Vec<Package> {
    let args = std::iter::once("-Ss".to_string()).chain(q.split_whitespace().map(regex_escape));
    parse_ss(&output("pacman", args), Source::Repo, &installed_set())
}

pub fn aur_search(b: &Backends, q: &str) -> Vec<Package> {
    match &b.aur_helper {
        Some(h) => {
            let args = std::iter::once("-Ssa").chain(q.split_whitespace());
            parse_ss(&output(h, args), Source::Aur, &installed_set())
        }
        None => Vec::new(),
    }
}

/// Explicitly installed packages; foreign ones are labelled AUR.
pub fn installed(_b: &Backends) -> Vec<Package> {
    let foreign = lines_set(&output("pacman", ["-Qqm"]));
    let mut pkgs = Vec::new();
    let mut cur: Option<Package> = None;
    for line in output("pacman", ["-Qie"]).lines().chain(std::iter::once("")) {
        if line.trim().is_empty() {
            pkgs.extend(cur.take());
            continue;
        }
        let Some((k, v)) = line.split_once(':') else { continue };
        let v = v.trim();
        match k.trim() {
            "Name" => {
                let aur = foreign.contains(v);
                cur = Some(Package::new(
                    if aur { Source::Aur } else { Source::Repo },
                    if aur { "aur" } else { "local" },
                    v,
                    "",
                    "",
                    true,
                ));
            }
            "Version" => cur.iter_mut().for_each(|p| p.version = v.to_string()),
            "Description" => cur.iter_mut().for_each(|p| p.description = v.to_string()),
            _ => {}
        }
    }
    pkgs
}

/// Details for repo and AUR packages.
pub fn details(b: &Backends, p: &Package) -> Vec<(String, String)> {
    let out = if p.installed {
        output("pacman", ["-Qi", &p.name])
    } else if p.source == Source::Aur {
        match &b.aur_helper {
            Some(h) => output(h, ["-Sia", &p.name]),
            None => String::new(),
        }
    } else {
        output("pacman", ["-Si", &format!("{}/{}", p.repo, p.name)])
    };
    parse_kv(&out, &["Name", "Description"])
}

/// Repo + AUR go through the AUR helper together (or pacman when there is
/// no AUR package).
pub fn install(b: &Backends, pkgs: &[Package]) -> Cmds {
    let ids: Vec<String> = pkgs
        .iter()
        .map(|p| match p.source {
            Source::Aur => format!("aur/{}", p.name),
            _ => format!("{}/{}", p.repo, p.name),
        })
        .collect();
    let any_aur = pkgs.iter().any(|p| p.source == Source::Aur);
    match &b.aur_helper {
        Some(h) if any_aur => vec![argv(&[h, "-S", "--needed"], ids)],
        _ => vec![b.sudo(&["pacman", "-S", "--needed"], ids)],
    }
}

pub fn remove(b: &Backends, pkgs: &[Package]) -> Cmds {
    vec![b.sudo(&["pacman", "-Rns"], names(pkgs))]
}

/// Parse "name old -> new" lines (checkupdates, pacman -Qu, yay/paru -Qua).
fn parse_updates(out: &str, source: Source) -> Vec<Package> {
    let repo = if source == Source::Aur { "aur" } else { "local" };
    out.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            (f.len() >= 4 && f[2] == "->").then(|| Package::update(source, repo, f[0], f[1], f[3]))
        })
        .collect()
}

pub fn updates(b: &Backends) -> Vec<Package> {
    if b.checkupdates {
        parse_updates(&output("checkupdates", ["--nocolor"]), Source::Repo)
    } else {
        parse_updates(&output("pacman", ["-Qu"]), Source::Repo)
    }
}

pub fn aur_updates(b: &Backends) -> Vec<Package> {
    match &b.aur_helper {
        Some(h) => parse_updates(&output(h, ["-Qua"]), Source::Aur),
        None => Vec::new(),
    }
}

/// Any repo package means a full system upgrade (no partial upgrades on
/// Arch); AUR-only updates can be done one by one.
pub fn update(b: &Backends, pkgs: &[Package]) -> Cmds {
    if pkgs.iter().any(|p| p.source == Source::Repo) {
        return full_update(b);
    }
    let aur: Vec<String> = pkgs.iter().map(|p| format!("aur/{}", p.name)).collect();
    match &b.aur_helper {
        Some(h) if !aur.is_empty() => vec![argv(&[h, "-S"], aur)],
        _ => Vec::new(),
    }
}

pub fn full_update(b: &Backends) -> Cmds {
    match &b.aur_helper {
        // The helper's -Syu also covers every AUR update.
        Some(h) => vec![argv(&[h, "-Syu"], [])],
        None => vec![b.sudo(&["pacman", "-Syu"], [])],
    }
}
