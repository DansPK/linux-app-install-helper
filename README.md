# linux-app-install-helper

A minimal terminal UI to **search, install, update and remove apps** on Linux, with
one interface for every major package manager.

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

- **Search as you type** across your distro's repositories, the AUR, Flatpak and Snap,
  merged into one ranked list. Fast sources show up first; slower ones join as they arrive.
- **App details**: description, version, size, dependencies, homepage and more.
- **Install and remove**, one app or many at once: mark them with `space`, then install
  them all with a single confirmation.
- **Updates tab**: shows every app with a newer version (`current → new`). Update
  the ones you pick, or the whole system at once. The update count appears in the top bar.
- **Installed tab**: browse and filter what you have installed.
- **Safe by design**: every action asks first and shows the exact command, then runs it
  in your terminal so you see the output and type your own password.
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

To force a specific manager, set `LAIH_PM`, e.g. `LAIH_PM=apt laih`.

## Installation

### From source (any distro)

You need [Rust](https://www.rust-lang.org/tools/install) 1.74 or newer.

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
laih --help
```

Start typing to search. `✓` marks installed apps and `●` marks apps you've selected.

### Keys

| Key | Action |
| --- | --- |
| type | search (results update as you type) |
| `enter` | jump to the results list |
| `↑` `↓` / `j` `k` | move |
| `space` | mark / unmark an app (marks stay while you search for more) |
| `i` | install marked apps (or the selected one) |
| `r` | remove marked apps (or the selected one) |
| `u` | (Updates tab) update marked apps (or the selected one) |
| `U` | update everything |
| `c` | clear all marks |
| `tab` / `shift-tab` | switch between Search, Installed and Updates |
| `f`, `1`–`5`, `ctrl-f` | filter by source (all / repo / aur / flatpak / snap) |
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
  `yay -Syu` / `sudo pacman -Syu`. AUR, Flatpak and Snap apps can be updated one by one.
- **Debian / Ubuntu**: the update list comes from the package lists of your last
  `apt update`. "Update everything" (`U`) runs `apt update` first.
- **openSUSE Tumbleweed**: "update everything" uses `zypper dup`, as recommended for
  rolling releases.
- If `sudo` isn't installed but `doas` is, `doas` is used. When run as root, no prefix
  is added.

## Building

```sh
cargo build --release
```

The code is organized as:

- `src/main.rs`: app state, keys and the event loop
- `src/ui.rs`: drawing (built with [ratatui](https://ratatui.rs))
- `src/backend/`: one module per package manager (`pacman.rs`, `apt.rs`, `dnf.rs`,
  `yum.rs`, `zypper.rs`, `apk.rs`, `xbps.rs`, `flatpak.rs`, `snap.rs`)

Adding a package manager means writing one module with the same small set of
functions (`search`, `installed`, `details`, `install`, `remove`, `updates`, `update`,
`full_update`) and adding it to the `Native` list in `src/backend/mod.rs`.

## Contributing

Issues and pull requests are welcome, especially reports from distros and package
manager versions that haven't been tried yet.

## License

[MIT](LICENSE) © 2026 DansPK
