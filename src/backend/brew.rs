//! Homebrew: formulae everywhere, plus casks (GUI apps) on macOS. Brew runs
//! as your own user and refuses sudo, so no root prefix is ever added.

use super::*;
use std::collections::HashMap;

/// Formulae and casks are told apart by `Package::repo`.
const FORMULA: &str = "homebrew";
const CASK: &str = "cask";

fn brew(b: &Backends) -> &str {
    b.brew.as_deref().unwrap_or("brew")
}

fn run(b: &Backends, args: &[&str]) -> String {
    output(brew(b), args.iter().copied())
}

/// `--formula` or `--cask` for a repo name.
fn flag(repo: &str) -> &'static str {
    if repo == CASK {
        "--cask"
    } else {
        "--formula"
    }
}

/// The kinds this machine can use: casks only exist on macOS.
fn kinds(b: &Backends) -> Vec<&'static str> {
    if b.casks {
        vec![FORMULA, CASK]
    } else {
        vec![FORMULA]
    }
}

/// `brew list --versions`: "name 1.0 [1.1]".
fn parse_versions(out: &str) -> HashMap<String, String> {
    out.lines()
        .filter_map(|l| {
            let mut f = l.split_whitespace();
            let name = f.next()?;
            // Several kept versions: the last one is the newest.
            Some((name.to_string(), f.last().unwrap_or_default().to_string()))
        })
        .collect()
}

fn installed_versions(b: &Backends, repo: &str) -> HashMap<String, String> {
    parse_versions(&run(b, &["list", flag(repo), "--versions"]))
}

/// A package from a "name: description" line. Cask descriptions start with
/// the app's name in parentheses: "firefox: (Mozilla Firefox) Web browser".
fn package(repo: &str, name: &str, desc: &str, installed: &HashMap<String, String>) -> Package {
    let version = installed.get(name).cloned().unwrap_or_default();
    let (display, desc) = match desc.strip_prefix('(').and_then(|d| d.split_once(") ")) {
        Some((names, rest)) if repo == CASK => (names.split(", ").next().unwrap_or(name).to_string(), rest),
        _ => (name.to_string(), desc),
    };
    let mut p = Package::new(Source::Brew, repo, name, version, desc.trim(), installed.contains_key(name));
    p.display = display;
    p
}

/// `brew search --desc`: "name: description" lines under "==> Formulae" or
/// "==> Casks" (only the section for `repo` is used).
fn parse_search(out: &str, repo: &str, installed: &HashMap<String, String>) -> Vec<Package> {
    let want = if repo == CASK { "Cask" } else { "Formula" };
    let mut in_section = true;
    let mut pkgs = Vec::new();
    for line in out.lines() {
        if let Some(h) = line.strip_prefix("==> ") {
            in_section = h.starts_with(want);
            continue;
        }
        if !in_section {
            continue;
        }
        let Some((name, desc)) = line.split_once(": ") else { continue };
        let name = name.trim();
        if !name.is_empty() && !name.contains(' ') {
            pkgs.push(package(repo, name, desc, installed));
        }
    }
    pkgs
}

/// `brew desc`: "name: description".
fn parse_desc(out: &str) -> HashMap<String, String> {
    out.lines()
        .filter_map(|l| l.split_once(": "))
        .map(|(n, d)| (n.trim().to_string(), d.trim().to_string()))
        .collect()
}

/// Brew's description search misses some name matches (even the exact
/// one), so search names too and fill in their descriptions.
fn search_kind(b: &Backends, repo: &str, query: &str) -> Vec<Package> {
    let f = flag(repo);
    let (by_desc, by_name, installed) = std::thread::scope(|s| {
        let d = s.spawn(|| run(b, &["search", f, "--desc", query]));
        let n = s.spawn(|| run(b, &["search", f, query]));
        let i = installed_versions(b, repo);
        (d.join().unwrap_or_default(), n.join().unwrap_or_default(), i)
    });
    let mut pkgs = parse_search(&by_desc, repo, &installed);
    let missing: Vec<String> = by_name
        .lines()
        .map(str::trim)
        .filter(|n| !n.is_empty() && !n.starts_with("==>") && !n.contains(' '))
        .filter(|n| !pkgs.iter().any(|p| p.name == *n))
        .take(100)
        .map(str::to_string)
        .collect();
    if !missing.is_empty() {
        let descs = parse_desc(&output(brew(b), argv(&["desc", f], missing.iter().cloned())));
        for n in &missing {
            pkgs.push(package(repo, n, descs.get(n).map_or("", String::as_str), &installed));
        }
    }
    pkgs
}

pub fn search(b: &Backends, query: &str) -> Vec<Package> {
    let kinds = kinds(b);
    std::thread::scope(|s| {
        let jobs: Vec<_> = kinds.iter().map(|k| s.spawn(move || search_kind(b, k, query))).collect();
        jobs.into_iter().flat_map(|j| j.join().unwrap_or_default()).collect()
    })
}

/// Formulae installed on request (not pulled in as dependencies), and all
/// casks.
pub fn installed(b: &Backends) -> Vec<Package> {
    let mut pkgs = Vec::new();
    for repo in kinds(b) {
        let versions = installed_versions(b, repo);
        let mut names: Vec<String> = if repo == FORMULA {
            let on_request = lines_set(&run(b, &["leaves", "--installed-on-request"]));
            if on_request.is_empty() {
                versions.keys().cloned().collect()
            } else {
                on_request.into_iter().filter(|n| versions.contains_key(n)).collect()
            }
        } else {
            versions.keys().cloned().collect()
        };
        if names.is_empty() {
            continue;
        }
        names.sort();
        // One `brew desc` call for all descriptions.
        let descs = parse_desc(&output(brew(b), argv(&["desc", flag(repo)], names.iter().cloned())));
        pkgs.extend(
            names.iter().map(|n| package(repo, n, descs.get(n).map_or("", String::as_str), &versions)),
        );
    }
    pkgs
}

/// `brew info <name>` as key/value rows (formula or cask).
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
                // "==> jq: stable 1.2 (bottled), HEAD" / "==> firefox ✔: 133.0 (auto_updates)"
                if let Some((_, v)) = h.split_once(": ") {
                    rows.push(("Version".into(), v.to_string()));
                }
            } else {
                section = h.to_string();
            }
            continue;
        }
        if i == 1 {
            continue; // the description (formula) or app name (cask)
        }
        if section.is_empty() {
            if line.starts_with("http") && !rows.iter().any(|(k, _)| k == "URL") {
                rows.push(("URL".into(), line.to_string()));
            } else if let Some(v) = line.strip_prefix("From: ") {
                rows.push(("From".into(), v.to_string()));
            } else if let Some(v) = line.strip_prefix("License: ") {
                rows.push(("License".into(), v.to_string()));
            } else if line == "Not installed" {
                rows.push(("Installed".into(), "no".into()));
            } else if let Some(how) = line.strip_prefix("Installed (") {
                rows.push(("Installed".into(), format!("yes ({how}")));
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
            // Older brew lists "Firefox.app (App)" under Artifacts, newer
            // brew lists "Firefox.app" under Apps (or Binaries, …).
            "Artifacts" | "Apps" | "Binaries" => rows.push(("Installs".into(), line.trim().to_string())),
            "Installed Versions" => rows.push(("Version here".into(), line.trim().to_string())),
            "Requirements" => {
                rows.push(("Requires".into(), line.trim().trim_start_matches("Required: ").into()))
            }
            "Caveats" => rows.push(("Caveats".into(), line.trim().to_string())),
            _ => {}
        }
    }
    rows
}

/// Casks may opt out of checksums (`sha256 :no_check`), usually because
/// the download URL always serves the latest build.
fn cask_checksum(json: &str) -> String {
    match trust::json_str(json, "sha256").as_deref() {
        Some("no_check") => {
            "⚠ this cask has no checksum (sha256 :no_check): brew can't verify the download".into()
        }
        Some(_) => "✓ brew checks the sha256 of the download against the cask".into(),
        None => "? couldn't read the cask's checksum".into(),
    }
}

pub fn details(b: &Backends, p: &Package) -> Vec<(String, String)> {
    let f = flag(&p.repo);
    let mut rows = parse_info(&run(b, &["info", f, &p.name]));
    let check = if p.repo == CASK {
        cask_checksum(&run(b, &["info", "--json=v2", f, &p.name]))
    } else {
        "✓ brew checks the sha256 of every download against the formula".into()
    };
    rows.insert(0, ("Checksums".into(), check));
    rows
}

/// One command per kind: `brew <verb> --formula …` and `brew <verb> --cask …`.
fn per_kind(b: &Backends, verb: &str, pkgs: &[Package]) -> Cmds {
    [FORMULA, CASK]
        .into_iter()
        .filter_map(|repo| {
            let n: Vec<String> = pkgs.iter().filter(|p| p.repo == repo).map(|p| p.name.clone()).collect();
            (!n.is_empty()).then(|| argv(&[brew(b), verb, flag(repo)], n))
        })
        .collect()
}

pub fn install(b: &Backends, pkgs: &[Package]) -> Cmds {
    per_kind(b, "install", pkgs)
}

pub fn remove(b: &Backends, pkgs: &[Package]) -> Cmds {
    per_kind(b, "uninstall", pkgs)
}

/// `brew outdated --verbose`: "name (old[, old2]) < new" for formulae,
/// "name (old) != new" for casks; pinned formulae are left out.
fn parse_outdated(out: &str, repo: &str) -> Vec<Package> {
    out.lines()
        .filter_map(|l| {
            let (name, rest) = l.split_once(" (")?;
            let (old, rest) = rest.split_once(") < ").or_else(|| rest.split_once(") != "))?;
            if rest.contains("[pinned") {
                return None;
            }
            let old = old.rsplit(", ").next().unwrap_or(old);
            let new = rest.split_whitespace().next()?;
            Some(Package::update(Source::Brew, repo, name.trim(), old, new))
        })
        .collect()
}

pub fn updates(b: &Backends) -> Vec<Package> {
    kinds(b)
        .into_iter()
        .flat_map(|repo| parse_outdated(&run(b, &["outdated", flag(repo), "--verbose"]), repo))
        .collect()
}

pub fn update(b: &Backends, pkgs: &[Package]) -> Cmds {
    per_kind(b, "upgrade", pkgs)
}

pub fn full_update(b: &Backends) -> Cmds {
    vec![argv(&[brew(b), "update"], []), argv(&[brew(b), "upgrade"], [])]
}

/// Where brew lives: on PATH, or a standard prefix (the shell setup that
/// adds it to PATH may not have run for this program): Linux, Apple
/// Silicon and Intel Macs.
pub fn find() -> Option<String> {
    if which("brew") {
        return Some("brew".into());
    }
    let home = std::env::var("HOME").unwrap_or_default();
    [
        "/home/linuxbrew/.linuxbrew/bin/brew".to_string(),
        format!("{home}/.linuxbrew/bin/brew"),
        "/opt/homebrew/bin/brew".to_string(),
        "/usr/local/bin/brew".to_string(),
    ]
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
        let p = parse_search(out, FORMULA, &installed);
        assert_eq!(p.len(), 2);
        assert_eq!((p[0].name.as_str(), p[0].version.as_str(), p[0].installed), ("cowsay", "3.8.4", true));
        assert_eq!(p[1].description, "Cowsay but with ponies");
        assert!(!p[1].installed);
    }

    #[test]
    fn outdated_output() {
        let out =
            "jq (1.7) < 1.7.1\nopenssl@3 (3.3.0, 3.3.1) < 3.4.0\nnode (22.1.0) < 23.0.0 [pinned at 22.1.0]\n";
        let u = parse_outdated(out, FORMULA);
        assert_eq!(u.len(), 2);
        assert_eq!((u[1].name.as_str(), u[1].version.as_str()), ("openssl@3", "3.3.1"));
        assert_eq!(u[1].new_version.as_deref(), Some("3.4.0"));
    }

    #[test]
    fn cask_search_and_outdated() {
        let out = "==> Formulae\nfirefoxpwa: Tool to install web apps\n\n==> Casks\n\
                   firefox: (Mozilla Firefox) Web browser\n\
                   firefox@esr: (Mozilla Firefox ESR, Mozilla Firefox Extended Support Release) Web browser\n";
        let installed = HashMap::from([("firefox".to_string(), "133.0".to_string())]);
        let p = parse_search(out, CASK, &installed);
        assert_eq!(p.len(), 2);
        assert_eq!((p[0].display.as_str(), p[0].description.as_str()), ("Mozilla Firefox", "Web browser"));
        assert!(p[0].installed && p[0].repo == CASK);
        assert_eq!(p[1].display, "Mozilla Firefox ESR");

        let u = parse_outdated("firefox (133.0) != 133.0.3\n", CASK);
        assert_eq!((u[0].version.as_str(), u[0].new_version.as_deref()), ("133.0", Some("133.0.3")));
    }

    #[test]
    fn cask_info_and_checksum() {
        let out = "==> firefox ✔: 133.0.3 (auto_updates)\nMozilla Firefox\nhttps://www.mozilla.org/firefox/\n\
                   Installed\n/opt/homebrew/Caskroom/firefox/133.0.3 (123B)\n\
                   From: https://github.com/Homebrew/homebrew-cask/blob/HEAD/Casks/f/firefox.rb\n\
                   ==> Name\nMozilla Firefox\n==> Description\nWeb browser\n==> Artifacts\nFirefox.app (App)\n";
        let rows = parse_info(out);
        let get = |k: &str| rows.iter().find(|(r, _)| r == k).map(|(_, v)| v.as_str());
        assert_eq!(get("Version"), Some("133.0.3 (auto_updates)"));
        assert_eq!(get("Installs"), Some("Firefox.app (App)"));
        assert_eq!(get("Installed"), Some("/opt/homebrew/Caskroom/firefox/133.0.3 (123B)"));

        // Homebrew 5+ (captured on a GitHub macOS runner).
        let out = "==> firefox (Mozilla Firefox): 161.0 (auto updates)\nWeb browser\nhttps://www.mozilla.org/firefox/\n\
                   Installed (on request)\nFrom: https://github.com/Homebrew/homebrew-cask/blob/HEAD/Casks/f/firefox.rb\n\
                   ==> Installed Versions\nfirefox 161.0 (553.3MB)\n==> Requirements\nRequired: macOS\n\
                   ==> Languages\nach, af, an\n==> Apps\nFirefox.app\n==> Analytics\ninstall: 43,975 (30 days)\n";
        let rows = parse_info(out);
        let get = |k: &str| rows.iter().find(|(r, _)| r == k).map(|(_, v)| v.as_str());
        assert_eq!(get("Version"), Some("161.0 (auto updates)"));
        assert_eq!(get("Installs"), Some("Firefox.app"));
        assert_eq!(get("Installed"), Some("yes (on request)"));
        assert_eq!(get("Version here"), Some("firefox 161.0 (553.3MB)"));
        assert_eq!(get("Requires"), Some("macOS"));
        assert_eq!(get("URL"), Some("https://www.mozilla.org/firefox/"));

        assert!(cask_checksum(r#"{"casks":[{"token":"x","sha256":"0a1b2c"}]}"#).starts_with('✓'));
        assert!(cask_checksum(r#"{"casks":[{"token":"x","sha256":"no_check"}]}"#).starts_with('⚠'));
    }

    /// Runs real brew commands; CI runs it on macOS (`cargo test -- --ignored`).
    #[test]
    #[ignore = "needs Homebrew and network"]
    fn live_brew() {
        let b = Backends::detect();
        assert!(b.brew.is_some(), "brew not found");
        let jq = search(&b, "jq");
        assert!(
            jq.iter().any(|p| p.name == "jq" && p.repo == FORMULA && !p.description.is_empty()),
            "{jq:?}"
        );
        let d = details(&b, jq.iter().find(|p| p.name == "jq").unwrap());
        assert!(d.iter().any(|(k, _)| k == "Version"), "{d:?}");
        if cfg!(target_os = "macos") {
            assert!(b.casks);
            let ff = search(&b, "firefox");
            let cask = ff.iter().find(|p| p.name == "firefox" && p.repo == CASK).expect("firefox cask");
            assert_eq!(cask.display, "Mozilla Firefox");
            assert_eq!(cask.tag(), "cask");
            let d = details(&b, cask);
            let check = &d.iter().find(|(k, _)| k == "Checksums").unwrap().1;
            assert!(check.starts_with('✓') || check.starts_with('⚠'), "{check}");
            let raw = run(&b, &["info", "--cask", "firefox"]);
            assert!(d.iter().any(|(k, v)| k == "Installs" && v.contains(".app")), "{d:?}\n--- raw:\n{raw}");
            assert!(b.distro.starts_with("macOS "), "{}", b.distro);
        }
        // Must not error; contents depend on the machine.
        let (_, errors) = within(None, || installed(&b));
        assert!(errors.is_empty(), "{errors:?}");
        let (_, errors) = within(None, || updates(&b));
        assert!(errors.is_empty(), "{errors:?}");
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
        let mut cask = Package::new(Source::Brew, CASK, "firefox", "", "", false);
        cask.display = "Mozilla Firefox".into();
        let both = [p[0].clone(), cask];
        assert_eq!(
            remove_cmds(&b, &both),
            vec![
                argv(&["/home/linuxbrew/.linuxbrew/bin/brew", "uninstall", "--formula", "jq"], []),
                argv(&["/home/linuxbrew/.linuxbrew/bin/brew", "uninstall", "--cask", "firefox"], []),
            ]
        );
    }
}
