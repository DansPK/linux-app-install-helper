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
    let args = ["-q", "search"].into_iter().chain(q.split_whitespace());
    parse_search(&output("yum", args), &rpm_installed())
}

fn parse_search(out: &str, installed: &HashSet<String>) -> Vec<Package> {
    let pkgs = out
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
    parse_check_update(&output("yum", ["-q", "check-update"]), &super::dnf::rpm_versions())
}

fn parse_check_update(out: &str, current: &std::collections::HashMap<String, String>) -> Vec<Package> {
    let mut pkgs = Vec::new();
    for l in out.lines() {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_output() {
        let out = "============ N/S matched: vim ============\n\
                   vim-enhanced.x86_64 : A version of the VIM editor\n\
                   vim-common.x86_64 : The common files\n\
                   vim-common.i686 : The common files\n";
        let p = parse_search(out, &HashSet::from(["vim-common".to_string()]));
        assert_eq!(p.len(), 2, "header skipped, arches merged");
        assert_eq!(p[0].name, "vim-enhanced");
        assert!(p[1].installed);
    }

    #[test]
    fn check_update_output() {
        let current = std::collections::HashMap::from([("bash".to_string(), "4.2.46-34.el7".to_string())]);
        let out = "\nbash.x86_64     4.2.46-35.el7_9     updates\nObsoleting Packages\nfoo.x86_64 1 base\n";
        let p = parse_check_update(out, &current);
        assert_eq!(p.len(), 1);
        assert_eq!((p[0].name.as_str(), p[0].repo.as_str()), ("bash", "updates"));
        assert_eq!(p[0].version, "4.2.46-34.el7");
        assert_eq!(p[0].new_version.as_deref(), Some("4.2.46-35.el7_9"));
    }
}
