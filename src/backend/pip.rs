//! Python apps from PyPI, managed by pipx or the user's pip installation.

use super::*;
use std::path::Path;

const REPO: &str = "pypi";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Pipx,
    Pip,
}

fn pip_command() -> &'static str {
    if which("pip3") {
        "pip3"
    } else {
        "pip"
    }
}

pub fn find() -> Option<Tool> {
    if which("pipx") {
        Some(Tool::Pipx)
    } else {
        which(pip_command()).then_some(Tool::Pip)
    }
}

fn normalize(name: &str) -> String {
    let mut normalized = String::with_capacity(name.len());
    for c in name.chars() {
        if matches!(c, '-' | '_' | '.') {
            if !normalized.ends_with('-') {
                normalized.push('-');
            }
        } else {
            normalized.push(c.to_ascii_lowercase());
        }
    }
    normalized
}

fn valid_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name.ends_with(|c: char| c.is_ascii_alphanumeric())
        && name.bytes().all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
}

struct Project {
    name: String,
    version: String,
    summary: String,
    details: Vec<(String, String)>,
}

fn parse_pypi(out: &str) -> Option<Project> {
    let json = Json::parse(out)?;
    let info = json.get("info")?;
    let name = info.get("name")?.text()?.to_string();
    if !valid_name(&name) {
        return None;
    }
    let version = info.get("version")?.text()?.to_string();
    let field = |key| info.get(key).and_then(Json::text);
    let details = [
        ("Summary", field("summary")),
        ("Version", Some(version.as_str())),
        ("Home page", field("home_page")),
        ("License", field("license_expression").or_else(|| field("license"))),
        ("Requires Python", field("requires_python")),
        ("Author", field("author")),
    ];
    let mut details = details
        .into_iter()
        .filter_map(|(key, value)| Some((key.to_string(), value?.to_string())))
        .collect::<Vec<_>>();
    if let Some(Json::Object(urls)) = info.get("project_urls") {
        details.extend(urls.iter().filter_map(|(label, url)| {
            let url = url.text()?;
            (Some(url) != field("home_page")).then(|| (label.clone(), url.to_string()))
        }));
    }
    Some(Project { name, version, summary: field("summary").unwrap_or_default().to_string(), details })
}

fn project(name: &str) -> Option<Project> {
    if !valid_name(name) || !which("curl") {
        return None;
    }
    let get = |name| {
        let url = format!("https://pypi.org/pypi/{name}/json");
        // Let PyPI's 404 JSON reach the parser without reporting a command error.
        parse_pypi(&output("curl", ["-sSL", "--max-time", "20", &url]))
    };
    let normalized = normalize(name);
    get(name).or_else(|| (normalized != name).then(|| get(&normalized)).flatten())
}

pub fn search(b: &Backends, q: &str) -> Vec<Package> {
    // The PyPI JSON endpoint only supports exact project names.
    let Some(project) = b.pip.and_then(|_| project(q.trim())) else {
        return Vec::new();
    };
    let normalized = normalize(&project.name);
    let local = installed(b).into_iter().find(|p| normalize(&p.name) == normalized);
    let mut package = Package::new(
        Source::Pip,
        REPO,
        local.as_ref().map_or_else(|| project.name.clone(), |p| p.name.clone()),
        project.version,
        project.summary,
        local.is_some(),
    );
    package.display = project.name;
    vec![package]
}

struct Venv {
    name: String,
    project: String,
    version: String,
    apps: Vec<String>,
}

fn parse_pipx_list(out: &str) -> Vec<Venv> {
    let json = Json::parse(out);
    let Some(Json::Object(venvs)) = json.as_ref().and_then(|json| json.get("venvs")) else {
        return Vec::new();
    };
    venvs
        .iter()
        .filter_map(|(name, venv)| {
            let main = venv.get("metadata")?.get("main_package")?;
            let project = main.get("package")?.text()?.to_string();
            let version = main.get("package_version")?.text()?.to_string();
            let apps = main
                .get("apps")
                .and_then(Json::array)
                .unwrap_or_default()
                .iter()
                .filter_map(|app| app.text().map(str::to_string))
                .collect();
            Some(Venv { name: name.clone(), project, version, apps })
        })
        .collect()
}

fn pipx_list() -> Vec<Venv> {
    parse_pipx_list(&output("pipx", ["list", "--json"]))
}

fn parse_pip_list(out: &str, outdated: bool) -> Vec<Package> {
    let Some(Json::Array(rows)) = Json::parse(out) else {
        return Vec::new();
    };
    rows.iter()
        .filter_map(|row| {
            let name = row.get("name")?.text()?;
            let version = row.get("version")?.text()?;
            if outdated {
                Some(Package::update(Source::Pip, REPO, name, version, row.get("latest_version")?.text()?))
            } else {
                Some(Package::new(Source::Pip, REPO, name, version, "", true))
            }
        })
        .collect()
}

pub fn installed(b: &Backends) -> Vec<Package> {
    match b.pip {
        Some(Tool::Pipx) => pipx_list()
            .into_iter()
            .map(|venv| {
                let mut p = Package::new(Source::Pip, REPO, venv.name, venv.version, "", true);
                p.display = venv.project;
                p
            })
            .collect(),
        Some(Tool::Pip) => parse_pip_list(&output(pip_command(), ["list", "--user", "--format=json"]), false),
        None => Vec::new(),
    }
}

pub fn details(b: &Backends, p: &Package) -> Vec<(String, String)> {
    let local = match b.pip {
        Some(Tool::Pipx) if p.installed => pipx_list().into_iter().find(|venv| venv.name == p.name),
        _ => None,
    };
    let name = local.as_ref().map_or(p.name.as_str(), |venv| &venv.project);
    let mut details = project(name).map(|project| project.details).unwrap_or_default();
    if let Some(venv) = local {
        details.push(("Installed".into(), venv.version));
        if !venv.apps.is_empty() {
            details.push(("Commands".into(), venv.apps.join(", ")));
        }
    } else if p.installed && b.pip == Some(Tool::Pip) {
        let installed = installed(b).into_iter().find(|local| normalize(&local.name) == normalize(&p.name));
        if let Some(local) = installed {
            details.push(("Installed".into(), local.version));
        }
    }
    details
}

pub fn externally_managed() -> bool {
    let path = output("python3", [
        "-c",
        "import sys, sysconfig; print(sysconfig.get_path('stdlib') if sys.prefix == sys.base_prefix else '')",
    ]);
    let path = path.trim();
    !path.is_empty() && Path::new(path).join("EXTERNALLY-MANAGED").is_file()
}

fn commands(b: &Backends, pkgs: &[Package], pipx: &str, pip: &[&str]) -> Cmds {
    if pkgs.is_empty() {
        return Vec::new();
    }
    match b.pip {
        Some(Tool::Pipx) => pkgs.iter().map(|p| argv(&["pipx", pipx, "--"], [p.name.clone()])).collect(),
        Some(Tool::Pip) => vec![argv(&[pip_command()], pip.iter().map(|s| s.to_string()).chain(names(pkgs)))],
        None => Vec::new(),
    }
}

fn managed_error(b: &Backends, pkgs: &[Package]) -> Option<Cmds> {
    (b.pip == Some(Tool::Pip) && !pkgs.is_empty() && externally_managed()).then(|| {
        vec![argv(
            &["python3", "-c", "raise SystemExit('System Python is externally managed. Install pipx to manage Python apps.')"],
            [],
        )]
    })
}

pub fn install(b: &Backends, pkgs: &[Package]) -> Cmds {
    // One package per command works with both old and multi-package pipx.
    managed_error(b, pkgs).unwrap_or_else(|| commands(b, pkgs, "install", &["install", "--user", "--"]))
}

pub fn remove(b: &Backends, pkgs: &[Package]) -> Cmds {
    commands(b, pkgs, "uninstall", &["uninstall", "--"])
}

pub fn updates(b: &Backends) -> Vec<Package> {
    match b.pip {
        Some(Tool::Pipx) => pipx_list()
            .into_iter()
            .filter_map(|venv| {
                let latest = project(&venv.project)?.version;
                let old_key = version_key(&venv.version)?;
                let new_key = version_key(&latest)?;
                if new_key <= old_key {
                    return None;
                }
                let mut p = Package::update(Source::Pip, REPO, &venv.name, &venv.version, &latest);
                p.display = venv.project;
                Some(p)
            })
            .collect(),
        Some(Tool::Pip) => {
            parse_pip_list(&output(pip_command(), ["list", "--user", "--outdated", "--format=json"]), true)
        }
        None => Vec::new(),
    }
}

pub fn update(b: &Backends, pkgs: &[Package]) -> Cmds {
    managed_error(b, pkgs).unwrap_or_else(|| commands(b, pkgs, "upgrade", &["install", "--user", "-U", "--"]))
}

pub fn full_update(b: &Backends) -> Cmds {
    match b.pip {
        Some(Tool::Pipx) => vec![argv(&["pipx", "upgrade-all"], [])],
        Some(Tool::Pip) => update(b, &updates(b)),
        None => Vec::new(),
    }
}

/// Order canonical PEP 440 public versions, as returned by pip and PyPI.
/// Local labels don't affect whether a newer public release is available.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Version {
    epoch: u64,
    release: Vec<u64>,
    pre: (u8, u64),
    post: Option<u64>,
    dev: (bool, u64),
}

fn version_key(version: &str) -> Option<Version> {
    let public = version.split('+').next()?;
    let (epoch, public) = match public.split_once('!') {
        Some((epoch, rest)) => (epoch.parse().ok()?, rest),
        None => (0, public),
    };
    let end = public.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(public.len());
    let (release, suffix) = public.split_at(end);
    let mut release =
        release.trim_end_matches('.').split('.').map(str::parse).collect::<Result<Vec<_>, _>>().ok()?;
    while release.last() == Some(&0) {
        release.pop();
    }
    let (pre, suffix) = match suffix.as_bytes().first() {
        Some(b'a' | b'b') => {
            let (n, rest) = number(&suffix[1..])?;
            ((if suffix.starts_with('a') { 1 } else { 2 }, n), rest)
        }
        Some(b'r') => {
            let (n, rest) = number(suffix.strip_prefix("rc")?)?;
            ((3, n), rest)
        }
        _ => ((4, 0), suffix),
    };
    let (post, suffix) = match suffix.strip_prefix(".post").or_else(|| suffix.strip_prefix("post")) {
        Some(rest) => {
            let (n, rest) = number(rest)?;
            (Some(n), rest)
        }
        None => (None, suffix),
    };
    let (dev, suffix) = match suffix.strip_prefix(".dev").or_else(|| suffix.strip_prefix("dev")) {
        Some(rest) => {
            let (n, rest) = number(rest)?;
            ((false, n), rest)
        }
        None => ((true, 0), suffix),
    };
    let pre = if pre.0 == 4 && post.is_none() && !dev.0 { (0, 0) } else { pre };
    suffix.is_empty().then_some(Version { epoch, release, pre, post, dev })
}

fn number(s: &str) -> Option<(u64, &str)> {
    let end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    Some((s[..end].parse().ok()?, &s[end..]))
}

enum Json {
    Object(Vec<(String, Json)>),
    Array(Vec<Json>),
    Text(String),
    Other,
}

impl Json {
    fn parse(mut input: &str) -> Option<Self> {
        let value = Self::value(&mut input, 0)?;
        input.trim().is_empty().then_some(value)
    }

    fn get(&self, key: &str) -> Option<&Self> {
        match self {
            Self::Object(fields) => fields.iter().find(|(name, _)| name == key).map(|(_, value)| value),
            _ => None,
        }
    }

    fn text(&self) -> Option<&str> {
        match self {
            Self::Text(value) if !value.is_empty() => Some(value),
            _ => None,
        }
    }

    fn array(&self) -> Option<&[Self]> {
        match self {
            Self::Array(values) => Some(values),
            _ => None,
        }
    }

    fn value(input: &mut &str, depth: usize) -> Option<Self> {
        if depth >= 64 {
            return None;
        }
        *input = input.trim_start();
        match input.as_bytes().first()? {
            b'{' => Self::items(input, "{", "}", |input| {
                let key = Self::string(input)?;
                *input = input.trim_start().strip_prefix(':')?;
                Some((key, Self::value(input, depth + 1)?))
            })
            .map(Self::Object),
            b'[' => Self::items(input, "[", "]", |input| Self::value(input, depth + 1)).map(Self::Array),
            b'"' => Self::string(input).map(Self::Text),
            _ => {
                let end =
                    input.find(|c: char| c.is_ascii_whitespace() || ",]}".contains(c)).unwrap_or(input.len());
                let (token, rest) = input.split_at(end);
                if !matches!(token, "null" | "true" | "false") && token.parse::<f64>().is_err() {
                    return None;
                }
                *input = rest;
                Some(Self::Other)
            }
        }
    }

    fn items<T>(
        input: &mut &str,
        open: &str,
        close: &str,
        mut item: impl FnMut(&mut &str) -> Option<T>,
    ) -> Option<Vec<T>> {
        *input = input.strip_prefix(open)?.trim_start();
        let mut values = Vec::new();
        if let Some(rest) = input.strip_prefix(close) {
            *input = rest;
            return Some(values);
        }
        loop {
            values.push(item(input)?);
            let rest = input.trim_start();
            if let Some(rest) = rest.strip_prefix(close) {
                *input = rest;
                return Some(values);
            }
            *input = rest.strip_prefix(',')?.trim_start();
        }
    }

    fn string(input: &mut &str) -> Option<String> {
        *input = input.strip_prefix('"')?;
        let mut value = String::new();
        loop {
            let c = take_char(input)?;
            match c {
                '"' => return Some(value),
                '\\' => value.push(match take_char(input)? {
                    c @ ('"' | '\\' | '/') => c,
                    'b' => '\x08',
                    'f' => '\x0c',
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    'u' => {
                        let high = hex_quad(input)?;
                        let code = if (0xd800..=0xdbff).contains(&high) {
                            *input = input.strip_prefix("\\u")?;
                            let low = hex_quad(input)?;
                            if !(0xdc00..=0xdfff).contains(&low) {
                                return None;
                            }
                            0x10000 + ((high - 0xd800) << 10) + low - 0xdc00
                        } else {
                            high
                        };
                        char::from_u32(code)?
                    }
                    _ => return None,
                }),
                '\0'..='\x1f' => return None,
                _ => value.push(c),
            }
        }
    }
}

fn take_char(input: &mut &str) -> Option<char> {
    let c = input.chars().next()?;
    *input = &input[c.len_utf8()..];
    Some(c)
}

fn hex_quad(input: &mut &str) -> Option<u32> {
    let code = u32::from_str_radix(input.get(..4)?, 16).ok()?;
    *input = &input[4..];
    Some(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pypi_metadata_uses_info_and_decodes_escapes() {
        let project = parse_pypi(
            r#"{
            "urls":[{"filename":"httpie-3.2.4.tar.gz","size":281196,"yanked":false}],
            "info":{"name":"httpie","version":"3.2.4","summary":"A \"friendly\" CLI \ud83d\ude80",
            "home_page":"https://httpie.io/", "project_urls":{"Homepage":"https://httpie.io/",
            "Documentation":"https://httpie.io/docs/cli"}, "license":"BSD-3-Clause",
            "requires_python":">=3.7", "author":"Jakub Roztocil"}
        }"#,
        )
        .unwrap();
        assert_eq!(project.name, "httpie");
        assert_eq!(project.version, "3.2.4");
        assert_eq!(project.summary, "A \"friendly\" CLI 🚀");
        assert!(project.details.contains(&("Documentation".into(), "https://httpie.io/docs/cli".into())));
        assert!(!project.details.iter().any(|(key, _)| key == "Homepage"));
        assert!(parse_pypi(r#"{"message":"Not Found"}"#).is_none());
        assert!(parse_pypi(r#"{"info":{"name":"httpie","version":"3.2.4"}"#).is_none());
    }

    #[test]
    fn pipx_reads_only_main_packages_and_preserves_environment_names() {
        let rows = parse_pipx_list(
            r#"{
          "pipx_spec_version": "0.1",
          "venvs": {
            "black-preview": {
              "metadata": {
                "injected_packages": {"click":{"package":"click","package_version":"8.1.8"}},
                "main_package": {
                  "apps": ["black", "blackd"], "package": "black", "package_version": "25.1.0",
                  "suffix": "-preview"
                }
              }
            },
            "broken": {"metadata": null}
          }
        }"#,
        );
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].name, "black-preview");
        assert_eq!(rows[0].project, "black");
        assert_eq!(rows[0].version, "25.1.0");
        assert_eq!(rows[0].apps, ["black", "blackd"]);
    }

    #[test]
    fn pip_reads_installed_and_outdated_lists() {
        let installed = parse_pip_list(r#"[{"name":"httpie","version":"3.2.3"}]"#, false);
        let outdated = parse_pip_list(
            r#"[{"name":"httpie","version":"3.2.3","latest_version":"3.2.4","latest_filetype":"wheel"}]"#,
            true,
        );
        assert_eq!(installed[0].name, "httpie");
        assert!(installed[0].installed);
        assert_eq!(installed[0].version, "3.2.3");
        assert_eq!(outdated[0].new_version.as_deref(), Some("3.2.4"));
        assert!(parse_pip_list("[]", true).is_empty());
    }

    #[test]
    fn normalized_names_and_versions() {
        assert_eq!(normalize("Foo.__-BAR"), "foo-bar");
        assert!(!valid_name("foo/bar"));
        let versions = [
            "1.9",
            "1.10.dev0",
            "1.10a1",
            "1.10b1",
            "1.10rc1",
            "1.10",
            "1.10.post1.dev1",
            "1.10.post1",
            "1!1",
        ];
        assert!(versions.windows(2).all(|w| version_key(w[0]).unwrap() < version_key(w[1]).unwrap()));
        assert!(version_key("1.10.0+local") == version_key("1.10"));
        assert!(version_key("not a version").is_none());
    }

    #[test]
    fn pipx_commands_target_one_environment_at_a_time() {
        let mut b = test_backends(Native::Apt);
        b.pip = Some(Tool::Pipx);
        let pkgs = parse_pip_list(
            r#"[{"name":"black","version":"25.1.0"},{"name":"httpie","version":"3.2.4"}]"#,
            false,
        );
        for (subcommand, commands) in [
            ("install", install(&b, &pkgs)),
            ("uninstall", remove(&b, &pkgs)),
            ("upgrade", update(&b, &pkgs)),
        ] {
            assert_eq!(
                commands,
                vec![
                    argv(&["pipx", subcommand, "--", "black"], []),
                    argv(&["pipx", subcommand, "--", "httpie"], []),
                ]
            );
        }
        assert_eq!(full_update(&b), vec![argv(&["pipx", "upgrade-all"], [])]);
    }
}
