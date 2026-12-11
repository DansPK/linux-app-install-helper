//! Python apps from PyPI: pipx (one isolated environment per app), or
//! `pip install --user` when pipx is missing.
//!
//! Stub: `find` reports the tool as missing, so this source stays hidden
//! until it is implemented. Keep these signatures: `mod.rs` calls them.

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Pipx,
    Pip,
}

/// pipx if installed, else pip.
pub fn find() -> Option<Tool> {
    None
}

pub fn search(_b: &Backends, _q: &str) -> Vec<Package> {
    Vec::new()
}

/// Packages the user installed with this tool.
pub fn installed(_b: &Backends) -> Vec<Package> {
    Vec::new()
}

/// (key, value) pairs; an empty key continues the previous value.
pub fn details(_b: &Backends, _p: &Package) -> Vec<(String, String)> {
    Vec::new()
}

pub fn install(_b: &Backends, _pkgs: &[Package]) -> Cmds {
    Vec::new()
}

pub fn remove(_b: &Backends, _pkgs: &[Package]) -> Cmds {
    Vec::new()
}

/// Installed packages with a newer version (use `Package::update`).
pub fn updates(_b: &Backends) -> Vec<Package> {
    Vec::new()
}

pub fn update(_b: &Backends, _pkgs: &[Package]) -> Cmds {
    Vec::new()
}

/// Update everything this tool installed.
pub fn full_update(_b: &Backends) -> Cmds {
    Vec::new()
}
