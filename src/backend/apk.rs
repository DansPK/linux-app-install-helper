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
    let args = ["search", "-v"].into_iter().chain(q.split_whitespace());
    parse_search(&output("apk", args), &installed_set())
}

fn parse_search(out: &str, installed: &HashSet<String>) -> Vec<Package> {
    let pkgs = out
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
    let versions = output("apk", ["info", "-v"]);
    parse_world(&std::fs::read_to_string("/etc/apk/world").unwrap_or_default(), &versions)
}

fn parse_world(world: &str, info_v: &str) -> Vec<Package> {
    let versions: std::collections::HashMap<String, String> =
        info_v.lines().map(|l| split_pkgver(l.trim())).collect();
    world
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
    parse_info(&output("apk", ["info", "-a", &p.name]))
}

fn parse_info(out: &str) -> Vec<(String, String)> {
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
    parse_version(&output("apk", ["version", "-l", "<"]))
}

fn parse_version(out: &str) -> Vec<Package> {
    out.lines()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkgver_split() {
        assert_eq!(split_pkgver("py3-foo-1.2.3-r0"), ("py3-foo".into(), "1.2.3-r0".into()));
        assert_eq!(split_pkgver("neovim-0.12.2-r1"), ("neovim".into(), "0.12.2-r1".into()));
        assert_eq!(split_pkgver("odd"), ("odd".into(), String::new()));
    }

    #[test]
    fn search_output() {
        let out = "fzf-neovim-0.75.0-r0 - fzf vim plugin for neovim\n\
                   neovim-0.12.2-r1 - Vim-fork focused on extensibility and agility\n";
        let p = parse_search(out, &HashSet::from(["neovim".to_string()]));
        assert_eq!(p.len(), 2);
        assert_eq!(
            (p[1].name.as_str(), p[1].version.as_str(), p[1].installed),
            ("neovim", "0.12.2-r1", true)
        );
    }

    #[test]
    fn world_with_constraints() {
        let world = "alpine-baselayout\nbusybox>=1.36\nfoo@testing\n";
        let info = "alpine-baselayout-3.8.0-r0\nbusybox-1.37.0-r12\n";
        let p = parse_world(world, info);
        assert_eq!(
            p.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
            ["alpine-baselayout", "busybox", "foo"]
        );
        assert_eq!(p[1].version, "1.37.0-r12");
    }

    #[test]
    fn info_blocks() {
        let out =
            "neovim-0.12.2-r1 description:\nVim-fork\n\nneovim-0.12.2-r1 webpage:\nhttps://neovim.io/\n\n\
                   neovim-0.12.2-r1 depends on:\nlua5.1-lpeg\ntree-sitter-c\n";
        let kv = parse_info(out);
        assert_eq!(kv[0], ("Webpage".into(), "https://neovim.io/".into()), "description is skipped");
        assert_eq!(kv[1], ("Depends on".into(), "lua5.1-lpeg".into()));
        assert_eq!(kv[2], (String::new(), "tree-sitter-c".into()));
    }

    #[test]
    fn version_output() {
        let out = "Installed:                                Available:\nmusl-1.2.5-r9   <  1.2.5-r10\n";
        let p = parse_version(out);
        assert_eq!(p.len(), 1);
        assert_eq!((p[0].name.as_str(), p[0].version.as_str()), ("musl", "1.2.5-r9"));
        assert_eq!(p[0].new_version.as_deref(), Some("1.2.5-r10"));
    }
}
