//! Debian, Ubuntu, Mint, Pop!_OS...: apt / dpkg.

use super::*;

/// Names of installed packages (dpkg status "ii").
fn installed_set() -> HashSet<String> {
    parse_status(&output("dpkg-query", ["-W", "-f=${db:Status-Abbrev}\t${Package}\n"]))
}

fn parse_status(out: &str) -> HashSet<String> {
    out.lines()
        .filter_map(|l| {
            let (status, name) = l.split_once('\t')?;
            status.starts_with("ii").then(|| name.trim().to_string())
        })
        .collect()
}

pub fn search(_b: &Backends, q: &str) -> Vec<Package> {
    let args = std::iter::once("search".to_string()).chain(q.split_whitespace().map(regex_escape));
    parse_search(&output("apt-cache", args), &installed_set())
}

/// `apt-cache search` output: "name - summary".
fn parse_search(out: &str, installed: &HashSet<String>) -> Vec<Package> {
    out.lines()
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
    let out =
        output("dpkg-query", ["-W", "-f=${db:Status-Abbrev}\t${Package}\t${Version}\t${binary:Summary}\n"]);
    parse_installed(&out, &manual)
}

fn parse_installed(out: &str, manual: &HashSet<String>) -> Vec<Package> {
    out.lines()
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

/// Uses the package lists from the last `apt update`.
pub fn updates(_b: &Backends) -> Vec<Package> {
    parse_upgradable(&output("apt", ["list", "--upgradable"]))
}

/// "libc6/stable-security 2.41-12+deb13u6 amd64 [upgradable from: 2.41-12+deb13u5]"
fn parse_upgradable(out: &str) -> Vec<Package> {
    out.lines()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_output() {
        let out = "dh-vim-addon - debhelper addon to help package Vim/Neovim addons\n\
                   neovim - heavily refactored vim fork\n";
        let p = parse_search(out, &HashSet::from(["neovim".to_string()]));
        assert_eq!(p.len(), 2);
        assert_eq!(
            (p[1].name.as_str(), p[1].description.as_str()),
            ("neovim", "heavily refactored vim fork")
        );
        assert!(!p[0].installed && p[1].installed);
    }

    #[test]
    fn dpkg_status_and_installed() {
        let out = "ii \tapt\t3.0.4\tcommandline package manager\n\
                   rc \told-thing\t1.0\tremoved, config left\n\
                   ii \tbash\t5.2\tGNU Bourne Again SHell\n";
        assert_eq!(parse_status(&out.replace("\t3.0.4\tcommandline package manager", "")).len(), 2);
        let all = parse_installed(out, &HashSet::new());
        assert_eq!(all.len(), 2, "rc (removed) packages are skipped");
        assert_eq!((all[0].name.as_str(), all[0].version.as_str()), ("apt", "3.0.4"));
        let manual = parse_installed(out, &HashSet::from(["bash".to_string()]));
        assert_eq!(manual.len(), 1);
        assert_eq!(manual[0].name, "bash");
    }

    #[test]
    fn upgradable_output() {
        let out = "Listing...\n\
                   libc6/stable-security 2.41-12+deb13u6 amd64 [upgradable from: 2.41-12+deb13u5]\n";
        let p = parse_upgradable(out);
        assert_eq!(p.len(), 1);
        assert_eq!((p[0].name.as_str(), p[0].repo.as_str()), ("libc6", "stable-security"));
        assert_eq!(p[0].version, "2.41-12+deb13u5");
        assert_eq!(p[0].new_version.as_deref(), Some("2.41-12+deb13u6"));
    }

    #[test]
    fn show_output_keeps_long_description() {
        let out = "Package: neovim\nVersion: 0.10.4-8\nDescription: heavily refactored vim fork\n \
                   Neovim is a fork.\n .\n More text.\nMD5sum: abc\nHomepage: https://neovim.io/\n";
        let kv = parse_kv(out, &["Package", "MD5sum"]);
        assert_eq!(kv[0], ("Version".into(), "0.10.4-8".into()));
        assert!(kv.contains(&(String::new(), "Neovim is a fork.".into())));
        assert!(kv.contains(&(String::new(), String::new())), "' .' becomes a blank line");
        assert!(!kv.iter().any(|(k, _)| k == "MD5sum"));
        assert_eq!(kv.last().unwrap().0, "Homepage");
    }
}
