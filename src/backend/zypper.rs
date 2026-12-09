//! openSUSE (Tumbleweed / Leap), SLE: zypper.

use super::*;

/// Rows of a zypper table ("S | Name | Summary | Type"), header and the
/// "---+---" separator removed.
fn table(out: &str) -> Vec<Vec<String>> {
    out.lines()
        .filter(|l| l.contains('|') && !l.starts_with("--"))
        .map(|l| l.split('|').map(|c| c.trim().to_string()).collect::<Vec<_>>())
        .filter(|row| !row.iter().any(|c| c == "Name"))
        .collect()
}

pub fn search(_b: &Backends, q: &str) -> Vec<Package> {
    let args = ["-q", "--no-refresh", "search", "-t", "package"].into_iter().chain(q.split_whitespace());
    parse_search(&output("zypper", args))
}

fn parse_search(out: &str) -> Vec<Package> {
    table(out)
        .into_iter()
        .filter(|r| r.len() >= 3)
        .map(|r| Package::new(Source::Repo, "zypper", &r[1], "", &r[2], r[0].contains('i')))
        .collect()
}

/// User-installed packages ("i+"); everything installed if none are marked.
pub fn installed(_b: &Backends) -> Vec<Package> {
    parse_installed(&output("zypper", ["-q", "--no-refresh", "search", "-i", "-t", "package"]))
}

fn parse_installed(out: &str) -> Vec<Package> {
    let rows: Vec<Vec<String>> = table(out).into_iter().filter(|r| r.len() >= 3).collect();
    let any_user = rows.iter().any(|r| r[0] == "i+");
    rows.into_iter()
        .filter(|r| !any_user || r[0] == "i+")
        .map(|r| Package::new(Source::Repo, "zypper", &r[1], "", &r[2], true))
        .collect()
}

pub fn details(_b: &Backends, p: &Package) -> Vec<(String, String)> {
    parse_info(&output("zypper", ["-q", "--no-refresh", "info", &p.name]))
}

fn parse_info(out: &str) -> Vec<(String, String)> {
    let body: String = out
        .lines()
        .filter(|l| !l.starts_with("Information for") && !l.trim_start().starts_with("---"))
        .map(|l| format!("{l}\n"))
        .collect();
    parse_kv(&body, &["Name"])
}

pub fn install(b: &Backends, pkgs: &[Package]) -> Cmds {
    vec![b.sudo(&["zypper", "install"], names(pkgs))]
}

pub fn remove(b: &Backends, pkgs: &[Package]) -> Cmds {
    vec![b.sudo(&["zypper", "remove"], names(pkgs))]
}

/// `zypper list-updates`: "S | Repository | Name | Current | Available | Arch".
pub fn updates(_b: &Backends) -> Vec<Package> {
    parse_updates(&output("zypper", ["-q", "--no-refresh", "list-updates"]))
}

fn parse_updates(out: &str) -> Vec<Package> {
    table(out)
        .into_iter()
        .filter(|r| r.len() >= 5)
        .map(|r| Package::update(Source::Repo, &r[1], &r[2], &r[3], &r[4]))
        .collect()
}

pub fn update(b: &Backends, pkgs: &[Package]) -> Cmds {
    vec![b.sudo(&["zypper", "update"], names(pkgs))]
}

/// Tumbleweed is a rolling release and must use `dup`.
pub fn full_update(b: &Backends) -> Cmds {
    let cmd = if b.tumbleweed { "dup" } else { "update" };
    vec![b.sudo(&["zypper", "refresh"], []), b.sudo(&["zypper", cmd], [])]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_table() {
        let out = "\nS  | Name           | Summary                    | Type\n\
                   ---+----------------+----------------------------+--------\n\
                   i+ | neovim         | Vim-fork focused on agility | package\n\
                   \x20  | neovim-gtk     | GTK UI for Neovim          | package\n";
        let p = parse_search(out);
        assert_eq!(p.len(), 2, "header and separator skipped");
        assert_eq!((p[0].name.as_str(), p[0].installed), ("neovim", true));
        assert_eq!((p[1].name.as_str(), p[1].installed), ("neovim-gtk", false));
        assert_eq!(p[1].description, "GTK UI for Neovim");
    }

    #[test]
    fn installed_prefers_user_installed() {
        let out = "S  | Name     | Summary   | Type\n---+----------+-----------+--------\n\
                   i+ | aaa_base | Base      | package\ni  | bash-sh  | /bin/sh   | package\n";
        let p = parse_installed(out);
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].name, "aaa_base");
    }

    #[test]
    fn list_updates_table() {
        let out = "S  | Repository                 | Name               | Current Version | Available Version | Arch\n\
                   ---+----------------------------+--------------------+-----------------+-------------------+-------\n\
                   v  | openSUSE-Tumbleweed-Update | openSUSE-build-key | 1.0-68.1        | 1.0-70.1          | x86_64\n";
        let p = parse_updates(out);
        assert_eq!(p.len(), 1);
        assert_eq!((p[0].name.as_str(), p[0].version.as_str()), ("openSUSE-build-key", "1.0-68.1"));
        assert_eq!(p[0].new_version.as_deref(), Some("1.0-70.1"));
        assert_eq!(p[0].repo, "openSUSE-Tumbleweed-Update");
    }

    #[test]
    fn info_output() {
        let out = "\n\nInformation for package neovim:\n-------------------------------\n\
                   Repository     : openSUSE-Tumbleweed-Oss\nName           : neovim\n\
                   Version        : 0.12.7-1.1\nDescription    : \n    Neovim is a refactor\n";
        let kv = parse_info(out);
        assert_eq!(kv[0], ("Repository".into(), "openSUSE-Tumbleweed-Oss".into()));
        assert_eq!(kv[1], ("Version".into(), "0.12.7-1.1".into()));
        assert_eq!(kv[3], (String::new(), "Neovim is a refactor".into()));
    }

    #[test]
    fn tumbleweed_uses_dup() {
        let mut b = test_backends(Native::Zypper);
        assert_eq!(full_update(&b)[1], argv(&["sudo", "zypper", "update"], []));
        b.tumbleweed = true;
        assert_eq!(full_update(&b)[1], argv(&["sudo", "zypper", "dup"], []));
    }
}
