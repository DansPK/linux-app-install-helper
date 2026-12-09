//! Older RHEL / CentOS 7: yum. (On RHEL 8+ `yum` is dnf and dnf is used.)

use super::*;

fn rpm_installed() -> HashSet<String> {
    lines_set(&output("rpm", ["-qa", "--qf", "%{NAME}\n"]))
}

/// "name.arch" -> "name"
fn strip_arch(s: &str) -> &str {
    s.rsplit_once('.').map_or(s, |(n, _)| n)
}

/// `yum search` output: "name.arch : summary" (plus "=== ... ===" headers).
pub fn search(_b: &Backends, q: &str) -> Vec<Package> {
    let installed = rpm_installed();
    let args = ["-q", "search"].into_iter().chain(q.split_whitespace());
    let pkgs = output("yum", args)
        .lines()
        .filter_map(|l| {
            let (left, summary) = l.split_once(" : ")?;
            let left = left.trim();
            if left.contains(' ') || !left.contains('.') {
                return None;
            }
            let name = strip_arch(left);
            Some(Package::new(Source::Repo, "yum", name, "", summary.trim(), installed.contains(name)))
        })
        .collect();
    dedupe(pkgs)
}

pub fn installed(_b: &Backends) -> Vec<Package> {
    output("rpm", ["-qa", "--qf", "%{NAME}|%{VERSION}-%{RELEASE}|%{SUMMARY}\n"])
        .lines()
        .filter_map(|l| {
            let mut f = l.splitn(3, '|');
            let (name, ver, sum) = (f.next()?, f.next()?, f.next().unwrap_or_default());
            Some(Package::new(Source::Repo, "yum", name.trim(), ver.trim(), sum.trim(), true))
        })
        .collect()
}

pub fn details(_b: &Backends, p: &Package) -> Vec<(String, String)> {
    parse_kv(&output("yum", ["-q", "info", &p.name]), &["Name"])
}

pub fn install(b: &Backends, pkgs: &[Package]) -> Cmds {
    vec![b.sudo(&["yum", "install"], names(pkgs))]
}

pub fn remove(b: &Backends, pkgs: &[Package]) -> Cmds {
    vec![b.sudo(&["yum", "remove"], names(pkgs))]
}

/// `yum check-update`: "name.arch   version   repo" lines.
pub fn updates(_b: &Backends) -> Vec<Package> {
    let current = super::dnf::rpm_versions();
    let mut pkgs = Vec::new();
    for l in output("yum", ["-q", "check-update"]).lines() {
        if l.starts_with("Obsoleting") {
            break;
        }
        let f: Vec<&str> = l.split_whitespace().collect();
        if f.len() != 3 || !f[0].contains('.') {
            continue;
        }
        let name = strip_arch(f[0]);
        let old = current.get(name).map(String::as_str).unwrap_or("");
        pkgs.push(Package::update(Source::Repo, f[2], name, old, f[1]));
    }
    dedupe(pkgs)
}

pub fn update(b: &Backends, pkgs: &[Package]) -> Cmds {
    vec![b.sudo(&["yum", "update"], names(pkgs))]
}

pub fn full_update(b: &Backends) -> Cmds {
    vec![b.sudo(&["yum", "update"], [])]
}
