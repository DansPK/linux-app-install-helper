//! Fedora, RHEL 8+, Rocky, Alma, CentOS Stream: dnf (dnf4 and dnf5).

use super::*;

/// Query format. dnf5 prints "\t" literally, so use '|' as separator
/// (summary comes last, so a '|' inside it is harmless).
const QF: &str = "%{name}|%{evr}|%{summary}\n";

fn rpm_installed() -> HashSet<String> {
    lines_set(&output("rpm", ["-qa", "--qf", "%{NAME}\n"]))
}

/// Parse lines produced with `QF`.
fn parse_qf(out: &str, installed: impl Fn(&str) -> bool) -> Vec<Package> {
    let pkgs = out
        .lines()
        .filter_map(|l| {
            let mut f = l.splitn(3, '|');
            let (name, ver) = (f.next()?.trim(), f.next()?.trim());
            if name.is_empty() {
                return None;
            }
            let summary = f.next().unwrap_or_default().trim();
            Some(Package::new(Source::Repo, "dnf", name, ver, summary, installed(name)))
        })
        .collect();
    dedupe(pkgs)
}

/// Matches package names containing every word, e.g. "*neo*vim*".
pub fn search(_b: &Backends, q: &str) -> Vec<Package> {
    let installed = rpm_installed();
    let pattern = format!("*{}*", q.to_lowercase().split_whitespace().collect::<Vec<_>>().join("*"));
    let out = output("dnf", ["repoquery", "-q", "--qf", QF, &pattern]);
    parse_qf(&out, |n| installed.contains(n))
}

/// User-installed packages (falls back to every installed rpm).
pub fn installed(_b: &Backends) -> Vec<Package> {
    let out = output("dnf", ["repoquery", "-q", "--userinstalled", "--qf", QF]);
    let pkgs = parse_qf(&out, |_| true);
    if !pkgs.is_empty() {
        return pkgs;
    }
    parse_qf(&output("rpm", ["-qa", "--qf", "%{NAME}|%{VERSION}-%{RELEASE}|%{SUMMARY}\n"]), |_| true)
}

pub fn details(_b: &Backends, p: &Package) -> Vec<(String, String)> {
    parse_kv(&output("dnf", ["info", "-q", &p.name]), &["Name"])
}

pub fn install(b: &Backends, pkgs: &[Package]) -> Cmds {
    vec![b.sudo(&["dnf", "install"], names(pkgs))]
}

pub fn remove(b: &Backends, pkgs: &[Package]) -> Cmds {
    vec![b.sudo(&["dnf", "remove"], names(pkgs))]
}

/// Installed "name -> version-release" map from rpm.
pub(crate) fn rpm_versions() -> std::collections::HashMap<String, String> {
    output("rpm", ["-qa", "--qf", "%{NAME}|%{VERSION}-%{RELEASE}\n"])
        .lines()
        .filter_map(|l| l.split_once('|'))
        .map(|(n, v)| (n.trim().to_string(), v.trim().to_string()))
        .collect()
}

pub fn updates(_b: &Backends) -> Vec<Package> {
    let current = rpm_versions();
    let out = output("dnf", ["repoquery", "-q", "--upgrades", "--qf", "%{name}|%{evr}\n"]);
    let pkgs = out
        .lines()
        .filter_map(|l| {
            let (name, new) = l.split_once('|')?;
            let name = name.trim();
            let old = current.get(name).map(String::as_str).unwrap_or("");
            Some(Package::update(Source::Repo, "dnf", name, old, new.trim()))
        })
        .collect();
    dedupe(pkgs)
}

pub fn update(b: &Backends, pkgs: &[Package]) -> Cmds {
    vec![b.sudo(&["dnf", "upgrade"], names(pkgs))]
}

pub fn full_update(b: &Backends) -> Cmds {
    vec![b.sudo(&["dnf", "upgrade"], [])]
}
