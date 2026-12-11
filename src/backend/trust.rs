//! Safety around installs: auto-answering prompts, checking that the package
//! manager verifies signatures / checksums, AUR checksum review and
//! verifying installed files.

use super::*;
use std::path::Path;

// ---- auto-yes -----------------------------------------------------------------

/// Add each tool's "assume yes" flag so it doesn't stop to ask again; laih's
/// own confirm popup has already asked. Prompts for a password still appear.
pub fn auto_yes(cmds: &[Vec<String>]) -> Cmds {
    cmds.iter().map(|c| auto_yes_one(c)).collect()
}

fn auto_yes_one(cmd: &[String]) -> Vec<String> {
    let mut c = cmd.to_vec();
    let Some(i) = c.iter().position(|a| !matches!(a.as_str(), "sudo" | "doas" | "gsudo")) else {
        return c;
    };
    let prog = program_name(&c[i]);
    let mut add = |at: usize, flag: &str| {
        if at <= c.len() && !c.iter().any(|a| a == flag) {
            c.insert(at, flag.to_string());
        }
    };
    match prog.as_str() {
        "pacman" | "yay" | "paru" => add(i + 1, "--noconfirm"),
        "apt" | "apt-get" | "dnf" | "yum" | "xbps-install" | "xbps-remove" => add(i + 1, "-y"),
        // Options for the subcommand go after it.
        "flatpak" => add(i + 2, "-y"),
        "zypper" => {
            let sub = cmd.get(i + 1).map(String::as_str).unwrap_or_default();
            if matches!(sub, "install" | "update" | "dup") {
                add(i + 2, "--auto-agree-with-licenses");
            }
            add(i + 1, "--non-interactive");
        }
        // Homebrew 5+ asks before installing; the variable also works on
        // older versions, which don't know the -y flag.
        // (A second pass sees `env`, so this is added once.)
        "brew" => {
            c.splice(i..i, ["env".to_string(), "HOMEBREW_NO_ASK=1".to_string()]);
        }
        // Subcommand first: `choco install -y x`, `pip uninstall -y x`.
        "choco" => add(i + 2, "-y"),
        "pip" | "pip3" if cmd.get(i + 1).map(String::as_str) == Some("uninstall") => add(i + 2, "-y"),
        // apk, snap, npm and pipx don't ask.
        _ => {}
    }
    c
}

/// "choco" from "choco", "/usr/bin/choco" or "C:\\ProgramData\\chocolatey\\bin\\choco.exe".
fn program_name(path: &str) -> String {
    let name = path.rsplit(['/', '\\']).next().unwrap_or_default();
    let lower = name.to_ascii_lowercase();
    [".exe", ".cmd", ".bat"]
        .iter()
        .find_map(|e| lower.strip_suffix(e).map(|_| name[..name.len() - e.len()].to_string()))
        .unwrap_or_else(|| name.to_string())
}

// ---- signature / checksum settings ----------------------------------------------

/// Problems with how the system verifies packages it downloads. Empty means
/// signatures (and the checksums they cover) are checked everywhere.
pub fn warnings(b: &Backends) -> Vec<String> {
    let mut w = match b.native {
        Some(Native::Pacman) => pacman_conf(&read("/etc/pacman.conf")),
        Some(Native::Apt) => {
            let mut w = Vec::new();
            for f in files_in("/etc/apt/sources.list.d", &["list", "sources"])
                .into_iter()
                .chain(["/etc/apt/sources.list".into()])
            {
                w.extend(apt_sources(&read(&f), &short(&f)));
            }
            for f in files_in("/etc/apt/apt.conf.d", &[]).into_iter().chain(["/etc/apt/apt.conf".into()]) {
                w.extend(apt_conf(&read(&f), &short(&f)));
            }
            w
        }
        Some(Native::Dnf | Native::Yum) => {
            let main = ["/etc/dnf/dnf.conf", "/etc/yum.conf"].iter().map(|f| read(f)).find(|s| !s.is_empty());
            let main_off = ini_off(&main.unwrap_or_default(), "gpgcheck", None);
            let mut w = Vec::new();
            if !main_off.is_empty() {
                w.push("gpgcheck is off in the main config: unsigned packages are accepted".into());
            }
            for f in files_in("/etc/yum.repos.d", &["repo"]) {
                for repo in ini_off(&read(&f), "gpgcheck", Some(!main_off.is_empty())) {
                    w.push(format!("repo '{repo}' has gpgcheck off ({})", short(&f)));
                }
            }
            w
        }
        Some(Native::Zypper) => {
            let mut w = Vec::new();
            let conf = read("/etc/zypp/zypp.conf");
            for key in ["gpgcheck", "pkg_gpgcheck", "repo_gpgcheck"] {
                if !ini_off(&conf, key, None).is_empty() {
                    w.push(format!("{key} is off in zypp.conf"));
                }
            }
            for f in files_in("/etc/zypp/repos.d", &["repo"]) {
                for repo in ini_off(&read(&f), "gpgcheck", Some(false)) {
                    w.push(format!("repo '{repo}' has gpgcheck off ({})", short(&f)));
                }
            }
            w
        }
        // apk and xbps always check repository signatures.
        Some(Native::Apk | Native::Xbps) | None => Vec::new(),
    };
    if b.flatpak {
        let home = std::env::var("HOME").unwrap_or_default();
        for f in
            ["/var/lib/flatpak/repo/config".to_string(), format!("{home}/.local/share/flatpak/repo/config")]
        {
            for r in flatpak_config(&read(&f)) {
                w.push(format!("Flatpak remote '{r}' has GPG verification off"));
            }
        }
    }
    if b.choco {
        w.extend(super::choco::trust_warnings());
    }
    w
}

fn read(path: &str) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

fn short(path: &str) -> String {
    Path::new(path).file_name().map_or(path.to_string(), |n| n.to_string_lossy().into_owned())
}

/// Files in `dir` with one of `exts` (all files if empty), sorted.
fn files_in(dir: &str, exts: &[&str]) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .filter(|p| exts.is_empty() || p.extension().is_some_and(|x| exts.iter().any(|e| x == *e)))
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

fn no_comment(line: &str) -> &str {
    line.split('#').next().unwrap_or_default().trim()
}

/// `SigLevel` values that let unsigned or untrusted packages in.
fn pacman_conf(conf: &str) -> Vec<String> {
    let mut section = String::from("options");
    let mut w = Vec::new();
    for line in conf.lines().map(no_comment) {
        if let Some(s) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = s.to_string();
            continue;
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        if k.trim() != "SigLevel" {
            continue;
        }
        let weak: Vec<&str> = v
            .split_whitespace()
            .filter(|t| {
                matches!(
                    *t,
                    "Never"
                        | "Optional"
                        | "TrustAll"
                        | "PackageNever"
                        | "PackageOptional"
                        | "PackageTrustAll"
                )
            })
            .collect();
        if !weak.is_empty() {
            let place =
                if section == "options" { "globally".to_string() } else { format!("for [{section}]") };
            w.push(format!(
                "pacman SigLevel is '{}' {place}: unsigned packages can be installed",
                weak.join(" ")
            ));
        }
    }
    w
}

/// `[trusted=yes]` / `allow-insecure=yes` in one-line and deb822 sources.
fn apt_sources(text: &str, file: &str) -> Vec<String> {
    let lower = text.lines().map(no_comment).collect::<Vec<_>>().join("\n").to_lowercase();
    let mut w = Vec::new();
    if lower.contains("trusted=yes") || lower.lines().any(|l| l.replace(' ', "") == "trusted:yes") {
        w.push(format!("{file} marks a source trusted=yes: its signatures are not checked"));
    }
    if lower.contains("allow-insecure=yes") || lower.contains("allow-insecure: yes") {
        w.push(format!("{file} allows an insecure (unsigned) source"));
    }
    w
}

fn apt_conf(text: &str, file: &str) -> Vec<String> {
    let mut w = Vec::new();
    for line in text.lines() {
        let l = line.split("//").next().unwrap_or_default().to_lowercase();
        let on = l.contains("\"true\"") || l.contains("\"1\"") || l.contains("\"yes\"");
        if on && (l.contains("allowunauthenticated") || l.contains("allowinsecurerepositories")) {
            w.push(format!("{file} lets apt install unauthenticated packages"));
        }
    }
    w
}

/// Sections of an INI file where `key` is off. A section without the key
/// counts as off when `default_off` is `Some(true)`. With `default_off` None
/// the whole file is one section and its name is returned.
fn ini_off(text: &str, key: &str, default_off: Option<bool>) -> Vec<String> {
    let off = |v: &str| matches!(v.trim().to_lowercase().as_str(), "0" | "false" | "no" | "off");
    let on = |v: &str| matches!(v.trim().to_lowercase().as_str(), "1" | "true" | "yes" | "on");
    if default_off.is_none() {
        let hit = text
            .lines()
            .map(no_comment)
            .any(|l| l.split_once('=').is_some_and(|(k, v)| k.trim().eq_ignore_ascii_case(key) && off(v)));
        return if hit { vec!["main".into()] } else { Vec::new() };
    }
    let mut res = Vec::new();
    let mut sections: Vec<(String, Option<bool>, bool)> = Vec::new(); // name, key off?, enabled
    for line in text.lines().map(no_comment) {
        if let Some(s) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            sections.push((s.to_string(), None, true));
            continue;
        }
        let (Some(cur), Some((k, v))) = (sections.last_mut(), line.split_once('=')) else { continue };
        let k = k.trim();
        if k.eq_ignore_ascii_case(key) && (off(v) || on(v)) {
            cur.1 = Some(off(v));
        } else if k.eq_ignore_ascii_case("enabled") && off(v) {
            cur.2 = false;
        }
    }
    for (name, key_off, enabled) in sections {
        if enabled && key_off.unwrap_or(default_off == Some(true)) {
            res.push(name);
        }
    }
    res
}

/// Flatpak remotes with `gpg-verify=false` in an OSTree repo config.
fn flatpak_config(text: &str) -> Vec<String> {
    let mut cur = None;
    let mut w = Vec::new();
    for line in text.lines().map(str::trim) {
        if let Some(s) = line.strip_prefix("[remote \"").and_then(|l| l.strip_suffix("\"]")) {
            cur = Some(s.to_string());
        } else if line.starts_with('[') {
            cur = None;
        } else if line.replace(' ', "") == "gpg-verify=false" {
            if let Some(r) = &cur {
                w.push(r.clone());
            }
        }
    }
    w
}

// ---- AUR checksums ------------------------------------------------------------------

/// Download an AUR package's PKGBUILD and describe how its sources are
/// checked: ("Checksums", "✓ …" / "⚠ …" / "✗ …").
pub fn aur_checksums(name: &str) -> Option<(String, String)> {
    if !which("curl") {
        return None;
    }
    let get = |url: &str| output("curl", ["-fsSL", "--max-time", "20", url]);
    // Split packages keep their PKGBUILD under the package base.
    let info = get(&format!("https://aur.archlinux.org/rpc/v5/info?arg[]={name}"));
    let base = json_str(&info, "PackageBase").unwrap_or_else(|| name.to_string());
    let pkgbuild = get(&format!("https://aur.archlinux.org/cgit/aur.git/plain/PKGBUILD?h={base}"));
    if !pkgbuild.contains("pkgname") {
        return None;
    }
    Some(("Checksums".into(), checksum_report(&pkgbuild, std::env::consts::ARCH)))
}

/// The string value of `"key":"…"` in a JSON text (no escapes needed for
/// package names).
pub(crate) fn json_str(json: &str, key: &str) -> Option<String> {
    let rest = &json[json.find(&format!("\"{key}\""))? + key.len() + 2..];
    let rest = rest.trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
    Some(rest[..rest.find('"')?].to_string()).filter(|s| !s.is_empty())
}

const ALGOS: [&str; 8] = ["sha512", "b2", "sha384", "sha256", "sha224", "sha1", "md5", "ck"];

/// Summarise the checksum arrays of a PKGBUILD for the given architecture.
pub(crate) fn checksum_report(pkgbuild: &str, arch: &str) -> String {
    let arrays = bash_arrays(pkgbuild);
    let get = |k: &str| arrays.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
    let mut sources = 0;
    let mut skipped = 0;
    let mut vcs_skipped = 0;
    let mut used: Vec<&str> = Vec::new();
    for suffix in [String::new(), format!("_{arch}")] {
        let src = get(&format!("source{suffix}")).unwrap_or_default();
        if src.is_empty() {
            continue;
        }
        sources += src.len();
        // The strongest algorithm the PKGBUILD has for these sources.
        let Some((algo, sums)) = ALGOS.iter().find_map(|a| Some((*a, get(&format!("{a}sums{suffix}"))?)))
        else {
            skipped += src.len();
            continue;
        };
        if !used.contains(&algo) {
            used.push(algo);
        }
        for (i, s) in src.iter().enumerate() {
            if sums.get(i).map_or(true, |v| v == "SKIP") {
                skipped += 1;
                let vcs = ["git+", "svn+", "hg+", "bzr+", "fossil+"].iter().any(|p| s.contains(p))
                    || s.ends_with(".git");
                if vcs {
                    vcs_skipped += 1;
                }
            }
        }
    }
    let pgp = get("validpgpkeys").is_some_and(|k| !k.is_empty());
    let algos = used.join("+");
    let weak = used.iter().all(|a| matches!(*a, "md5" | "sha1" | "ck"));
    let pgp_note = if pgp { ", plus a PGP signature check" } else { "" };
    if sources == 0 {
        "✓ no files to download".into()
    } else if used.is_empty() {
        format!("✗ no checksums: the {sources} downloaded file(s) are not verified{pgp_note}")
    } else if skipped == 0 && weak {
        format!("⚠ only weak {algos} checksums for {sources} file(s){pgp_note}")
    } else if skipped == 0 {
        format!("✓ {algos} for all {sources} downloaded file(s){pgp_note}")
    } else if skipped == vcs_skipped {
        format!("✓ {algos}; {skipped} of {sources} are git/VCS sources (not checksummed, normal for -git){pgp_note}")
    } else {
        format!("⚠ {skipped} of {sources} downloaded file(s) are not verified (SKIP){pgp_note}")
    }
}

/// Every `name=( … )` array in a bash file, as unquoted words.
fn bash_arrays(text: &str) -> Vec<(String, Vec<String>)> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(eq) = rest.find("=(") {
        let before = &rest[..eq];
        let name: String =
            before.chars().rev().take_while(|c| c.is_alphanumeric() || *c == '_').collect::<String>();
        let name: String = name.chars().rev().collect();
        let body = &rest[eq + 2..];
        let (words, used) = words_until_paren(body);
        // Only top-level assignments (start of a line, possibly indented).
        let line_start = before[..before.len() - name.len()]
            .chars()
            .last()
            .map_or(true, |c| matches!(c, '\n' | ' ' | '\t'));
        if !name.is_empty() && line_start {
            out.push((name, words));
        }
        rest = &body[used..];
    }
    out
}

/// Words until the closing `)`, honouring quotes and comments.
fn words_until_paren(s: &str) -> (Vec<String>, usize) {
    let mut words = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut in_word = false;
    let mut chars = s.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => cur.push(c),
            None => match c {
                '\'' | '"' => {
                    quote = Some(c);
                    in_word = true;
                }
                ')' => {
                    if in_word {
                        words.push(cur);
                    }
                    return (words, i + 1);
                }
                '#' if !in_word => {
                    while chars.peek().is_some_and(|(_, c)| *c != '\n') {
                        chars.next();
                    }
                }
                c if c.is_whitespace() => {
                    if in_word {
                        words.push(std::mem::take(&mut cur));
                        in_word = false;
                    }
                }
                '\\' => {
                    if let Some((_, n)) = chars.next() {
                        if n != '\n' {
                            cur.push(n);
                            in_word = true;
                        }
                    }
                }
                c => {
                    cur.push(c);
                    in_word = true;
                }
            },
        }
    }
    (words, s.len())
}

// ---- verify installed files ---------------------------------------------------------

/// Commands that compare installed files with the checksums recorded by the
/// package manager.
pub fn verify_cmds(b: &Backends, pkgs: &[Package]) -> Result<Cmds, String> {
    let native: Vec<String> = pkgs
        .iter()
        .filter(|p| matches!(p.source, Source::Repo | Source::Aur))
        .map(|p| p.name.clone())
        .collect();
    if native.is_empty() {
        return Err("Flatpak, Snap and Homebrew check their downloads when installing; only system packages can be re-verified".into());
    }
    let cmd = match b.native {
        Some(Native::Pacman) => b.sudo(&["pacman", "-Qkk"], native),
        Some(Native::Apt) => b.sudo(&["dpkg", "--verify"], native),
        Some(Native::Dnf | Native::Yum | Native::Zypper) => b.sudo(&["rpm", "-V"], native),
        Some(Native::Xbps) => b.sudo(&["xbps-pkgdb"], native),
        // apk can only audit the whole system.
        Some(Native::Apk) => b.sudo(&["apk", "audit", "--system"], []),
        None => return Err("No system package manager to verify with".into()),
    };
    Ok(vec![cmd])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &[&str]) -> Vec<String> {
        s.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn auto_yes_flags() {
        let got = auto_yes(&[
            v(&["sudo", "pacman", "-S", "--needed", "extra/vim"]),
            v(&["yay", "-S", "aur/foo"]),
            v(&["sudo", "apt", "install", "vim"]),
            v(&["doas", "zypper", "install", "vim"]),
            v(&["zypper", "remove", "vim"]),
            v(&["flatpak", "install", "flathub", "org.x.App"]),
            v(&["sudo", "xbps-install", "-Su"]),
            v(&["sudo", "apk", "add", "vim"]),
            v(&["sudo", "snap", "install", "foo"]),
            v(&["/home/linuxbrew/.linuxbrew/bin/brew", "install", "--formula", "jq"]),
        ]);
        assert_eq!(got[0], v(&["sudo", "pacman", "--noconfirm", "-S", "--needed", "extra/vim"]));
        assert_eq!(got[1], v(&["yay", "--noconfirm", "-S", "aur/foo"]));
        assert_eq!(got[2], v(&["sudo", "apt", "-y", "install", "vim"]));
        assert_eq!(
            got[3],
            v(&["doas", "zypper", "--non-interactive", "install", "--auto-agree-with-licenses", "vim"])
        );
        assert_eq!(got[4], v(&["zypper", "--non-interactive", "remove", "vim"]));
        assert_eq!(got[5], v(&["flatpak", "install", "-y", "flathub", "org.x.App"]));
        assert_eq!(got[6], v(&["sudo", "xbps-install", "-y", "-Su"]));
        assert_eq!(got[7], v(&["sudo", "apk", "add", "vim"]));
        assert_eq!(got[8], v(&["sudo", "snap", "install", "foo"]));
        assert_eq!(
            got[9],
            v(&[
                "env",
                "HOMEBREW_NO_ASK=1",
                "/home/linuxbrew/.linuxbrew/bin/brew",
                "install",
                "--formula",
                "jq"
            ])
        );
        // Applying twice changes nothing.
        assert_eq!(auto_yes(&got), got);
    }

    #[test]
    fn auto_yes_windows_paths() {
        assert_eq!(program_name(r"C:\ProgramData\chocolatey\bin\choco.exe"), "choco");
        assert_eq!(program_name(r"C:\Program Files\nodejs\NPM.CMD"), "NPM");
        assert_eq!(program_name("/usr/bin/pacman"), "pacman");
        let got = auto_yes(&[
            v(&["gsudo", "choco", "install", "git"]),
            v(&[r"C:\ProgramData\chocolatey\bin\choco.exe", "upgrade", "all"]),
        ]);
        assert_eq!(got[0], v(&["gsudo", "choco", "install", "-y", "git"]));
        assert_eq!(got[1], v(&[r"C:\ProgramData\chocolatey\bin\choco.exe", "upgrade", "-y", "all"]));
    }

    #[test]
    fn pacman_siglevel() {
        let conf = "[options]\nSigLevel    = Required DatabaseOptional\nLocalFileSigLevel = Optional\n\
                    #SigLevel = Never\n[core]\nInclude = /etc/pacman.d/mirrorlist\n\
                    [custom]\nSigLevel = Optional TrustAll\nServer = file:///x\n";
        let w = pacman_conf(conf);
        assert_eq!(w.len(), 1, "{w:?}");
        assert!(w[0].contains("[custom]") && w[0].contains("Optional TrustAll"));
        assert!(pacman_conf("[options]\nSigLevel = Required DatabaseOptional\n").is_empty());
    }

    #[test]
    fn apt_trust() {
        assert_eq!(apt_sources("deb [trusted=yes] http://x stable main\n", "x.list").len(), 1);
        assert_eq!(apt_sources("Types: deb\nURIs: http://x\nTrusted: yes\n", "x.sources").len(), 1);
        assert!(apt_sources(
            "# deb [trusted=yes] http://x\ndeb http://deb.debian.org/debian stable main\n",
            "s"
        )
        .is_empty());
        assert_eq!(apt_conf("APT::Get::AllowUnauthenticated \"true\";\n", "99x").len(), 1);
        assert!(apt_conf("APT::Install-Recommends \"false\";\n", "99x").is_empty());
    }

    #[test]
    fn yum_repos() {
        let repo = "[fedora]\nname=Fedora\nenabled=1\ngpgcheck=1\n\n[bad]\nenabled=1\ngpgcheck=0\n\n\
                    [off]\nenabled=0\ngpgcheck=0\n\n[inherit]\nenabled=1\n";
        assert_eq!(ini_off(repo, "gpgcheck", Some(false)), v(&["bad"]));
        assert_eq!(ini_off(repo, "gpgcheck", Some(true)), v(&["bad", "inherit"]));
        assert_eq!(ini_off("[main]\ngpgcheck=False\n", "gpgcheck", None), v(&["main"]));
        assert!(ini_off("[main]\ngpgcheck=True\n", "gpgcheck", None).is_empty());
    }

    #[test]
    fn flatpak_remotes() {
        let c = "[core]\nrepo_version=1\n\n[remote \"flathub\"]\nurl=https://dl.flathub.org/repo/\n\
                 gpg-verify=true\n\n[remote \"local\"]\nurl=file:///x\ngpg-verify=false\n";
        assert_eq!(flatpak_config(c), v(&["local"]));
    }

    #[test]
    fn pkgbuild_checksums() {
        let ok = "pkgname=code-bin\nsource=(${_pkgname}-bin.sh)\n\
                  source_x86_64=(code_${pkgver}_amd64.deb::https://x/stable)\n\
                  sha256sums=('bd0d9edf')\nsha256sums_x86_64=('62f0f344')\nsha256sums_aarch64=('1993b01d')\n";
        assert_eq!(checksum_report(ok, "x86_64"), "✓ sha256 for all 2 downloaded file(s)");

        let git = "pkgname=foo-git\nsource=('foo::git+https://x/foo.git'\n        'fix.patch')\n\
                   b2sums=('SKIP'\n        'abc')  # comment )\n";
        assert!(
            checksum_report(git, "x86_64").contains("1 of 2 are git/VCS sources"),
            "{}",
            checksum_report(git, "x86_64")
        );

        let skip = "pkgname=bar\nsource=(\"https://x/bar-$pkgver.tar.gz\" https://x/bar.sig)\n\
                    sha256sums=('SKIP' 'SKIP')\nvalidpgpkeys=('ABCDEF')\n";
        assert_eq!(
            checksum_report(skip, "x86_64"),
            "⚠ 2 of 2 downloaded file(s) are not verified (SKIP), plus a PGP signature check"
        );

        let none = "pkgname=baz\nsource=(https://x/baz.tar.gz)\n";
        assert!(checksum_report(none, "x86_64").starts_with("✗ no checksums"));

        let md5 = "pkgname=old\nsource=(https://x/a.tgz)\nmd5sums=('d41d8cd9')\n";
        assert!(checksum_report(md5, "x86_64").starts_with("⚠ only weak md5"));

        assert_eq!(checksum_report("pkgname=meta\ndepends=(a b)\n", "x86_64"), "✓ no files to download");
    }

    #[test]
    fn json_value() {
        let j = r#"{"results":[{"Name":"a-b","PackageBase" : "vscode-powershell","x":1}]}"#;
        assert_eq!(json_str(j, "PackageBase").as_deref(), Some("vscode-powershell"));
        assert_eq!(json_str(j, "Missing"), None);
    }

    #[test]
    fn verify_commands() {
        let b = test_backends(Native::Pacman);
        let pkgs = [Package::new(Source::Repo, "extra", "vim", "9", "", true)];
        assert_eq!(verify_cmds(&b, &pkgs).unwrap(), vec![v(&["sudo", "pacman", "-Qkk", "vim"])]);
        let flat = [Package::new(Source::Flatpak, "flathub", "org.x.App", "1", "", true)];
        assert!(verify_cmds(&b, &flat).is_err());
        let b = test_backends(Native::Dnf);
        assert_eq!(verify_cmds(&b, &pkgs).unwrap(), vec![v(&["sudo", "rpm", "-V", "vim"])]);
    }
}
