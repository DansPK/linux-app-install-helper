use crate::backend::Source;
use crate::{ActionKind, App, Confirm, Focus, View};
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Clear, List, ListItem, Paragraph, Scrollbar, ScrollbarOrientation, ScrollbarState,
    Wrap,
};
use ratatui::Frame;

// Plain ANSI colors so the app follows the terminal's own theme.
const ACCENT: Color = Color::Blue;
const MUTED: Color = Color::DarkGray;

fn source_color(s: Source) -> Color {
    match s {
        Source::Repo => Color::Blue,
        Source::Aur => Color::Magenta,
        Source::Flatpak => Color::Cyan,
        Source::Snap => Color::LightGreen,
        Source::Brew => Color::Yellow,
        Source::Npm => Color::Red,
        Source::Pip => Color::LightBlue,
        Source::Choco => Color::LightYellow,
    }
}

fn panel(title: String, focused: bool) -> Block<'static> {
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(if focused { ACCENT } else { MUTED }))
        .title(Span::styled(format!(" {title} "), Style::new().bold()))
}

pub fn draw(f: &mut Frame, app: &mut App) {
    let [header, search, main, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(3),
        Constraint::Min(3),
        Constraint::Length(1),
    ])
    .areas(f.area());
    let [left, right] =
        Layout::horizontal([Constraint::Percentage(45), Constraint::Percentage(55)]).areas(main);

    draw_header(f, header, app);
    draw_search(f, search, app);
    draw_list(f, left, app);
    draw_details(f, right, app);
    draw_footer(f, footer, app);

    if let Some(c) = &app.confirm {
        draw_confirm(f, c, app);
    }
    if app.show_help {
        draw_help(f);
    }
}

fn draw_header(f: &mut Frame, area: Rect, app: &App) {
    let mut spans = vec![Span::styled(" laih ", Style::new().fg(ACCENT).bold()), Span::raw(" ")];
    let updates = match app.update_count {
        Some(n) if n > 0 => format!("Updates ({n})"),
        _ => "Updates".to_string(),
    };
    for (v, label) in
        [(View::Search, "Search"), (View::Installed, "Installed"), (View::Updates, updates.as_str())]
    {
        let style = if app.view == v {
            Style::new().fg(ACCENT).add_modifier(Modifier::REVERSED | Modifier::BOLD)
        } else {
            Style::new().fg(MUTED)
        };
        spans.push(Span::styled(format!(" {label} "), style));
    }
    f.render_widget(Line::from(spans), area);

    let b = &app.backends;
    let pm = match (b.native, &b.brew) {
        (Some(n), _) => n.name(),
        (None, Some(_)) => "brew",
        (None, None) => "no system package manager",
    };
    let mut right = vec![Span::styled(format!("{} · {pm}   ", b.distro), Style::new().fg(MUTED))];
    for (i, flt) in app.available_filters().into_iter().enumerate() {
        if i > 0 {
            right.push(Span::styled(" · ", Style::new().fg(MUTED)));
        }
        let style = if flt == app.filter { Style::new().fg(ACCENT).bold() } else { Style::new().fg(MUTED) };
        right.push(Span::styled(flt.label(), style));
    }
    right.push(Span::raw(" "));
    f.render_widget(Line::from(right).alignment(Alignment::Right), area);
}

fn draw_search(f: &mut Frame, area: Rect, app: &App) {
    let title = match app.view {
        View::Search => "Search packages",
        View::Installed => "Filter installed",
        View::Updates => "Filter updates",
    };
    let focused = app.focus == Focus::Search;
    let mut block = panel(title.into(), focused);
    if app.loading {
        block = block.title(
            Line::from(Span::styled(" loading… ", Style::new().fg(Color::Yellow)))
                .alignment(Alignment::Right),
        );
    }
    let inner = block.inner(area);
    let prompt = Span::styled("› ", Style::new().fg(ACCENT));
    let line = if app.query.is_empty() {
        let hint = match app.view {
            View::Search => "type an app name, e.g. firefox",
            View::Installed | View::Updates => "type to filter",
        };
        Line::from(vec![prompt, Span::styled(hint, Style::new().fg(MUTED))])
    } else {
        Line::from(vec![prompt, Span::raw(app.query.as_str())])
    };
    // Display width up to the cursor (wide characters count double).
    let before: String = app.query.chars().take(app.cursor).collect();
    let cursor_x = 2 + Span::raw(before).width() as u16;
    // Scroll sideways when the query is longer than the box.
    let offset = cursor_x.saturating_sub(inner.width.saturating_sub(1));
    f.render_widget(Paragraph::new(line).block(block).scroll((0, offset)), area);
    if focused {
        f.set_cursor_position((inner.x + cursor_x - offset, inner.y));
    }
}

fn draw_list(f: &mut Frame, area: Rect, app: &mut App) {
    let title = match app.view {
        View::Search if app.found > app.results.len() => {
            format!("Results ({} of {} found)", app.visible.len(), app.found)
        }
        View::Search => format!("Results ({})", app.visible.len()),
        View::Installed => format!("Installed ({})", app.visible.len()),
        View::Updates => format!("Updates ({})", app.visible.len()),
    };
    let mut block = panel(title, app.focus == Focus::List);
    if !app.marked.is_empty() {
        block = block.title(
            Line::from(Span::styled(
                format!(" ● {} marked ", app.marked.len()),
                Style::new().fg(Color::Yellow).bold(),
            ))
            .alignment(Alignment::Right),
        );
    }

    if app.visible.is_empty() {
        let msg = if app.loading && app.view == View::Updates {
            "Checking for updates…"
        } else if app.loading {
            "Loading…"
        } else if app.view == View::Updates && app.query.is_empty() {
            "✓ Everything is up to date"
        } else if app.view == View::Search && app.query.trim().chars().count() < 2 {
            "Type at least 2 characters to search"
        } else {
            "No packages found"
        };
        let p = Paragraph::new(Line::from(Span::styled(msg, Style::new().fg(MUTED))))
            .alignment(Alignment::Center)
            .block(block);
        f.render_widget(p, area);
        return;
    }

    let items: Vec<ListItem> = app
        .visible
        .iter()
        .map(|&i| {
            let p = &app.results[i];
            ListItem::new(Line::from(
                vec![
                    Span::styled(
                        if app.is_marked(p) { "● " } else { "  " },
                        Style::new().fg(Color::Yellow).bold(),
                    ),
                    Span::styled(if p.installed { "✓ " } else { "  " }, Style::new().fg(Color::Green)),
                    Span::styled(format!("{:<8}", p.tag()), Style::new().fg(source_color(p.source))),
                    Span::styled(p.display.clone(), Style::new().bold()),
                    Span::raw("  "),
                ]
                .into_iter()
                .chain(match &p.new_version {
                    Some(new) => vec![
                        Span::styled(p.version.clone(), Style::new().fg(MUTED)),
                        Span::styled(" → ", Style::new().fg(MUTED)),
                        Span::styled(new.clone(), Style::new().fg(Color::Green)),
                    ],
                    None => {
                        vec![Span::styled(p.description.clone(), Style::new().add_modifier(Modifier::DIM))]
                    }
                })
                .collect::<Vec<_>>(),
            ))
        })
        .collect();

    let list = List::new(items)
        .block(block)
        .highlight_symbol("› ")
        .highlight_style(Style::new().bg(Color::DarkGray));
    f.render_stateful_widget(list, area, &mut app.list_state);
    let rows = app.visible.len();
    scrollbar(f, area, rows, app.list_state.selected().unwrap_or(0), area.height.saturating_sub(2) as usize);
}

/// Thin scrollbar on the right border, only when the content overflows.
fn scrollbar(f: &mut Frame, area: Rect, content: usize, position: usize, viewport: usize) {
    if content <= viewport {
        return;
    }
    let mut state = ScrollbarState::new(content).position(position).viewport_content_length(viewport);
    let bar = Scrollbar::new(ScrollbarOrientation::VerticalRight)
        .begin_symbol(None)
        .end_symbol(None)
        .track_symbol(Some("│"))
        .track_style(Style::new().fg(MUTED))
        .thumb_style(Style::new().fg(ACCENT));
    let inner = Rect { y: area.y + 1, height: area.height.saturating_sub(2), ..area };
    f.render_stateful_widget(bar, inner, &mut state);
}

fn draw_details(f: &mut Frame, area: Rect, app: &mut App) {
    let block = panel("Details".into(), false);
    let Some(p) = app.selected() else {
        f.render_widget(block, area);
        return;
    };

    let mut lines = vec![
        Line::from(Span::styled(p.display.clone(), Style::new().fg(ACCENT).bold())),
        Line::from({
            let mut meta = vec![
                Span::styled(format!("{}/{}", p.repo, p.name), Style::new().fg(source_color(p.source))),
                Span::raw("  "),
                Span::styled(p.version.clone(), Style::new().fg(MUTED)),
            ];
            if let Some(new) = &p.new_version {
                meta.push(Span::styled(" → ", Style::new().fg(MUTED)));
                meta.push(Span::styled(new.clone(), Style::new().fg(Color::Green).bold()));
                meta.push(Span::styled("  update available", Style::new().fg(Color::Yellow)));
            } else if p.installed {
                meta.push(Span::styled("  ✓ installed", Style::new().fg(Color::Green)));
            }
            meta
        }),
        Line::default(),
    ];
    if !p.description.is_empty() {
        lines.push(Line::from(p.description.clone()));
        lines.push(Line::default());
    }

    match app.details.get(&p.key()) {
        None => lines.push(Line::from(Span::styled("Loading details…", Style::new().fg(MUTED)))),
        Some(info) if info.is_empty() => {
            lines.push(Line::from(Span::styled("No extra details available", Style::new().fg(MUTED))))
        }
        Some(info) => {
            let w = info.iter().map(|(k, _)| k.len()).max().unwrap_or(0).min(16);
            for (k, v) in info {
                if k == "!" {
                    lines.push(Line::from(Span::styled(format!("⚠ {v}"), Style::new().fg(Color::Red))));
                    continue;
                }
                let value = if k == "Checksums" {
                    Span::styled(v.clone(), Style::new().fg(check_color(v)))
                } else {
                    Span::raw(v.clone())
                };
                lines.push(Line::from(vec![
                    Span::styled(format!("{k:<w$}"), Style::new().fg(MUTED)),
                    Span::raw("  "),
                    value,
                ]));
            }
        }
    }

    // Stop scrolling at the end of the content (estimate wrapped lines).
    let inner = block.inner(area);
    let width = inner.width.max(1) as usize;
    let total: usize = lines.iter().map(|l| l.width().max(1).div_ceil(width)).sum();
    let max_scroll = total.saturating_sub(inner.height as usize);
    app.detail_scroll = app.detail_scroll.min(max_scroll as u16);

    let para = Paragraph::new(lines).block(block).wrap(Wrap { trim: false }).scroll((app.detail_scroll, 0));
    f.render_widget(para, area);
    if max_scroll > 0 {
        scrollbar(f, area, max_scroll + 1, app.detail_scroll as usize, 1);
    }
}

fn draw_footer(f: &mut Frame, area: Rect, app: &App) {
    let other = match app.view {
        View::Search => "installed",
        View::Installed => "updates",
        View::Updates => "search",
    };
    let hints: Vec<(&str, &str)> = match app.focus {
        Focus::Search => vec![
            ("enter", "search"),
            ("↑↓", "move"),
            ("tab", other),
            ("ctrl-f", "source"),
            ("esc", "clear/quit"),
        ],
        Focus::List if app.view == View::Updates => vec![
            ("space", "mark"),
            ("u", "update"),
            ("U", "update all"),
            ("c", "clear marks"),
            ("R", "re-check"),
            ("tab", other),
            ("?", "help"),
            ("q", "quit"),
        ],
        Focus::List => vec![
            ("space", "mark"),
            ("i", "install"),
            ("r", "remove"),
            ("c", "clear marks"),
            ("/", "search"),
            ("tab", other),
            ("f", "source"),
            ("?", "help"),
            ("q", "quit"),
        ],
    };
    let mut spans = vec![Span::raw(" ")];
    for (key, desc) in hints {
        spans.push(Span::styled(key, Style::new().fg(ACCENT).bold()));
        spans.push(Span::styled(format!(" {desc}  "), Style::new().fg(MUTED)));
    }
    match app.status.as_ref().filter(|s| s.visible()) {
        // Errors take the whole line so they can be read in full.
        Some(s) if s.error => {
            f.render_widget(
                Line::from(Span::styled(format!(" ⚠ {}", s.text), Style::new().fg(Color::Red))),
                area,
            );
        }
        Some(s) => {
            f.render_widget(Line::from(spans), area);
            f.render_widget(
                Line::from(Span::styled(format!("{} ", s.text), Style::new().fg(Color::Green)))
                    .alignment(Alignment::Right),
                area,
            );
        }
        None => f.render_widget(Line::from(spans), area),
    }
}

fn centered(area: Rect, w: u16, h: u16) -> Rect {
    let w = w.min(area.width);
    let h = h.min(area.height);
    Rect::new(area.x + (area.width - w) / 2, area.y + (area.height - h) / 2, w, h)
}

/// What protects this download: the package manager's signature checks and,
/// for AUR packages, the PKGBUILD's checksums.
fn security_lines(c: &Confirm, app: &App) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    let has = |s: Source| c.pkgs.iter().any(|p| p.source == s);
    let signed = c.pkgs.is_empty()
        || c.pkgs
            .iter()
            .any(|p| matches!(p.source, Source::Repo | Source::Flatpak | Source::Snap | Source::Brew));
    if app.trust_warnings.is_empty() {
        if signed {
            lines.push(Line::from(Span::styled(
                "🔒 Signatures and checksums are verified by the package manager",
                Style::new().fg(Color::Green),
            )));
        }
        if has(Source::Choco) {
            lines.push(Line::from(Span::styled(
                "🔒 Chocolatey checks the checksum of every download",
                Style::new().fg(Color::Green),
            )));
        }
    } else {
        for w in &app.trust_warnings {
            lines.push(Line::from(Span::styled(format!("⚠ {w}"), Style::new().fg(Color::Red))));
        }
    }
    // Language registries: anyone can publish, and nothing is signed.
    if has(Source::Npm) {
        lines.push(Line::from(Span::styled(
            "npm: checked against the registry's integrity hash; packages aren't signed or reviewed",
            Style::new().fg(Color::Yellow),
        )));
    }
    if has(Source::Pip) {
        lines.push(Line::from(Span::styled(
            "PyPI: downloaded over HTTPS; packages aren't signed or reviewed",
            Style::new().fg(Color::Yellow),
        )));
    }
    for p in c.pkgs.iter().filter(|p| p.source == Source::Aur) {
        let check = app
            .details
            .get(&p.key())
            .and_then(|d| d.iter().find(|(k, _)| k == "Checksums"))
            .map(|(_, v)| v.clone())
            .unwrap_or_else(|| "checking…".into());
        lines.push(Line::from(vec![
            Span::styled(format!("AUR {}: ", p.name), Style::new().fg(source_color(p.source))),
            Span::styled(check.clone(), Style::new().fg(check_color(&check))),
        ]));
    }
    lines
}

/// Green / yellow / red for "✓ …" / "⚠ …" / "✗ …" texts.
fn check_color(v: &str) -> Color {
    match v.chars().next() {
        Some('✓') => Color::Green,
        Some('⚠' | '?') => Color::Yellow,
        Some('✗') => Color::Red,
        _ => MUTED,
    }
}

fn draw_confirm(f: &mut Frame, c: &Confirm, app: &App) {
    const MAX_ROWS: usize = 12;
    let (verb, color) = match c.kind {
        ActionKind::Install => ("Install", ACCENT),
        ActionKind::Remove => ("Remove", Color::Red),
        ActionKind::Update => ("Update", Color::Green),
        ActionKind::Verify => ("Verify", ACCENT),
    };

    let title = match c.pkgs.len() {
        0 => "Update the whole system?".to_string(),
        1 => format!("{verb} this app?"),
        n => format!("{verb} these {n} apps?"),
    };
    let mut lines = vec![Line::from(Span::styled(title, Style::new().bold())), Line::default()];
    for p in c.pkgs.iter().take(MAX_ROWS) {
        lines.push(Line::from(
            vec![
                Span::styled(format!("  {:<8}", p.tag()), Style::new().fg(source_color(p.source))),
                Span::styled(p.display.clone(), Style::new().bold()),
                Span::styled(format!("  {}", p.version), Style::new().fg(MUTED)),
            ]
            .into_iter()
            .chain(
                p.new_version.iter().map(|n| Span::styled(format!(" → {n}"), Style::new().fg(Color::Green))),
            )
            .collect::<Vec<_>>(),
        ));
    }
    if c.pkgs.len() > MAX_ROWS {
        lines.push(Line::from(Span::styled(
            format!("  … and {} more", c.pkgs.len() - MAX_ROWS),
            Style::new().fg(MUTED),
        )));
    }
    if c.skipped > 0 {
        let why = match c.kind {
            ActionKind::Install => "already installed",
            ActionKind::Remove => "not installed",
            ActionKind::Update | ActionKind::Verify => "no update available",
        };
        lines.push(Line::from(Span::styled(
            format!("  ({} marked app(s) skipped: {why})", c.skipped),
            Style::new().fg(MUTED),
        )));
    }
    if let Some(note) = &c.note {
        lines.push(Line::default());
        lines.push(Line::from(Span::styled(note.clone(), Style::new().fg(Color::Yellow))));
    }
    if c.kind != ActionKind::Remove {
        lines.push(Line::default());
        lines.extend(security_lines(c, app));
    }
    lines.push(Line::default());
    for cmd in c.commands() {
        lines.push(Line::from(Span::styled(format!("$ {}", cmd.join(" ")), Style::new().fg(MUTED))));
    }
    lines.push(Line::default());
    let (auto, auto_color) = if c.auto { ("on", Color::Green) } else { ("off", MUTED) };
    lines.push(Line::from(vec![
        Span::styled("y", Style::new().fg(Color::Green).bold()),
        Span::raw(" yes    "),
        Span::styled("n", Style::new().fg(Color::Red).bold()),
        Span::raw(" no    "),
        Span::styled("a", Style::new().fg(ACCENT).bold()),
        Span::raw(" auto-answer prompts: "),
        Span::styled(auto, Style::new().fg(auto_color).bold()),
    ]));

    let width = 72u16;
    let inner_w = (width - 4) as usize;
    // Account for long command lines wrapping.
    let height: usize = lines.iter().map(|l| l.width().max(1).div_ceil(inner_w)).sum::<usize>() + 2;
    let area = centered(f.area(), width, height as u16);
    f.render_widget(Clear, area);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(color))
        .padding(ratatui::widgets::Padding::horizontal(1))
        .title(Span::styled(format!(" {verb} "), Style::new().fg(color).bold()));
    f.render_widget(Paragraph::new(lines).block(block).wrap(Wrap { trim: false }), area);
}

fn draw_help(f: &mut Frame) {
    let rows = [
        ("Search box", ""),
        ("  type", "search every source"),
        ("  enter", "search now, jump to results"),
        ("  ← → home end", "move the cursor"),
        ("  ctrl-u / ctrl-w", "delete to start / delete word"),
        ("  esc", "clear, or quit if empty"),
        ("", ""),
        ("Results", ""),
        ("  ↑↓ / j k", "move"),
        ("  g / G", "top / bottom"),
        ("  enter", "install, or remove if installed"),
        ("  space", "mark / unmark (for many at once)"),
        ("  i / r", "install / remove marked (or selected)"),
        ("  c", "clear all marks"),
        ("  u / U", "update marked or selected / update all"),
        ("  v", "verify installed files (checksums)"),
        ("  / or s", "back to search box"),
        ("  f or 1-9", "filter by source"),
        ("  R", "refresh / re-check updates"),
        ("  q / esc", "quit"),
        ("", ""),
        ("Anywhere", ""),
        ("  tab / shift-tab", "switch Search / Installed / Updates"),
        ("  pgup / pgdn", "scroll details"),
        ("  ctrl-f", "cycle source filter"),
        ("  ctrl-c", "quit"),
        ("", ""),
        ("Confirm popup", ""),
        ("  y / n", "go ahead / cancel"),
        ("  a", "auto-answer the package manager's prompts"),
    ];
    let area = centered(f.area(), 56, rows.len() as u16 + 4);
    f.render_widget(Clear, area);
    let lines: Vec<Line> = rows
        .iter()
        .map(|(k, d)| {
            if d.is_empty() {
                Line::from(Span::styled(*k, Style::new().fg(ACCENT).bold()))
            } else {
                Line::from(vec![
                    Span::styled(format!("{k:<20}"), Style::new().bold()),
                    Span::styled(*d, Style::new().fg(MUTED)),
                ])
            }
        })
        .collect();
    let block = panel("Keys".into(), true).title_bottom(
        Line::from(Span::styled(" press any key ", Style::new().fg(MUTED))).alignment(Alignment::Center),
    );
    f.render_widget(Paragraph::new(lines).block(block), area);
}
