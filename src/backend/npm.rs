//! npm: globally installed packages (`npm install -g`).
//!
//! Commands run as the current user when the global prefix (nvm, volta, fnm
//! or a custom user prefix) is writable, and use sudo only when it is
//! root-owned (e.g. `/usr` on distro installs).

use super::*;
use std::collections::HashMap;
use std::ffi::CString;
use std::os::raw::{c_char, c_int};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

const REPO: &str = "npm";
const CHECKSUM_NOTE: &str =
    "✓ npm verifies the integrity hash of every downloaded tarball against the registry";

extern "C" {
    /// libc `access(2)`: checks writability with the caller's real uid/gid.
    fn access(pathname: *const c_char, mode: c_int) -> c_int;
}
const W_OK: c_int = 2;

/// Is npm usable?
pub fn find() -> bool {
    which("npm")
}

fn run(args: &[&str]) -> String {
    output("npm", args.iter().copied())
}

pub fn search(_b: &Backends, q: &str) -> Vec<Package> {
    let out = run(&["search", "--json", "--searchlimit=50", q]);
    // Skip the local `npm ls` when the registry returned nothing.
    if out.trim().is_empty() || out.trim() == "[]" {
        return Vec::new();
    }
    parse_search(&out, &installed_set())
}

fn parse_search(out: &str, installed: &HashSet<String>) -> Vec<Package> {
    let Some(Json::Array(items)) = parse_json(out) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let name = item.get("name").and_then(Json::as_str).filter(|n| !n.is_empty())?;
            let version = item.get("version").and_then(Json::as_str).unwrap_or_default();
            let desc = item.get("description").and_then(Json::as_str).unwrap_or_default();
            Some(Package::new(Source::Npm, REPO, name, version, desc, installed.contains(name)))
        })
        .collect()
}

/// Packages the user installed with this tool.
pub fn installed(_b: &Backends) -> Vec<Package> {
    ls_packages(installed_map())
}

fn ls_packages(map: HashMap<String, String>) -> Vec<Package> {
    let mut pkgs: Vec<Package> = map
        .into_iter()
        .map(|(name, version)| Package::new(Source::Npm, REPO, name, version, "", true))
        .collect();
    pkgs.sort_by(|a, b| a.name.cmp(&b.name));
    pkgs
}

fn installed_map() -> HashMap<String, String> {
    parse_ls(&run(&["ls", "-g", "--depth=0", "--json"]))
}

fn installed_set() -> HashSet<String> {
    installed_map().into_keys().collect()
}

/// `npm ls -g --depth=0 --json` lists top-level packages under
/// `"dependencies"`. `npm` and `corepack` are real global packages too.
fn parse_ls(out: &str) -> HashMap<String, String> {
    let Some(Json::Object(root)) = parse_json(out) else {
        return HashMap::new();
    };
    let Some((_, Json::Object(deps))) = root.iter().find(|(k, _)| k == "dependencies") else {
        return HashMap::new();
    };
    deps.iter()
        .filter(|(name, _)| !name.is_empty())
        .map(|(name, info)| {
            let version = info.get("version").and_then(Json::as_str).unwrap_or_default();
            (name.clone(), version.to_string())
        })
        .collect()
}

/// (key, value) pairs; an empty key continues the previous value.
pub fn details(_b: &Backends, p: &Package) -> Vec<(String, String)> {
    let out = run(&["view", &p.name, "--json"]);
    let installed = p.installed.then(installed_map).and_then(|m| m.get(&p.name).cloned());
    let mut rows = parse_view(&out, installed.as_deref());
    if !rows.is_empty() {
        rows.insert(0, ("Checksums".into(), CHECKSUM_NOTE.into()));
    }
    rows
}

/// `npm view <name> --json` is a one-element array in npm 9+ and a bare
/// object in older npm. `installed` is the locally installed version.
fn parse_view(out: &str, installed: Option<&str>) -> Vec<(String, String)> {
    let root = match parse_json(out) {
        Some(Json::Array(items)) => items.into_iter().next(),
        Some(obj @ Json::Object(_)) => Some(obj),
        _ => None,
    };
    let Some(root) = root else {
        return Vec::new();
    };
    let field = |key: &str| root.get(key).and_then(Json::as_str).map(str::to_string);
    let mut rows = Vec::new();
    push_row(&mut rows, "Version", field("version"));
    push_row(&mut rows, "Installed", installed.map(str::to_string));
    push_row(
        &mut rows,
        "Latest",
        root.get("dist-tags").and_then(|d| d.get("latest")).and_then(Json::as_str).map(str::to_string),
    );
    push_row(&mut rows, "Description", field("description"));
    push_row(&mut rows, "Homepage", field("homepage"));
    push_row(
        &mut rows,
        "License",
        root.get("license")
            .and_then(|l| l.as_str().or_else(|| l.get("type").and_then(Json::as_str)))
            .map(str::to_string),
    );
    push_row(&mut rows, "Author", root.get("author").and_then(person));
    if let Some(m) = root.get("maintainers") {
        let list = match m {
            Json::Array(items) => items.iter().filter_map(person).collect::<Vec<_>>(),
            single => person(single).into_iter().collect(),
        };
        push_row(&mut rows, "Maintainers", Some(list.join(", ")));
    }
    if let Some(Json::Object(deps)) = root.get("dependencies") {
        let names: Vec<&str> = deps.iter().map(|(name, _)| name.as_str()).collect();
        push_row(&mut rows, "Dependencies", Some(names.join(", ")));
    }
    push_row(
        &mut rows,
        "Repository",
        root.get("repository")
            .and_then(|r| r.as_str().or_else(|| r.get("url").and_then(Json::as_str)))
            .map(str::to_string),
    );
    rows
}

fn push_row(rows: &mut Vec<(String, String)>, key: &str, value: Option<String>) {
    if let Some(v) = value.filter(|s| !s.is_empty()) {
        rows.push((key.to_string(), v));
    }
}

/// An npm `author` / `maintainers` entry: `"Name <email> (url)"` or an object.
fn person(v: &Json) -> Option<String> {
    if let Some(s) = v.as_str() {
        return (!s.is_empty()).then(|| s.to_string());
    }
    let name = v.get("name").and_then(Json::as_str).unwrap_or_default();
    let email = v.get("email").and_then(Json::as_str).unwrap_or_default();
    let url = v.get("url").and_then(Json::as_str).unwrap_or_default();
    let mut who = match (name.is_empty(), email.is_empty()) {
        (false, false) => format!("{name} <{email}>"),
        (false, true) => name.to_string(),
        (true, false) => email.to_string(),
        (true, true) => String::new(),
    };
    if !url.is_empty() {
        if who.is_empty() {
            who = url.to_string();
        } else {
            who.push_str(&format!(" ({url})"));
        }
    }
    (!who.is_empty()).then_some(who)
}

pub fn install(b: &Backends, pkgs: &[Package]) -> Cmds {
    if pkgs.is_empty() {
        return Vec::new();
    }
    vec![npm_global(b, &["npm", "install", "-g"], names(pkgs))]
}

pub fn remove(b: &Backends, pkgs: &[Package]) -> Cmds {
    if pkgs.is_empty() {
        return Vec::new();
    }
    vec![npm_global(b, &["npm", "uninstall", "-g"], names(pkgs))]
}

/// Installed packages with a newer version (use `Package::update`).
pub fn updates(_b: &Backends) -> Vec<Package> {
    parse_outdated(&run(&["outdated", "-g", "--json"]))
}

/// `npm outdated -g --json` exits 1 when anything is outdated, with valid
/// JSON on stdout (which `run::output` keeps).
fn parse_outdated(out: &str) -> Vec<Package> {
    let Some(Json::Object(entries)) = parse_json(out) else {
        return Vec::new();
    };
    let mut pkgs = Vec::new();
    for (name, info) in entries {
        if name.is_empty() {
            continue;
        }
        let items: Vec<&Json> = match &info {
            Json::Array(list) => list.iter().collect(),
            single => vec![single],
        };
        for item in items {
            let current = item.get("current").and_then(Json::as_str).unwrap_or_default();
            let Some(latest) = item.get("latest").and_then(Json::as_str).filter(|v| !v.is_empty()) else {
                continue;
            };
            if current != latest {
                pkgs.push(Package::update(Source::Npm, REPO, &name, current, latest));
            }
        }
    }
    pkgs
}

pub fn update(b: &Backends, pkgs: &[Package]) -> Cmds {
    if pkgs.is_empty() {
        return Vec::new();
    }
    vec![npm_global(b, &["npm", "install", "-g"], latest_specs(pkgs))]
}

/// Update everything this tool installed: install `@latest` for each outdated
/// package so major bumps are included (`npm update -g` stays inside the
/// ranges saved in the global package.json and would leave major updates).
pub fn full_update(b: &Backends) -> Cmds {
    update(b, &updates(b))
}

fn latest_specs(pkgs: &[Package]) -> Vec<String> {
    pkgs.iter().map(|p| format!("{}@latest", p.name)).collect()
}

/// `npm <args> <rest…>`, prefixed with sudo only when the global prefix is
/// not writable by the current user.
fn npm_global(b: &Backends, args: &[&str], rest: impl IntoIterator<Item = String>) -> Vec<String> {
    npm_with_prefix(b, prefix_writable(&global_prefix()), args, rest)
}

fn npm_with_prefix(
    b: &Backends,
    writable: bool,
    args: &[&str],
    rest: impl IntoIterator<Item = String>,
) -> Vec<String> {
    if writable {
        argv(args, rest)
    } else {
        b.sudo(args, rest)
    }
}

fn global_prefix() -> String {
    run(&["prefix", "-g"]).trim().to_string()
}

/// True when the current user can install into `prefix` without root.
fn prefix_writable(prefix: &str) -> bool {
    let prefix = prefix.trim();
    if prefix.is_empty() {
        return false;
    }
    let root = Path::new(prefix);
    // Global packages and their bin links live in <prefix>/lib/node_modules
    // and <prefix>/bin: check them when they exist (a past `sudo npm install
    // -g` may have left them root-owned inside a user prefix), else check the
    // prefix or its closest existing ancestor.
    let modules = root.join("lib/node_modules");
    let bin = root.join("bin");
    if (modules.is_dir() && !is_writable(&modules)) || (bin.is_dir() && !is_writable(&bin)) {
        return false;
    }
    let start = if modules.is_dir() { modules.as_path() } else { root };
    let mut dir = Some(start);
    while let Some(d) = dir {
        if d.exists() {
            return is_writable(d);
        }
        dir = d.parent();
    }
    false
}

fn is_writable(path: &Path) -> bool {
    let Ok(c_path) = CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: `c_path` is a valid NUL-terminated path; `access` only reads it.
    unsafe { access(c_path.as_ptr(), W_OK) == 0 }
}

// ---- minimal JSON parser ----------------------------------------------------
//
// npm's `--json` outputs need nested objects, arrays and escaped strings;
// `trust::json_str` only reads flat unescaped strings, so parse them here
// rather than adding a serde dependency.

#[derive(Clone, Debug, PartialEq)]
enum Json {
    Null,
    Bool,
    Num,
    Str(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
    fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(fields) => fields.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }
}

fn parse_json(text: &str) -> Option<Json> {
    let mut p = JsonParser { text, bytes: text.as_bytes(), pos: 0 };
    let value = p.value(0)?;
    p.ws();
    (p.pos == p.bytes.len()).then_some(value)
}

struct JsonParser<'a> {
    text: &'a str,
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn bump(&mut self) -> Option<u8> {
        let b = self.peek()?;
        self.pos += 1;
        Some(b)
    }

    fn ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.pos += 1;
        }
    }

    fn expect(&mut self, want: u8) -> Option<()> {
        (self.bump()? == want).then_some(())
    }

    fn literal(&mut self, word: &str, value: Json) -> Option<Json> {
        self.text.get(self.pos..)?.starts_with(word).then(|| {
            self.pos += word.len();
            value
        })
    }

    fn hex4(&mut self) -> Option<u32> {
        let end = self.pos.checked_add(4)?;
        let hex = self.text.get(self.pos..end)?;
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        self.pos = end;
        u32::from_str_radix(hex, 16).ok()
    }

    fn unicode_escape(&mut self) -> Option<char> {
        let first = self.hex4()?;
        let code = if (0xD800..=0xDBFF).contains(&first) {
            if !self.text.get(self.pos..)?.starts_with("\\u") {
                return None;
            }
            self.pos += 2;
            let second = self.hex4()?;
            if !(0xDC00..=0xDFFF).contains(&second) {
                return None;
            }
            0x10000 + ((first - 0xD800) << 10) + (second - 0xDC00)
        } else if (0xDC00..=0xDFFF).contains(&first) {
            return None;
        } else {
            first
        };
        char::from_u32(code)
    }

    fn string(&mut self) -> Option<String> {
        self.expect(b'"')?;
        let mut out = String::new();
        let mut start = self.pos;
        while let Some(b) = self.peek() {
            match b {
                b'"' => {
                    out.push_str(self.text.get(start..self.pos)?);
                    self.pos += 1;
                    return Some(out);
                }
                b'\\' => {
                    out.push_str(self.text.get(start..self.pos)?);
                    self.pos += 1;
                    match self.bump()? {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => out.push(self.unicode_escape()?),
                        _ => return None,
                    }
                    start = self.pos;
                }
                0x00..=0x1F => return None,
                _ => self.pos += 1,
            }
        }
        None
    }

    fn number(&mut self) -> Option<Json> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek()? {
            b'0' => self.pos += 1,
            b'1'..=b'9' => {
                self.pos += 1;
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return None,
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            let digits = self.pos;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
            if self.pos == digits {
                return None;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            let digits = self.pos;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
            if self.pos == digits {
                return None;
            }
        }
        (self.pos > start).then_some(Json::Num)
    }

    fn array(&mut self, depth: usize) -> Option<Json> {
        self.expect(b'[')?;
        self.ws();
        let mut items = Vec::new();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Some(Json::Array(items));
        }
        loop {
            items.push(self.value(depth + 1)?);
            self.ws();
            match self.bump()? {
                b',' => self.ws(),
                b']' => return Some(Json::Array(items)),
                _ => return None,
            }
        }
    }

    fn object(&mut self, depth: usize) -> Option<Json> {
        self.expect(b'{')?;
        self.ws();
        let mut fields = Vec::new();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Some(Json::Object(fields));
        }
        loop {
            let key = self.string()?;
            self.ws();
            self.expect(b':')?;
            let value = self.value(depth + 1)?;
            fields.push((key, value));
            self.ws();
            match self.bump()? {
                b',' => self.ws(),
                b'}' => return Some(Json::Object(fields)),
                _ => return None,
            }
        }
    }

    fn value(&mut self, depth: usize) -> Option<Json> {
        if depth > 64 {
            return None;
        }
        self.ws();
        match self.peek()? {
            b'"' => self.string().map(Json::Str),
            b'[' => self.array(depth),
            b'{' => self.object(depth),
            b't' => self.literal("true", Json::Bool),
            b'f' => self.literal("false", Json::Bool),
            b'n' => self.literal("null", Json::Null),
            b'-' | b'0'..=b'9' => self.number(),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn pkg(name: &str) -> Package {
        Package::new(Source::Npm, REPO, name, "", "", false)
    }

    fn get<'a>(rows: &'a [(String, String)], key: &str) -> Option<&'a str> {
        rows.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }

    #[test]
    fn json_parser_handles_escapes_and_rejects_bad_input() {
        let v = parse_json(
            r#"{"s":"a\"b\\c\/d\n\t\u00e9\ud83d\ude80 café","n":-12.5e+2,"b":true,"x":null,"a":[1,{}]}"#,
        )
        .unwrap();
        assert_eq!(v.get("s").and_then(Json::as_str), Some("a\"b\\c/d\n\té🚀 café"));
        assert_eq!(v.get("n"), Some(&Json::Num));
        assert_eq!(v.get("b"), Some(&Json::Bool));
        assert_eq!(v.get("x"), Some(&Json::Null));
        assert_eq!(v.get("a"), Some(&Json::Array(vec![Json::Num, Json::Object(vec![])])));

        for bad in [
            "",
            "{",
            r#"{"a":1,}"#,
            "[1,]",
            r#""unterminated"#,
            r#""\x""#,
            r#""\ud800""#,
            r#""\udc00""#,
            r#""\ud800\u0041""#,
            "\"raw\nnewline\"",
            "01",
            "1.",
            "{} trailing",
            "tru",
        ] {
            assert_eq!(parse_json(bad), None, "should reject {bad:?}");
        }
        let deep = format!("{}1{}", "[".repeat(70), "]".repeat(70));
        assert_eq!(parse_json(&deep), None);
    }

    #[test]
    fn search_output_marks_installed() {
        // Captured from npm 12 (`npm search --json --searchlimit=3 cowsay`).
        let out = "[\n\n\
            {\"name\":\"cowsay\",\"keywords\":[\"cow\"],\"version\":\"1.6.0\",\"description\":\"cowsay is a configurable talking cow\",\"license\":\"MIT\"}\n\n,\n\n\
            {\"name\":\"@afcms/cowsay-ng\",\"version\":\"0.1.4\",\"description\":\"Next-gen \\\"cowsay\\\"\"}\n\n,\n\n\
            {\"name\":\"no-desc\",\"version\":\"0.0.1\"}\n\n]\n";
        let installed = HashSet::from(["cowsay".to_string()]);
        let p = parse_search(out, &installed);
        assert_eq!(p.len(), 3);
        assert_eq!(
            (p[0].name.as_str(), p[0].repo.as_str(), p[0].version.as_str()),
            ("cowsay", "npm", "1.6.0")
        );
        assert_eq!(p[0].description, "cowsay is a configurable talking cow");
        assert!(p[0].installed);
        assert_eq!(p[1].description, "Next-gen \"cowsay\"");
        assert!(!p[1].installed);
        assert_eq!(p[2].description, "");
        assert!(parse_search("[]", &installed).is_empty());
        assert!(parse_search("", &installed).is_empty());
    }

    #[test]
    fn ls_output_keeps_npm_and_corepack() {
        // Captured from npm 12 (`npm ls -g --depth=0 --json`), plus corepack
        // and a linked package without a version.
        let out = r#"{
  "name": "lib",
  "dependencies": {
    "corepack": { "version": "0.31.0", "overridden": false },
    "npm": { "version": "12.2.3", "overridden": false },
    "semver": { "version": "7.8.6", "overridden": false },
    "@scope/linked": { "resolved": "file:../linked", "link": true }
  }
}"#;
        let map = parse_ls(out);
        assert_eq!(map.len(), 4);
        assert_eq!(map["npm"], "12.2.3");
        assert_eq!(map["corepack"], "0.31.0");
        assert_eq!(map["@scope/linked"], "");
        let pkgs = ls_packages(map);
        assert_eq!(
            pkgs.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
            ["@scope/linked", "corepack", "npm", "semver"]
        );
        assert!(pkgs.iter().all(|p| p.installed && p.repo == "npm" && p.source == Source::Npm));
        assert!(parse_ls("{}").is_empty());
        assert!(parse_ls(r#"{"name":"lib"}"#).is_empty());
    }

    #[test]
    fn view_output_modern_array_and_installed_version() {
        // Captured from npm 12 (`npm view cowsay --json`, trimmed).
        let out = r#"[
  {
    "_id": "cowsay@1.6.0",
    "name": "cowsay",
    "description": "cowsay is a configurable talking cow",
    "dist-tags": { "latest": "1.6.0" },
    "maintainers": ["piuccio <piuccio@gmail.com>"],
    "author": "Fabio Crisci <piuccio@gmail.com> (https://github.com/piuccio/)",
    "repository": { "type": "git", "url": "git+https://github.com/piuccio/cowsay.git" },
    "homepage": "https://github.com/piuccio/cowsay",
    "license": "MIT",
    "version": "1.6.0",
    "dependencies": {
      "get-stdin": "8.0.0",
      "string-width": "~2.1.1",
      "strip-final-newline": "2.0.0",
      "yargs": "15.4.1"
    }
  }
]"#;
        let rows = parse_view(out, Some("1.5.0"));
        assert_eq!(get(&rows, "Version"), Some("1.6.0"));
        assert_eq!(get(&rows, "Installed"), Some("1.5.0"));
        assert_eq!(get(&rows, "Latest"), Some("1.6.0"));
        assert_eq!(get(&rows, "Description"), Some("cowsay is a configurable talking cow"));
        assert_eq!(get(&rows, "Homepage"), Some("https://github.com/piuccio/cowsay"));
        assert_eq!(get(&rows, "License"), Some("MIT"));
        assert_eq!(
            get(&rows, "Author"),
            Some("Fabio Crisci <piuccio@gmail.com> (https://github.com/piuccio/)")
        );
        assert_eq!(get(&rows, "Maintainers"), Some("piuccio <piuccio@gmail.com>"));
        assert_eq!(get(&rows, "Dependencies"), Some("get-stdin, string-width, strip-final-newline, yargs"));
        assert_eq!(get(&rows, "Repository"), Some("git+https://github.com/piuccio/cowsay.git"));

        let not_installed = parse_view(out, None);
        assert_eq!(get(&not_installed, "Installed"), None);
    }

    #[test]
    fn view_output_legacy_object_and_object_people() {
        // Older npm (< 9) prints a bare object; people can be objects.
        let out = r#"{
  "name": "@scope/tool",
  "version": "2.0.0",
  "dist-tags": { "latest": "2.1.0" },
  "author": { "name": "Jane Doe", "email": "jane@example.com", "url": "https://example.com" },
  "maintainers": [
    { "name": "Jane Doe", "email": "jane@example.com" },
    "bob <bob@example.com>"
  ],
  "license": { "type": "ISC" },
  "repository": "https://github.com/example/tool"
}"#;
        let rows = parse_view(out, Some("1.9.0"));
        assert_eq!(get(&rows, "Version"), Some("2.0.0"));
        assert_eq!(get(&rows, "Installed"), Some("1.9.0"));
        assert_eq!(get(&rows, "Latest"), Some("2.1.0"));
        assert_eq!(get(&rows, "License"), Some("ISC"));
        assert_eq!(get(&rows, "Author"), Some("Jane Doe <jane@example.com> (https://example.com)"));
        assert_eq!(get(&rows, "Maintainers"), Some("Jane Doe <jane@example.com>, bob <bob@example.com>"));
        assert_eq!(get(&rows, "Repository"), Some("https://github.com/example/tool"));
        assert_eq!(get(&rows, "Dependencies"), None);
        assert!(parse_view("[]", None).is_empty());
        assert!(parse_view("npm ERR! 404", None).is_empty());
    }

    #[test]
    fn outdated_output_parses_current_and_latest() {
        let out = r#"{
  "cowsay": {
    "current": "1.5.0",
    "wanted": "1.6.0",
    "latest": "1.6.0",
    "dependent": "lib",
    "location": "/usr/lib/node_modules/cowsay"
  },
  "@angular/cli": {
    "current": "15.0.0",
    "wanted": "15.2.11",
    "latest": "19.0.0",
    "dependent": "lib",
    "location": "/usr/lib/node_modules/@angular/cli"
  },
  "missing-current": { "wanted": "1.0.0", "latest": "1.0.0" },
  "multi": [
    { "current": "1.0.0", "wanted": "1.0.1", "latest": "1.0.1" },
    { "current": "1.0.0", "wanted": "1.0.0", "latest": "1.0.0" }
  ]
}"#;
        let u = parse_outdated(out);
        assert_eq!(u.len(), 4);
        assert_eq!(
            (
                u[0].source,
                u[0].repo.as_str(),
                u[0].name.as_str(),
                u[0].version.as_str(),
                u[0].new_version.as_deref()
            ),
            (Source::Npm, "npm", "cowsay", "1.5.0", Some("1.6.0"))
        );
        assert!(u[0].installed);
        assert_eq!(
            (u[1].name.as_str(), u[1].version.as_str(), u[1].new_version.as_deref()),
            ("@angular/cli", "15.0.0", Some("19.0.0"))
        );
        assert_eq!((u[2].version.as_str(), u[2].new_version.as_deref()), ("", Some("1.0.0")));
        assert_eq!((u[3].name.as_str(), u[3].new_version.as_deref()), ("multi", Some("1.0.1")));
        assert!(parse_outdated("{}").is_empty());
        assert!(parse_outdated("").is_empty());
    }

    #[test]
    fn commands_use_sudo_only_for_unwritable_prefix() {
        let mut b = test_backends(Native::Apt);
        let pkgs = [pkg("cowsay"), pkg("@angular/cli")];
        let specs = latest_specs(&pkgs);
        assert_eq!(specs, ["cowsay@latest", "@angular/cli@latest"]);

        assert_eq!(
            npm_with_prefix(&b, true, &["npm", "install", "-g"], names(&pkgs)),
            argv(&["npm", "install", "-g", "cowsay", "@angular/cli"], [])
        );
        assert_eq!(
            npm_with_prefix(&b, false, &["npm", "uninstall", "-g"], names(&pkgs)),
            argv(&["sudo", "npm", "uninstall", "-g", "cowsay", "@angular/cli"], [])
        );
        assert_eq!(
            npm_with_prefix(&b, false, &["npm", "install", "-g"], specs.iter().cloned()),
            argv(&["sudo", "npm", "install", "-g", "cowsay@latest", "@angular/cli@latest"], [])
        );
        b.root_cmd = vec!["doas".into()];
        assert_eq!(
            npm_with_prefix(&b, false, &["npm", "install", "-g"], specs.iter().cloned()),
            argv(&["doas", "npm", "install", "-g", "cowsay@latest", "@angular/cli@latest"], [])
        );
        b.root_cmd.clear();
        assert_eq!(
            npm_with_prefix(&b, false, &["npm", "install", "-g"], specs),
            argv(&["npm", "install", "-g", "cowsay@latest", "@angular/cli@latest"], [])
        );

        // Empty selections never run `npm install -g` with no packages.
        assert!(install(&b, &[]).is_empty());
        assert!(remove(&b, &[]).is_empty());
        assert!(update(&b, &[]).is_empty());
    }

    #[test]
    fn prefix_writable_walks_to_existing_ancestor() {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("laih-npm-test-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(dir.join("lib/node_modules")).unwrap();

        assert!(!prefix_writable(""));
        assert!(prefix_writable(dir.to_str().unwrap()));
        assert!(prefix_writable(dir.join("a/b/c").to_str().unwrap()));
        assert!(prefix_writable("  /usr  ") == is_writable(Path::new("/usr")));

        // A previous `sudo npm install -g` may leave lib/node_modules
        // root-owned even when the prefix itself belongs to the user.
        let euid = {
            extern "C" {
                fn geteuid() -> u32;
            }
            // SAFETY: `geteuid` has no arguments or side effects.
            unsafe { geteuid() }
        };
        if euid != 0 {
            let modules = dir.join("lib/node_modules");
            std::fs::set_permissions(&modules, std::fs::Permissions::from_mode(0o555)).unwrap();
            assert!(!prefix_writable(dir.to_str().unwrap()));
            std::fs::set_permissions(&modules, std::fs::Permissions::from_mode(0o755)).unwrap();

            let read_only = dir.join("read-only");
            std::fs::create_dir(&read_only).unwrap();
            std::fs::set_permissions(&read_only, std::fs::Permissions::from_mode(0o555)).unwrap();
            assert!(!prefix_writable(read_only.join("sub").to_str().unwrap()));
            std::fs::set_permissions(&read_only, std::fs::Permissions::from_mode(0o755)).unwrap();

            let bin = dir.join("bin");
            std::fs::create_dir(&bin).unwrap();
            std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o555)).unwrap();
            assert!(!prefix_writable(dir.to_str().unwrap()));
            std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Runs real npm commands (search/view/ls/outdated only, never installs).
    #[test]
    #[ignore = "needs npm and network"]
    fn live_npm() {
        let b = Backends::detect();
        assert!(b.npm, "npm not found");
        let found = search(&b, "cowsay");
        let cow = found.iter().find(|p| p.name == "cowsay").expect("cowsay in search");
        assert_eq!(cow.repo, "npm");
        assert!(!cow.version.is_empty() && !cow.description.is_empty(), "{cow:?}");
        let rows = details(&b, cow);
        assert!(get(&rows, "Latest").is_some(), "{rows:?}");
        assert!(get(&rows, "Version").is_some(), "{rows:?}");
        let (_, errors) = within(None, || installed(&b));
        assert!(errors.is_empty(), "{errors:?}");
        let (_, errors) = within(None, || updates(&b));
        assert!(errors.is_empty(), "{errors:?}");
    }
}
