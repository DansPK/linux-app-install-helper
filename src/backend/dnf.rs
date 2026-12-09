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
    let out = output("dnf", ["repoquery", "-q", "--upgrades", "--qf", "%{name}|%{evr}\n"]);
    parse_upgrades(&out, &rpm_versions())
}

fn parse_upgrades(out: &str, current: &std::collections::HashMap<String, String>) -> Vec<Package> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repoquery_dnf5_and_dnf4() {
        // dnf5: one line each, newest version last, duplicates per version.
        let dnf5 = "neovim-qt|0.2.20-1.fc45|Qt GUI for Neovim\n\
                    neovim|0.12.5-1.fc45|Vim-fork focused on extensibility and agility\n\
                    neovim|0.12.6-1.fc45|Vim-fork focused on extensibility and agility\n";
        let p = parse_qf(dnf5, |n| n == "neovim");
        assert_eq!(p.len(), 2);
        assert_eq!((p[1].name.as_str(), p[1].version.as_str()), ("neovim", "0.12.6-1.fc45"));
        assert!(p[1].installed && !p[0].installed);
        // dnf4: blank lines in between, epoch in the version.
        let dnf4 = "vim-X11|2:8.2.2637-43.el9_9|GVim\n\nvim-X11|2:8.2.2637-44.el9_9|GVim\n\n";
        let p = parse_qf(dnf4, |_| false);
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].version, "2:8.2.2637-44.el9_9");
    }

    #[test]
    fn summary_may_contain_separator() {
        let p = parse_qf("foo|1.0-1|does this | and that\n", |_| false);
        assert_eq!(p[0].description, "does this | and that");
    }

    #[test]
    fn upgrades_output() {
        let current = std::collections::HashMap::from([("curl".to_string(), "8.21.0-8.fc45".to_string())]);
        let p = parse_upgrades("curl|8.21.0-12.fc45\n\ncurl|8.21.0-12.fc45\n", &current);
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].version, "8.21.0-8.fc45");
        assert_eq!(p[0].new_version.as_deref(), Some("8.21.0-12.fc45"));
    }

    #[test]
    fn info_continuation_lines() {
        let out = "Available packages\nName           : neovim\nVersion        : 0.12.6\n\
                   Description    : Neovim is a refactor\n               : of Vim.\n";
        let kv = parse_kv(out, &["Name"]);
        assert_eq!(kv[0], (String::new(), "Available packages".into()));
        assert_eq!(kv[1], ("Version".into(), "0.12.6".into()));
        assert_eq!(kv[3], (String::new(), "of Vim.".into()));
    }
}
