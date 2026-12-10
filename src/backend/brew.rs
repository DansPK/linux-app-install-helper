//! Homebrew on Linux (formulae; casks are macOS-only). Brew runs as your
//! own user and refuses sudo, so no root prefix is ever added.

use super::*;
use std::collections::HashMap;

fn brew(b: &Backends) -> &str {
    b.brew.as_deref().unwrap_or("brew")
}

fn run(b: &Backends, args: &[&str]) -> String {
    output(brew(b), args.iter().copied())
}

fn installed_versions(b: &Backends) -> HashMap<String, String> {
    run(b, &["list", "--formula", "--versions"])
        .lines()
        .filter_map(|l| {
            let mut f = l.split_whitespace();
            let name = f.next()?;
            // Several kept versions: the last one is the newest.
            Some((name.to_string(), f.last().unwrap_or_default().to_string()))
        })
        .collect()
}

/// `brew search --desc`: "name: description" lines under "==> Formulae".
fn parse_search(out: &str, installed: &HashMap<String, String>) -> Vec<Package> {
    let mut in_formulae = true;
    let mut pkgs = Vec::new();
    for line in out.lines() {
        if let Some(h) = line.strip_prefix("==> ") {
            in_formulae = h.starts_with("Formula");
            continue;
        }
        if !in_formulae {
            continue;
        }
        let Some((name, desc)) = line.split_once(": ") else { continue };
        let name = name.trim();
        if name.is_empty() || name.contains(' ') {
            continue;
        }
        let version = installed.get(name).cloned().unwrap_or_default();
        pkgs.push(Package::new(
            Source::Brew,
            "homebrew",
            name,
            &version,
            desc.trim(),
            installed.contains_key(name),
        ));
    }
    pkgs
}

/// Brew's description search misses some name matches (even the exact
/// one), so search names too and fill in their descriptions.
pub fn search(b: &Backends, query: &str) -> Vec<Package> {
    let (by_desc, by_name, installed) = std::thread::scope(|s| {
        let d = s.spawn(|| run(b, &["search", "--formula", "--desc", query]));
        let n = s.spawn(|| run(b, &["search", "--formula", query]));
        let i = installed_versions(b);
        (d.join().unwrap_or_default(), n.join().unwrap_or_default(), i)
    });
    let mut pkgs = parse_search(&by_desc, &installed);
    let missing: Vec<String> = by_name
        .lines()
        .map(str::trim)
        .filter(|n| !n.is_empty() && !n.starts_with("==>") && !n.contains(' '))
        .filter(|n| !pkgs.iter().any(|p| p.name == *n))
        .take(100)
        .map(str::to_string)
        .collect();
    if !missing.is_empty() {
        let descs = parse_desc(&output(brew(b), argv(&["desc", "--formula"], missing.iter().cloned())));
        for n in &missing {
            let desc = descs.get(n).map_or("", String::as_str);
            let version = installed.get(n).cloned().unwrap_or_default();
            pkgs.push(Package::new(Source::Brew, "homebrew", n, &version, desc, installed.contains_key(n)));
        }
    }
    pkgs
}

/// Formulae installed on request (not pulled in as dependencies).
pub fn installed(b: &Backends) -> Vec<Package> {
    let versions = installed_versions(b);
    let mut on_request = lines_set(&run(b, &["leaves", "--installed-on-request"]));
    if on_request.is_empty() {
        on_request = versions.keys().cloned().collect();
    }
    let mut names: Vec<&String> = on_request.iter().filter(|n| versions.contains_key(*n)).collect();
    names.sort();
    // One `brew desc` call for all descriptions.
    let descs =
        parse_desc(&output(brew(b), argv(&["desc", "--formula"], names.iter().map(|n| n.to_string()))));
    names
        .into_iter()
        .map(|n| {
            let desc = descs.get(n.as_str()).map_or("", String::as_str);
            Package::new(Source::Brew, "homebrew", n, &versions[n], desc, true)
        })
        .collect()
}

/// `brew desc`: "name: description".
fn parse_desc(out: &str) -> HashMap<String, String> {
    out.lines()
        .filter_map(|l| l.split_once(": "))
        .map(|(n, d)| (n.trim().to_string(), d.trim().to_string()))
        .collect()
}

/// `brew info <name>` as key/value rows.
fn parse_info(out: &str) -> Vec<(String, String)> {
    let mut rows = Vec::new();
    let mut section = String::new();
    for (i, line) in out.lines().enumerate() {
        let line = line.trim_end();
        if line.is_empty() {
            continue;
        }
        if let Some(h) = line.strip_prefix("==> ") {
            if i == 0 {
                // "==> name: stable 1.2 (bottled), HEAD"
                if let Some((_, v)) = h.split_once(": ") {
                    rows.push(("Version".into(), v.to_string()));
                }
            } else {
                section = h.to_string();
            }
            continue;
        }
        if i == 1 {
            continue; // the description, shown above the details already
        }
        if section.is_empty() {
            if line.starts_with("http") && !rows.iter().any(|(k, _)| k == "URL") {
                rows.push(("URL".into(), line.to_string()));
            } else if let Some(v) = line.strip_prefix("From: ") {
                rows.push(("Formula".into(), v.to_string()));
            } else if let Some(v) = line.strip_prefix("License: ") {
                rows.push(("License".into(), v.to_string()));
            } else if line == "Not installed" {
                rows.push(("Installed".into(), "no".into()));
            } else if line.starts_with('/') {
                rows.push(("Installed".into(), line.to_string()));
            }
            continue;
        }
        match section.as_str() {
            "Dependencies" => {
                if let Some((k, v)) = line.split_once(": ") {
                    rows.push((
                        format!("{k} deps"),
                        v.replace(", ", "  ").replace(" ✔", "").replace(" ✘", ""),
                    ));
                }
            }
            "Caveats" => rows.push(("Caveats".into(), line.trim().to_string())),
            _ => {}
        }
    }
    rows
}

pub fn details(b: &Backends, p: &Package) -> Vec<(String, String)> {
    let mut rows = parse_info(&run(b, &["info", "--formula", &p.name]));
    rows.push(("Checksums".into(), "✓ brew checks the sha256 of every download against the formula".into()));
    rows
}

pub fn install(b: &Backends, pkgs: &[Package]) -> Cmds {
    vec![argv(&[brew(b), "install", "--formula"], names(pkgs))]
}

pub fn remove(b: &Backends, pkgs: &[Package]) -> Cmds {
    vec![argv(&[brew(b), "uninstall", "--formula"], names(pkgs))]
}

/// `brew outdated --verbose`: "name (old[, old2]) < new" (maybe "[pinned at x]").
fn parse_outdated(out: &str) -> Vec<Package> {
    out.lines()
        .filter_map(|l| {
            let (name, rest) = l.split_once(" (")?;
            let (old, rest) = rest.split_once(") < ")?;
            if rest.contains("[pinned") {
                return None;
            }
            let old = old.rsplit(", ").next().unwrap_or(old);
            let new = rest.split_whitespace().next()?;
            Some(Package::update(Source::Brew, "homebrew", name.trim(), old, new))
        })
        .collect()
}

pub fn updates(b: &Backends) -> Vec<Package> {
    parse_outdated(&run(b, &["outdated", "--formula", "--verbose"]))
}

pub fn update(b: &Backends, pkgs: &[Package]) -> Cmds {
    vec![argv(&[brew(b), "upgrade", "--formula"], names(pkgs))]
}

pub fn full_update(b: &Backends) -> Cmds {
    vec![argv(&[brew(b), "update"], []), argv(&[brew(b), "upgrade"], [])]
}

/// Where brew lives: on PATH, or one of the standard Linux prefixes (the
/// shell setup that adds it to PATH may not have run for this program).
pub fn find() -> Option<String> {
    if which("brew") {
        return Some("brew".into());
    }
    let home = std::env::var("HOME").unwrap_or_default();
    ["/home/linuxbrew/.linuxbrew/bin/brew".to_string(), format!("{home}/.linuxbrew/bin/brew")]
        .into_iter()
        .find(|p| std::path::Path::new(p).is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_output() {
        let out = "==> Formulae\ncowsay: Configurable talking characters in ASCII art\n\
                   ponysay: Cowsay but with ponies\n\n==> Casks\ncowsay-app: Some mac app\n";
        let installed = HashMap::from([("cowsay".to_string(), "3.8.4".to_string())]);
        let p = parse_search(out, &installed);
        assert_eq!(p.len(), 2);
        assert_eq!((p[0].name.as_str(), p[0].version.as_str(), p[0].installed), ("cowsay", "3.8.4", true));
        assert_eq!(p[1].description, "Cowsay but with ponies");
        assert!(!p[1].installed);
    }

    #[test]
    fn outdated_output() {
        let out =
            "jq (1.7) < 1.7.1\nopenssl@3 (3.3.0, 3.3.1) < 3.4.0\nnode (22.1.0) < 23.0.0 [pinned at 22.1.0]\n";
        let u = parse_outdated(out);
        assert_eq!(u.len(), 2);
        assert_eq!((u[1].name.as_str(), u[1].version.as_str()), ("openssl@3", "3.3.1"));
        assert_eq!(u[1].new_version.as_deref(), Some("3.4.0"));
    }

    #[test]
    fn desc_output() {
        let d = parse_desc(
            "jq: Lightweight and flexible command-line JSON processor\nwget: Internet file retriever\n",
        );
        assert_eq!(d["wget"], "Internet file retriever");
    }

    #[test]
    fn info_output() {
        let out =
            "==> jq: stable 1.7.1 (bottled), HEAD\nLightweight and flexible command-line JSON processor\n\
                   https://jqlang.github.io/jq/\nNot installed\n\
                   From: https://github.com/Homebrew/homebrew-core/blob/HEAD/Formula/j/jq.rb\nLicense: MIT\n\
                   ==> Dependencies\nBuild: autoconf ✘, automake ✘\nRequired: oniguruma ✘\n\
                   ==> Options\n--HEAD\n\tInstall HEAD version\n";
        let rows = parse_info(out);
        let get = |k: &str| rows.iter().find(|(r, _)| r == k).map(|(_, v)| v.as_str());
        assert_eq!(get("Version"), Some("stable 1.7.1 (bottled), HEAD"));
        assert_eq!(get("URL"), Some("https://jqlang.github.io/jq/"));
        assert_eq!(get("License"), Some("MIT"));
        assert_eq!(get("Installed"), Some("no"));
        assert_eq!(get("Required deps"), Some("oniguruma"));
        assert_eq!(get("Build deps"), Some("autoconf  automake"));
    }

    #[test]
    fn commands_never_use_sudo() {
        let mut b = test_backends(Native::Apt);
        b.brew = Some("/home/linuxbrew/.linuxbrew/bin/brew".into());
        let p = [Package::new(Source::Brew, "homebrew", "jq", "", "", false)];
        let cmds = install_cmds(&b, &p).unwrap();
        assert_eq!(
            cmds,
            vec![argv(&["/home/linuxbrew/.linuxbrew/bin/brew", "install", "--formula", "jq"], [])]
        );
        assert!(full_update_cmds(&b).iter().all(|c| c[0] != "sudo" || !c.iter().any(|a| a.contains("brew"))));
    }
}
