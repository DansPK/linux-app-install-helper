//! Chocolatey, the Windows package manager. Installing, removing and
//! upgrading need an elevated (administrator) shell: when laih isn't
//! elevated, commands go through `gsudo` if it is installed (the root
//! prefix from `Backends::detect`), else the details pane says to run laih
//! as administrator.
//!
//! `--limit-output` (`-r`) makes choco print `name|version` style rows
//! without headers or colors.

use super::*;
use std::sync::OnceLock;

/// Every package is shown as coming from the community repository: choco's
/// `-r` output doesn't say which source a package came from.
const REPO: &str = "chocolatey";

/// Is choco usable? Only on Windows (choco on Linux/Mono can't install apps).
pub fn find() -> bool {
    cfg!(windows) && which("choco")
}

fn run(args: &[&str]) -> String {
    output("choco", args.iter().copied())
}

/// Split a `-r` row into its fields; `None` for messages and blank lines.
fn row(line: &str, fields: usize) -> Option<Vec<&str>> {
    let f: Vec<&str> = line.trim().split('|').map(str::trim).collect();
    (f.len() >= fields && !f[0].is_empty() && !f[0].contains(' ')).then_some(f)
}

// ---- installed ------------------------------------------------------------------

/// Choco 2 lists local packages by default and rejects `--local-only`;
/// choco 1 lists the remote repository unless given `--local-only`.
fn list_args(version: &str) -> Vec<&'static str> {
    let major: u32 = version.trim().split('.').next().and_then(|m| m.parse().ok()).unwrap_or(2);
    if major >= 2 {
        vec!["list", "--limit-output"]
    } else {
        vec!["list", "--local-only", "--limit-output"]
    }
}

fn choco_version() -> &'static str {
    static VERSION: OnceLock<String> = OnceLock::new();
    VERSION.get_or_init(|| run(&["--version"]).trim().to_string())
}

/// `choco list -r`: "name|version" rows.
fn parse_list(out: &str) -> Vec<(String, String)> {
    out.lines().filter_map(|l| row(l, 2)).map(|f| (f[0].to_string(), f[1].to_string())).collect()
}

/// Many packages are a thin "git" package that depends on "git.install"
/// (or ".portable") holding the real installer. Show only "git" when both
/// are there, as removing or upgrading "git" covers the other.
fn hide_virtual(pkgs: Vec<(String, String)>) -> Vec<(String, String)> {
    let names: HashSet<String> = pkgs.iter().map(|(n, _)| n.to_lowercase()).collect();
    pkgs.into_iter()
        .filter(|(n, _)| {
            let n = n.to_lowercase();
            !["install", "portable"].iter().any(|s| {
                n.strip_suffix(s).and_then(|b| b.strip_suffix('.')).is_some_and(|base| names.contains(base))
            })
        })
        .collect()
}

fn local_packages() -> Vec<(String, String)> {
    parse_list(&run(&list_args(choco_version())))
}

pub fn installed(_b: &Backends) -> Vec<Package> {
    hide_virtual(local_packages())
        .into_iter()
        .map(|(n, v)| Package::new(Source::Choco, REPO, n, v, "", true))
        .collect()
}

// ---- search ---------------------------------------------------------------------

/// `choco search -r`: "name|version" rows; names are case-insensitive.
fn parse_search(out: &str, installed: &HashSet<String>) -> Vec<Package> {
    out.lines()
        .filter_map(|l| row(l, 2))
        .map(|f| {
            let inst = installed.contains(&f[0].to_lowercase());
            Package::new(Source::Choco, REPO, f[0], f[1], "", inst)
        })
        .collect()
}

pub fn search(_b: &Backends, q: &str) -> Vec<Package> {
    // 100 is the most the community repository returns in one page.
    let (out, local) = std::thread::scope(|s| {
        let local = s.spawn(local_packages);
        let out = run(&["search", q, "--limit-output", "--page-size=100"]);
        (out, local.join().unwrap_or_default())
    });
    let installed = local.into_iter().map(|(n, _)| n.to_lowercase()).collect();
    parse_search(&out, &installed)
}

// ---- details --------------------------------------------------------------------

/// Keys `choco info` prints. Lines after "Description" that don't start
/// with one of these are part of the description.
const INFO_KEYS: &[&str] = &[
    "Title",
    "Published",
    "Package testing status",
    "Number of Downloads",
    "Downloads for this version",
    "Package url",
    "Chocolatey Package Source",
    "Package Checksum",
    "Tags",
    "Software Site",
    "Software License",
    "Software Source",
    "Documentation",
    "Mailing List",
    "Issues",
    "Summary",
    "Description",
    "Release Notes",
    "Dependencies",
];

/// Moderation status from the header line ("git 2.47.1 [Approved] Downloads
/// cached for licensed users"). Community packages are reviewed by a
/// moderator and tested before they are listed; packages from other
/// sources have no status.
fn moderation(header: &str) -> (String, bool) {
    let lower = header.to_lowercase();
    let broken = lower.contains("possibly broken");
    let text = if lower.contains("[approved]") {
        "✓ approved by a Chocolatey moderator"
    } else if lower.contains("[exempted]") {
        "⚠ exempted from moderation"
    } else if header.contains('[') {
        "⚠ not approved by a moderator yet"
    } else {
        "? no moderation status (not from the community repository)"
    };
    (text.to_string(), broken)
}

/// `choco info <name>`: a "name version [Status]" header, then " Key: value"
/// lines (several per line, split by " | "), with a free-form description.
fn parse_info(out: &str) -> Vec<(String, String)> {
    let mut rows: Vec<(String, String)> = Vec::new();
    let mut header_seen = false;
    let mut in_text = false;
    for line in out.lines() {
        let t = line.trim();
        if t.is_empty() && !in_text {
            continue;
        }
        if t.starts_with("Chocolatey v") && !header_seen {
            continue;
        }
        if t.ends_with("packages found.") || t.ends_with("package found.") {
            break;
        }
        if !header_seen {
            header_seen = true;
            let mut f = t.split_whitespace();
            let name = f.next().unwrap_or_default();
            let version = f.next().unwrap_or_default();
            let (status, broken) = moderation(t);
            rows.push(("Moderation".into(), status));
            if broken {
                rows.push((
                    "!".into(),
                    "this package is marked possibly broken: its automatic install test fails".into(),
                ));
            }
            rows.push(("Name".into(), name.into()));
            rows.push(("Version".into(), version.into()));
            continue;
        }
        if t.starts_with("Package approved") {
            rows.push(("Approved".into(), t.trim_start_matches("Package ").to_string()));
            in_text = false;
            continue;
        }
        if let Some(url) = t.strip_prefix("Package url ") {
            rows.push(("Package url".into(), url.trim().into()));
            in_text = false;
            continue;
        }
        let key = t.split_once(':').map(|(k, _)| k.trim()).unwrap_or_default();
        let known = INFO_KEYS.iter().any(|k| k.eq_ignore_ascii_case(key));
        if in_text && !known {
            if !t.is_empty() {
                rows.push((String::new(), t.to_string()));
            }
            continue;
        }
        if !known && t.split_once(": ").is_none() {
            rows.push((String::new(), t.to_string()));
            continue;
        }
        in_text = ["Description", "Release Notes"].iter().any(|k| k.eq_ignore_ascii_case(key));
        // Free text may contain " | " itself; only short fields share a line.
        let parts: Vec<&str> =
            if in_text || key.eq_ignore_ascii_case("Summary") { vec![t] } else { t.split(" | ").collect() };
        for part in parts {
            match part.split_once(':') {
                Some((k, v)) => rows.push((k.trim().to_string(), v.trim().to_string())),
                None => rows.push((String::new(), part.trim().to_string())),
            }
        }
    }
    rows.retain(|(k, v)| !(k.is_empty() && v.is_empty()));
    rows
}

/// Does choco check what it downloads? From `choco feature list -r`.
fn checksum_status(features: &str) -> String {
    let on = |name: &str| feature(features, name);
    match (on("checksumFiles"), on("allowEmptyChecksums")) {
        (Some(false), _) => "✗ checksumFiles is disabled: choco doesn't check downloads".into(),
        (_, Some(true)) => {
            "⚠ allowEmptyChecksums is enabled: downloads without a checksum are installed".into()
        }
        (Some(true), _) => {
            if on("allowEmptyChecksumsSecure") == Some(false) {
                "✓ choco checks the checksum of every download".into()
            } else {
                "✓ choco checks download checksums (packages without one are allowed over HTTPS)".into()
            }
        }
        (None, _) => "? couldn't read choco's checksum settings".into(),
    }
}

/// Text telling the user how to get admin rights, when laih has none and
/// there's no gsudo to get them.
fn admin_note(elevated: bool, root_cmd: &[String]) -> Option<String> {
    (!elevated && root_cmd.is_empty()).then(|| {
        "Chocolatey needs administrator rights: run laih from a terminal opened \
         \"as administrator\", or install gsudo (choco install gsudo)"
            .to_string()
    })
}

/// Why choco commands would fail right now, if they would: laih isn't
/// elevated and has no gsudo. For `install_cmds` (or the confirm popup).
pub(crate) fn admin_error(b: &Backends) -> Option<String> {
    admin_note(elevated(), &b.root_cmd)
}

pub fn details(b: &Backends, p: &Package) -> Vec<(String, String)> {
    let (info, features) = std::thread::scope(|s| {
        let f = s.spawn(|| run(&["feature", "list", "--limit-output"]));
        let info = run(&["info", &p.name]);
        (info, f.join().unwrap_or_default())
    });
    let mut rows = parse_info(&info);
    rows.insert(0, ("Checksums".into(), checksum_status(&features)));
    if let Some(note) = admin_error(b) {
        rows.insert(0, ("!".into(), note));
    }
    rows
}

// ---- tamper checks --------------------------------------------------------------

/// A feature's state from `choco feature list -r`: "name|Enabled|text".
fn feature(features: &str, name: &str) -> Option<bool> {
    features
        .lines()
        .filter_map(|l| row(l, 2))
        .find(|f| f[0].eq_ignore_ascii_case(name))
        .map(|f| f[1].eq_ignore_ascii_case("enabled"))
}

/// Settings that turn choco's download checks off (`choco feature list -r`).
pub(crate) fn feature_warnings(features: &str) -> Vec<String> {
    let mut w = Vec::new();
    if feature(features, "checksumFiles") == Some(false) {
        w.push("Chocolatey: checksumFiles is disabled, downloads aren't checked".into());
    }
    if feature(features, "allowEmptyChecksums") == Some(true) {
        w.push(
            "Chocolatey: allowEmptyChecksums is enabled, downloads without a checksum are installed".into(),
        );
    }
    w
}

/// Sources fetched over plain http (`choco source list -r`:
/// "name|url|disabled|..."), skipping disabled ones.
pub(crate) fn source_warnings(sources: &str) -> Vec<String> {
    sources
        .lines()
        .filter_map(|l| row(l, 3))
        .filter(|f| !f[2].eq_ignore_ascii_case("true"))
        .filter(|f| f[1].to_lowercase().starts_with("http://"))
        .map(|f| format!("Chocolatey source '{}' uses plain http: packages can be changed in transit", f[0]))
        .collect()
}

/// Everything `trust::warnings` should show for Chocolatey.
// Hooked into `trust::warnings` (`if b.choco`) outside this module.
#[allow(dead_code)]
pub(crate) fn trust_warnings() -> Vec<String> {
    let mut w = feature_warnings(&run(&["feature", "list", "--limit-output"]));
    w.extend(source_warnings(&run(&["source", "list", "--limit-output"])));
    w
}

// ---- install / remove / update --------------------------------------------------

/// `[gsudo] choco <verb> <names…>`; auto-yes adds `-y` after the verb.
fn cmd(b: &Backends, verb: &str, pkgs: &[Package]) -> Cmds {
    if pkgs.is_empty() {
        return Vec::new();
    }
    vec![b.sudo(&["choco", verb], names(pkgs))]
}

pub fn install(b: &Backends, pkgs: &[Package]) -> Cmds {
    cmd(b, "install", pkgs)
}

pub fn remove(b: &Backends, pkgs: &[Package]) -> Cmds {
    cmd(b, "uninstall", pkgs)
}

/// `choco outdated -r`: "name|current|available|pinned"; pinned packages
/// are left out, as `choco upgrade` skips them anyway.
fn parse_outdated(out: &str) -> Vec<Package> {
    out.lines()
        .filter_map(|l| row(l, 3))
        .filter(|f| !f.get(3).is_some_and(|p| p.eq_ignore_ascii_case("true")))
        .map(|f| Package::update(Source::Choco, REPO, f[0], f[1], f[2]))
        .collect()
}

pub fn updates(_b: &Backends) -> Vec<Package> {
    parse_outdated(&run(&["outdated", "--limit-output"]))
}

pub fn update(b: &Backends, pkgs: &[Package]) -> Cmds {
    cmd(b, "upgrade", pkgs)
}

pub fn full_update(b: &Backends) -> Cmds {
    vec![b.sudo(&["choco", "upgrade", "all"], [])]
}

#[cfg(test)]
mod tests {
    use super::*;

    const INFO: &str = "Chocolatey v2.4.1
git 2.47.1 [Approved] Downloads cached for licensed users
 Title: Git | Published: 11/26/2024
 Package approved as a trusted package on Nov 26 2024 01:42:44.
 Package testing status: Passing on Nov 26 2024 01:23:26.
 Number of Downloads: 21474466 | Downloads for this version: 63254
 Package url https://community.chocolatey.org/packages/git/2.47.1
 Chocolatey Package Source: https://github.com/chocolatey-community/chocolatey-packages/tree/master/automatic/git
 Package Checksum: 'a4Hxyz==' (SHA512)
 Tags: git vcs dvcs version-control
 Software Site: https://gitforwindows.org/
 Software License: http://www.gnu.org/licenses/old-licenses/gpl-2.0.html
 Summary: Git (for Windows) - Fast Version Control
 Description: Git for Windows | a lightweight, native set of tools.

 ### Features
 Note: the installer accepts parameters.
 Release Notes: https://github.com/git-for-windows/build-extra/blob/main/ReleaseNotes.md

1 packages found.
";

    fn get<'a>(rows: &'a [(String, String)], k: &str) -> &'a str {
        rows.iter().find(|(key, _)| key == k).map_or("", |(_, v)| v.as_str())
    }

    #[test]
    fn info_output() {
        let rows = parse_info(INFO);
        assert_eq!(rows[0], ("Moderation".into(), "✓ approved by a Chocolatey moderator".into()));
        assert_eq!(get(&rows, "Name"), "git");
        assert_eq!(get(&rows, "Version"), "2.47.1");
        assert_eq!(get(&rows, "Title"), "Git");
        assert_eq!(get(&rows, "Published"), "11/26/2024");
        assert_eq!(get(&rows, "Downloads for this version"), "63254");
        assert_eq!(get(&rows, "Package url"), "https://community.chocolatey.org/packages/git/2.47.1");
        assert_eq!(get(&rows, "Software Site"), "https://gitforwindows.org/");
        assert_eq!(get(&rows, "Package testing status"), "Passing on Nov 26 2024 01:23:26.");
        assert!(get(&rows, "Approved").starts_with("approved as a trusted package"));
        // The description keeps its own "Note: ..." line instead of a "Note" key.
        let d = rows.iter().position(|(k, _)| k == "Description").unwrap();
        assert_eq!(rows[d].1, "Git for Windows | a lightweight, native set of tools.");
        assert_eq!(rows[d + 1], (String::new(), "### Features".into()));
        assert_eq!(rows[d + 2], (String::new(), "Note: the installer accepts parameters.".into()));
        assert_eq!(rows[d + 3].0, "Release Notes");
        assert!(!rows.iter().any(|(k, v)| k.is_empty() && v.contains("packages found")));
    }

    #[test]
    fn moderation_states() {
        let broken = parse_info("pkg 1.0 [Approved] - Possibly broken\n Title: P\n");
        assert!(broken[0].1.starts_with('✓'));
        assert_eq!(broken[1].0, "!");
        assert!(moderation("x 1.0 [Exempted]").0.starts_with('⚠'));
        assert!(moderation("x 1.0").0.starts_with('?'));
    }

    #[test]
    fn list_flags_by_version() {
        assert_eq!(list_args("2.4.1\r\n"), ["list", "--limit-output"]);
        assert_eq!(list_args("1.4.0"), ["list", "--local-only", "--limit-output"]);
        assert_eq!(list_args(""), ["list", "--limit-output"]);
    }

    #[test]
    fn installed_hides_virtual_packages() {
        let out = "chocolatey|2.4.1\r\ngit|2.47.1\r\ngit.install|2.47.1\r\n7zip.portable|24.08\r\n\
                   vscode.install|1.95.0\r\nVSCode|1.95.0\r\n";
        let names: Vec<String> = hide_virtual(parse_list(out)).into_iter().map(|(n, _)| n).collect();
        assert_eq!(names, ["chocolatey", "git", "7zip.portable", "VSCode"]);
    }

    #[test]
    fn search_output() {
        let out = "git|2.47.1\ngit.install|2.47.1\nNot a row\ngitkraken|10.5.0\n";
        let p = parse_search(out, &HashSet::from(["git".to_string()]));
        assert_eq!(p.len(), 3);
        assert_eq!((p[0].name.as_str(), p[0].version.as_str(), p[0].repo.as_str()), ("git", "2.47.1", REPO));
        assert!(p[0].installed && !p[2].installed);
        assert_eq!(p[0].source, Source::Choco);
    }

    #[test]
    fn outdated_skips_pinned() {
        let out =
            "Outdated Packages\ngit|2.47.0|2.47.1|false\nnodejs|20.0.0|22.0.0|true\nvim|9.0|9.1|false\n";
        let p = parse_outdated(out);
        assert_eq!(p.len(), 2);
        assert_eq!((p[0].name.as_str(), p[0].version.as_str()), ("git", "2.47.0"));
        assert_eq!(p[0].new_version.as_deref(), Some("2.47.1"));
        assert_eq!(p[1].name, "vim");
    }

    #[test]
    fn checksum_settings() {
        let default = "checksumFiles|Enabled|Checksum files\nallowEmptyChecksums|Disabled|x\n\
                       allowEmptyChecksumsSecure|Enabled|y\n";
        assert!(checksum_status(default).starts_with('✓'));
        assert!(feature_warnings(default).is_empty());
        let off = "checksumFiles|Disabled|x\nallowEmptyChecksums|Enabled|y\n";
        assert!(checksum_status(off).starts_with('✗'));
        assert_eq!(feature_warnings(off).len(), 2);
        assert!(checksum_status("checksumFiles|Enabled|x\nallowEmptyChecksums|Enabled|y\n").starts_with('⚠'));
        assert!(checksum_status("").starts_with('?'));
    }

    #[test]
    fn plain_http_sources() {
        let out = "chocolatey|https://community.chocolatey.org/api/v2/|False|||0|False|False|False\n\
                   intranet|http://pkgs.local/nuget/|False|||1|False|False|False\n\
                   old|http://old.local/|True|||2|False|False|False\n";
        let w = source_warnings(out);
        assert_eq!(w.len(), 1);
        assert!(w[0].contains("'intranet'"));
    }

    #[test]
    fn admin_rights() {
        assert!(admin_note(true, &[]).is_none());
        assert!(admin_note(false, &["gsudo".into()]).is_none());
        assert!(admin_note(false, &[]).is_some());
    }

    #[test]
    fn commands() {
        let mut b = test_backends(Native::Apt);
        b.root_cmd.clear();
        let pkgs = [
            Package::new(Source::Choco, REPO, "git", "", "", false),
            Package::new(Source::Choco, REPO, "vscode", "", "", false),
        ];
        assert_eq!(install(&b, &pkgs), vec![argv(&["choco", "install", "git", "vscode"], [])]);
        assert_eq!(remove(&b, &pkgs), vec![argv(&["choco", "uninstall", "git", "vscode"], [])]);
        assert_eq!(update(&b, &pkgs), vec![argv(&["choco", "upgrade", "git", "vscode"], [])]);
        assert_eq!(full_update(&b), vec![argv(&["choco", "upgrade", "all"], [])]);
        assert!(install(&b, &[]).is_empty());
        b.root_cmd = vec!["gsudo".into()];
        assert_eq!(install(&b, &pkgs[..1]), vec![argv(&["gsudo", "choco", "install", "git"], [])]);
        assert_eq!(
            auto_yes(&install(&b, &pkgs[..1]))[0],
            argv(&["gsudo", "choco", "install", "-y", "git"], [])
        );
    }
}
