//! Flatpak (any distro).

use super::*;
use std::collections::HashMap;

fn installed_set() -> HashSet<String> {
    lines_set(&output("flatpak", ["list", "--app", "--columns=application"]))
}

/// Split a tab separated flatpak row; `None` for empty rows.
fn row(l: &str) -> Option<Vec<String>> {
    let f: Vec<String> = l.split('\t').map(|s| s.trim().to_string()).collect();
    (f.len() >= 2 && !f[0].is_empty()).then_some(f)
}

fn get(f: &[String], i: usize) -> String {
    f.get(i).cloned().unwrap_or_default()
}

/// Pretty name if there is one, else the app id.
fn with_display(mut p: Package, name: String) -> Package {
    if !name.is_empty() {
        p.display = name;
    }
    p
}

pub fn search(q: &str) -> Vec<Package> {
    let out = output("flatpak", ["search", "--columns=application,name,description,version,remotes", q]);
    parse_search(&out, &installed_set())
}

fn parse_search(out: &str, installed: &HashSet<String>) -> Vec<Package> {
    out.lines()
        .filter_map(row)
        .map(|f| {
            let remote = get(&f, 4).split(',').next().unwrap_or_default().to_string();
            let remote = if remote.is_empty() { "flathub".into() } else { remote };
            let inst = installed.contains(&f[0]);
            let p = Package::new(Source::Flatpak, remote, &f[0], get(&f, 3), get(&f, 2), inst);
            with_display(p, get(&f, 1))
        })
        .collect()
}

pub fn installed() -> Vec<Package> {
    let out = output("flatpak", ["list", "--app", "--columns=application,name,version,origin,description"]);
    out.lines()
        .filter_map(row)
        .map(|f| {
            let p = Package::new(Source::Flatpak, get(&f, 3), &f[0], get(&f, 2), get(&f, 4), true);
            with_display(p, get(&f, 1))
        })
        .collect()
}

pub fn details(p: &Package) -> Vec<(String, String)> {
    let out = if p.installed {
        output("flatpak", ["info", &p.name])
    } else {
        output("flatpak", ["remote-info", &p.repo, &p.name])
    };
    parse_info(&out)
}

fn parse_info(out: &str) -> Vec<(String, String)> {
    // flatpak right-aligns its keys: "          ID: org.foo.Bar"
    out.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| match l.split_once(": ") {
            Some((k, v)) => (k.trim().to_string(), v.trim().to_string()),
            None => (String::new(), l.to_string()),
        })
        .collect()
}

/// One `flatpak install` per remote.
pub fn install(pkgs: &[Package]) -> Cmds {
    let mut remotes: Vec<&str> = Vec::new();
    for p in pkgs {
        if !remotes.contains(&p.repo.as_str()) {
            remotes.push(&p.repo);
        }
    }
    remotes
        .into_iter()
        .map(|r| {
            let apps = pkgs.iter().filter(|p| p.repo == r).map(|p| p.name.clone());
            argv(&["flatpak", "install", r], apps)
        })
        .collect()
}

pub fn updates() -> Vec<Package> {
    let list = output("flatpak", ["list", "--app", "--columns=application,version"]);
    let out =
        output("flatpak", ["remote-ls", "--updates", "--app", "--columns=application,name,version,origin"]);
    parse_updates(&out, &list)
}

fn parse_updates(out: &str, list: &str) -> Vec<Package> {
    let current: HashMap<String, String> = list
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .map(|(a, v)| (a.trim().to_string(), v.trim().to_string()))
        .collect();
    out.lines()
        .filter_map(row)
        .map(|f| {
            let old = current.get(&f[0]).cloned().unwrap_or_default();
            let p = Package::update(Source::Flatpak, &get(&f, 3), &f[0], &old, &get(&f, 2));
            with_display(p, get(&f, 1))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_output() {
        let out = "org.mozilla.firefox\tFirefox\tFast, Private & Safe Web Browser\t133.0\tflathub\n\
                   io.example.App\t\tNo pretty name\t1.0\tfedora,flathub\n";
        let p = parse_search(out, &HashSet::from(["org.mozilla.firefox".to_string()]));
        assert_eq!(p.len(), 2);
        assert_eq!(
            (p[0].name.as_str(), p[0].display.as_str(), p[0].repo.as_str()),
            ("org.mozilla.firefox", "Firefox", "flathub")
        );
        assert!(p[0].installed);
        assert_eq!((p[1].display.as_str(), p[1].repo.as_str()), ("io.example.App", "fedora"));
    }

    #[test]
    fn info_with_right_aligned_keys() {
        let kv = parse_info("Firefox - Fast browser\n\n          ID: org.mozilla.firefox\n         Ref: app/org.mozilla.firefox\n");
        assert_eq!(kv[0], (String::new(), "Firefox - Fast browser".into()));
        assert_eq!(kv[1], ("ID".into(), "org.mozilla.firefox".into()));
    }

    #[test]
    fn updates_output() {
        let p =
            parse_updates("org.mozilla.firefox\tFirefox\t134.0\tflathub\n", "org.mozilla.firefox\t133.0\n");
        assert_eq!((p[0].version.as_str(), p[0].new_version.as_deref()), ("133.0", Some("134.0")));
        assert_eq!(p[0].display, "Firefox");
    }

    #[test]
    fn install_groups_by_remote() {
        let a = Package::new(Source::Flatpak, "flathub", "a.A", "", "", false);
        let b = Package::new(Source::Flatpak, "fedora", "b.B", "", "", false);
        let c = Package::new(Source::Flatpak, "flathub", "c.C", "", "", false);
        let cmds = install(&[a, b, c]);
        assert_eq!(
            cmds,
            vec![
                argv(&["flatpak", "install", "flathub", "a.A", "c.C"], []),
                argv(&["flatpak", "install", "fedora", "b.B"], [])
            ]
        );
    }
}
