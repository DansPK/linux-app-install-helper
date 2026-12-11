# linux-app-install-helper

[![CI](https://github.com/DansPK/linux-app-install-helper/actions/workflows/ci.yml/badge.svg)](https://github.com/DansPK/linux-app-install-helper/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

A minimal terminal UI to **search, install, update and remove apps** on Linux,
macOS and Windows, with one interface for every major package manager.

Run it with `laih` (or the full name `linux-app-install-helper`).

```
 laih   Search  Installed  Updates (2)                      Arch Linux · pacman   all · repo · aur · flatpak
╭ Search packages ──────────────────────────────────────────────────────────────────────────────────────╮
│› firefox                                                                                               │
╰────────────────────────────────────────────────────────────────────────────────────────────────────────╯
╭ Results (175) ───────────────────────────╮╭ Details ───────────────────────────────────────────────────╮
│› ✓ repo    firefox  Fast, Private & Safe ││firefox                                                     │
│    aur     firefox-bin  Standalone web br││extra/firefox  161.0.1-1  ✓ installed                       │
│    flatpak Firefox  Fast, Private & Safe ││                                                            │
│    repo    firefox-esr  Standalone web br││Fast, Private & Safe Web Browser                            │
╰──────────────────────────────────────────╯╰────────────────────────────────────────────────────────────╯
 space mark  i install  r remove  c clear marks  / search  tab installed  f source  ? help  q quit
```

## Features

- **Search as you type** across your distro's repositories, the AUR, Flatpak, Snap, Homebrew,
  Chocolatey, npm and PyPI (through pipx),
  merged into one ranked list. Fast sources show up first; slower ones join as they arrive.
- **App details**: description, version, size, dependencies, homepage and more.
- **Install and remove**, one app or many at once: mark them with `space`, then install
  them all with a single confirmation.
- **Updates tab**: shows every app with a newer version (`current → new`). Update
  the ones you pick, or the whole system at once. The update count appears in the top bar.
- **Installed tab**: browse and filter what you have installed.
- **Safe by design**: every action asks first and shows the exact command, then runs it
  in your terminal so you see the output and type your own password.
- **No repeated yes/no questions**: after you confirm in laih, the package manager's
  own prompts are answered for you (`--noconfirm`, `-y`…), and laih returns by itself
  when the command succeeds. Press `a` in the confirm popup to switch this off.
- **Tamper checks**: the confirm popup tells you whether your package manager verifies
  signatures and checksums, and warns about settings that turn this off (for example
  `SigLevel = Never`, `[trusted=yes]` or `gpgcheck=0`). For AUR packages it downloads the
  PKGBUILD and shows whether its source files are pinned by checksums. Press `v` to
  check installed files against the checksums recorded by the package manager.
- **Robust**: slow or stuck commands time out, searches for an old query are cancelled
  as you type, failures are shown instead of silently returning nothing, and nothing
  keeps running after you quit.
- Minimal look that uses your terminal's own colors.

## Supported package managers

The system package manager is detected automatically.

| Package manager      | Distros                                        |
| -------------------- | ---------------------------------------------- |
| `pacman` + `yay`/`paru` | Arch, Manjaro, EndeavourOS, CachyOS, Athena… (AUR through yay or paru) |
| `apt`                | Debian, Ubuntu, Linux Mint, Pop!_OS, Kali…     |
| `dnf` (dnf4 and dnf5)| Fedora, RHEL 8+, Rocky, AlmaLinux, CentOS Stream |
| `yum`                | RHEL / CentOS 7                                |
| `zypper`             | openSUSE Tumbleweed and Leap, SLE              |
| `apk`                | Alpine Linux                                   |
| `xbps`               | Void Linux                                     |
| `flatpak`            | any distro with Flatpak installed              |
| `snap`               | any distro with snapd installed                |
| `choco`              | **Windows** ([Chocolatey](https://chocolatey.org)). Needs an administrator terminal, or [gsudo](https://github.com/gerardog/gsudo) installed |
| `npm`                | any OS with Node.js: global packages (`npm install -g`). Uses `sudo` only when the global folder isn't writable by you |
| `pipx` / `pip`       | any OS with Python: apps from PyPI, each in its own environment with pipx. Falls back to `pip install --user` when pipx is missing (not on distros that protect the system Python, such as Arch and Debian: install pipx there) |
| `brew`               | **macOS** (formulae and casks, i.e. apps like Firefox or VS Code) and any Linux distro with [Homebrew](https://brew.sh) (formulae). Runs as your user, never with sudo |

To force a specific manager, set `LAIH_PM`, e.g. `LAIH_PM=apt laih`.

## Installation

### Prebuilt binary (any distro, no Rust needed)

Download the archive for your CPU (`x86_64` or `aarch64`) from the
[Releases](https://github.com/DansPK/linux-app-install-helper/releases) page. The binary
is static, so it runs on any distro:

Download the matching `.sha256` file too, and check that the archive wasn't
corrupted or tampered with before installing:

```sh
sha256sum -c linux-app-install-helper-*-x86_64-unknown-linux-musl.sha256   # must say OK
tar xf linux-app-install-helper-*-x86_64-unknown-linux-musl.tar.gz
install -Dm755 linux-app-install-helper ~/.local/bin/linux-app-install-helper
ln -sf linux-app-install-helper ~/.local/bin/laih
```

### macOS

Install [Homebrew](https://brew.sh) first; laih uses it to install apps. Then download
the archive for your Mac from [Releases](https://github.com/DansPK/linux-app-install-helper/releases)
(`aarch64-apple-darwin` for Apple Silicon M1/M2/M3/M4, `x86_64-apple-darwin` for Intel),
plus its `.sha256` file:

```sh
cd ~/Downloads
shasum -a 256 -c linux-app-install-helper-*-apple-darwin.sha256   # must say OK
tar xf linux-app-install-helper-*-apple-darwin.tar.gz
mkdir -p ~/.local/bin
install -m755 linux-app-install-helper ~/.local/bin/linux-app-install-helper
ln -sf linux-app-install-helper ~/.local/bin/laih
```

If you downloaded the archive with a browser, macOS may block the binary because it
isn't signed by Apple. Allow it with
`xattr -d com.apple.quarantine ~/.local/bin/linux-app-install-helper`.
Building from source (below) works on macOS too (`brew install rust`).

### Windows

Install [Chocolatey](https://chocolatey.org/install) first. Download the
`x86_64-pc-windows-msvc` `.zip` from [Releases](https://github.com/DansPK/linux-app-install-helper/releases)
plus its `.sha256` file, and check it in PowerShell:

```powershell
(Get-FileHash .\linux-app-install-helper-*-x86_64-pc-windows-msvc.zip -Algorithm SHA256).Hash
Get-Content .\linux-app-install-helper-*-x86_64-pc-windows-msvc.sha256   # the hashes must match
```

Unzip it and put `linux-app-install-helper.exe` in a folder on your `PATH` (copy it
as `laih.exe` too for the short name). Run it in Windows Terminal. Chocolatey needs
administrator rights: open the terminal "as administrator", or install
[gsudo](https://github.com/gerardog/gsudo) (`choco install gsudo`) and laih will
use it to ask for elevation only when installing. npm and pipx work on Windows too.

### From source (any distro, macOS or Windows)

You need [Rust](https://www.rust-lang.org/tools/install) 1.77.2 or newer.

```sh
git clone https://github.com/DansPK/linux-app-install-helper.git
cd linux-app-install-helper
./install.sh
```

This builds the app and installs `linux-app-install-helper` and `laih` to
`~/.local/bin` (no root needed). Remove it with `./install.sh uninstall`.

### Arch Linux package

```sh
git clone https://github.com/DansPK/linux-app-install-helper.git
cd linux-app-install-helper/packaging
makepkg -si
```

This installs to `/usr/bin`. Remove it with `sudo pacman -R linux-app-install-helper`.

## Usage

```sh
laih            # open the app
laih firefox    # open it and search for "firefox" right away
laih --ask      # let the package manager ask its own yes/no questions
laih --help
```

Start typing to search. `✓` marks installed apps and `●` marks apps you've selected.

### Keys

| Key | Action |
| --- | --- |
| type | search (results update as you type) |
| `←` `→` `home` `end` | move the cursor in the search box |
| `ctrl-u` / `ctrl-w` | delete to the start / delete the previous word |
| `enter` | jump to the results list |
| `↑` `↓` / `j` `k` | move |
| `space` | mark / unmark an app (marks stay while you search for more) |
| `i` | install marked apps (or the selected one) |
| `r` | remove marked apps (or the selected one) |
| `u` | (Updates tab) update marked apps (or the selected one) |
| `U` | update everything |
| `c` | clear all marks |
| `v` | verify the files of marked (or the selected) installed apps |
| `a` | (confirm popup) turn auto-answering of prompts on or off |
| `tab` / `shift-tab` | switch between Search, Installed and Updates |
| `f`, `1`–`9`, `ctrl-f` | filter by source (all / repo / aur / flatpak / snap / brew / choco / npm / pip) |
| `/` | back to the search box |
| `pgup` / `pgdn` | scroll the details pane |
| `R` | refresh / re-check for updates |
| `?` | help |
| `q` / `esc` / `ctrl-c` | quit |

## How it works

laih is a front end: it runs your package manager's own commands and reads their
output. Searching, browsing and checking for updates never need root. Installing,
removing and updating show you the exact command (for example `sudo apt install …`,
`sudo dnf upgrade …`, `yay -S …`, `flatpak install …`) and run it in your terminal
once you confirm.

Notes for some distros:

- **Arch**: updates are checked with `checkupdates` (from `pacman-contrib`) when it's
  installed, so the check is fresh and safe without root. Arch doesn't support updating
  single repo packages (partial upgrades), so updating any repo package runs a full
  `yay -Syu` / `sudo pacman -Syu`. AUR, Flatpak, Snap and Homebrew apps can be updated one by one.
- **Debian / Ubuntu**: the update list comes from the package lists of your last
  `apt update`. "Update everything" (`U`) runs `apt update` first.
- **openSUSE Tumbleweed**: "update everything" uses `zypper dup`, as recommended for
  rolling releases.
- **Tamper checks**: your package manager already refuses packages whose signature or
  checksum is wrong. laih reads its config (`/etc/pacman.conf`, apt sources and
  `apt.conf.d`, dnf/yum/zypper repo files, Flatpak remotes) and warns in the confirm
  popup when a setting lets unsigned packages in. AUR packages are built from
  user-submitted PKGBUILDs: laih fetches the PKGBUILD and reports whether each
  downloaded file has a checksum (`✓`), is a git source (normal for `-git` packages),
  is not checked (`SKIP`, `⚠`) or has no checksums at all (`✗`). Note that
  auto-answering also skips the AUR helper's PKGBUILD review; use `laih --ask` if you
  review PKGBUILDs before building.
- **Verify** (`v`) runs `pacman -Qkk`, `dpkg --verify`, `rpm -V`, `xbps-pkgdb` or
  `apk audit` and lists every file that no longer matches its package.
- **Homebrew**: found on your `PATH` or in `/home/linuxbrew/.linuxbrew`. Brew checks the
  sha256 of every download itself. "Update everything" runs `brew update` and `brew upgrade`.
- **Chocolatey**: the details pane shows each package's moderation status (approved,
  exempted or not approved) and whether choco checks download checksums. laih warns
  when `checksumFiles` is off, `allowEmptyChecksums` is on, or a source uses plain
  `http://`. "Update everything" runs `choco upgrade all`.
- **npm**: updates use `npm install -g name@latest`, because `npm update -g` stays
  inside the saved version range and misses major versions. npm checks the integrity
  hash of every download.
- **PyPI (pipx / pip)**: PyPI has no search API any more, so search finds a project
  only by its exact name (`httpie`, `black`…). pipx installs each app in its own
  environment and never needs root.
- If `sudo` isn't installed but `doas` is, `doas` is used. When run as root, no prefix
  is added. On Windows, `gsudo` is used when laih isn't already elevated.

## Development

```sh
cargo build --release     # build
cargo test                # parser and command tests for every package manager
cargo clippy --all-targets -- -D warnings
cargo fmt
```

CI runs all of these on every push, and also checks that the code still builds with the
minimum supported Rust version (1.77.2, the first with safe argument quoting for
Windows `.cmd` programs like npm). CI also builds and tests on Windows. Pushing a tag like `v0.2.0` builds static
binaries and attaches them to a GitHub release.

The code is organized as:

- `src/main.rs`: app state, keys and the event loop
- `src/ui.rs`: drawing (built with [ratatui](https://ratatui.rs))
- `src/backend/`: one module per package manager (`pacman.rs`, `apt.rs`, `dnf.rs`,
  `yum.rs`, `zypper.rs`, `apk.rs`, `xbps.rs`, `flatpak.rs`, `snap.rs`, `brew.rs`,
  `choco.rs`, `npm.rs`, `pip.rs`)
- `src/backend/json.rs`: a small JSON reader for the tools that print JSON
- `src/backend/trust.rs`: auto-answering prompts, signature/checksum checks and verify
- `src/backend/run.rs`: runs commands with a timeout and cancellation, and collects errors

Adding a package manager means writing one module with the same small set of
functions (`search`, `installed`, `details`, `install`, `remove`, `updates`, `update`,
`full_update`) and adding it to the `Native` list in `src/backend/mod.rs`. Keep the
parsing in small pure functions and add tests with real output from that tool.

## Contributing

Issues and pull requests are welcome, especially reports from distros and package
manager versions that haven't been tried yet.

## License

[MIT](LICENSE) © 2026 DansPK
