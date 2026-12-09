//! Debian, Ubuntu, Mint, Pop!_OS...: apt / dpkg.

use super::*;

/// Names of installed packages (dpkg status "ii").
fn installed_set() -> HashSet<String> {
    output("dpkg-query", ["-W", "-f=${db:Status-Abbrev}\t${Package}\n"])
        .lines()
        .filter_map(|l| {
            let (status, name) = l.split_once('\t')?;
            status.starts_with("ii").then(|| name.trim().to_string())
        })
        .collect()
}

/// `apt-cache search` output: "name - summary".
pub fn search(_b: &Backends, q: &str) -> Vec<Package> {
    let installed = installed_set();
    let args = std::iter::once("search".to_string()).chain(q.split_whitespace().map(regex_escape));
    output("apt-cache", args)
        .lines()
        .filter_map(|l| {
            let (name, desc) = l.split_once(" - ")?;
            let name = name.trim();
            Some(Package::new(Source::Repo, "apt", name, "", desc.trim(), installed.contains(name)))
        })
        .collect()
}

/// Manually installed packages (all installed ones if apt-mark knows none).
pub fn installed(_b: &Backends) -> Vec<Package> {
    let manual = lines_set(&output("apt-mark", ["showmanual"]));
    output(
        "dpkg-query",
        ["-W", "-f=${db:Status-Abbrev}\t${Package}\t${Version}\t${binary:Summary}\n"],
    )
    .lines()
    .filter_map(|l| {
        let f: Vec<&str> = l.split('\t').collect();
        if f.len() < 4 || !f[0].starts_with("ii") {
            return None;
        }
        let name = f[1].trim();
        (manual.is_empty() || manual.contains(name))
            .then(|| Package::new(Source::Repo, "apt", name, f[2].trim(), f[3].trim(), true))
    })
    .collect()
}

pub fn details(_b: &Backends, p: &Package) -> Vec<(String, String)> {
    parse_kv(
        &output("apt-cache", ["show", "--no-all-versions", &p.name]),
        &["Package", "Description-md5", "MD5sum", "SHA1", "SHA256", "SHA512", "Filename"],
    )
}

pub fn install(b: &Backends, pkgs: &[Package]) -> Cmds {
    vec![b.sudo(&["apt", "install"], names(pkgs))]
}

pub fn remove(b: &Backends, pkgs: &[Package]) -> Cmds {
    vec![b.sudo(&["apt", "remove"], names(pkgs))]
}

/// `apt list --upgradable`:
/// "libc6/stable-security 2.41-12+deb13u6 amd64 [upgradable from: 2.41-12+deb13u5]"
/// Uses the package lists from the last `apt update`.
pub fn updates(_b: &Backends) -> Vec<Package> {
    output("apt", ["list", "--upgradable"])
        .lines()
        .filter_map(|l| {
            let (_, old) = l.split_once("[upgradable from: ")?;
            let mut f = l.split_whitespace();
            let (name, repo) = f.next()?.split_once('/')?;
            let new = f.next()?;
            Some(Package::update(Source::Repo, repo, name, old.trim_end_matches(']').trim(), new))
        })
        .collect()
}

pub fn update(b: &Backends, pkgs: &[Package]) -> Cmds {
    vec![b.sudo(&["apt", "install", "--only-upgrade"], names(pkgs))]
}

pub fn full_update(b: &Backends) -> Cmds {
    vec![b.sudo(&["apt", "update"], []), b.sudo(&["apt", "upgrade"], [])]
}
