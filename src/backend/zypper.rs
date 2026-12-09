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
    table(&output("zypper", args))
        .into_iter()
        .filter(|r| r.len() >= 3)
        .map(|r| Package::new(Source::Repo, "zypper", &r[1], "", &r[2], r[0].contains('i')))
        .collect()
}

/// User-installed packages ("i+"); everything installed if none are marked.
pub fn installed(_b: &Backends) -> Vec<Package> {
    let rows: Vec<Vec<String>> = table(&output("zypper", ["-q", "--no-refresh", "search", "-i", "-t", "package"]))
        .into_iter()
        .filter(|r| r.len() >= 3)
        .collect();
    let any_user = rows.iter().any(|r| r[0] == "i+");
    rows.into_iter()
        .filter(|r| !any_user || r[0] == "i+")
        .map(|r| Package::new(Source::Repo, "zypper", &r[1], "", &r[2], true))
        .collect()
}

pub fn details(_b: &Backends, p: &Package) -> Vec<(String, String)> {
    let out = output("zypper", ["-q", "--no-refresh", "info", &p.name]);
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
    table(&output("zypper", ["-q", "--no-refresh", "list-updates"]))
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
