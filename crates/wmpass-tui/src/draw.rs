//! Everything drawn. No state changes here except where things were drawn, for the mouse,
//! and the list's scroll position, which ratatui keeps in its state.

use std::cell::RefCell;

use ratatui::Frame;
use unicode_width::UnicodeWidthChar;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Alignment, Constraint, Layout, Margin, Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, BorderType, Clear, HighlightSpacing, List, ListItem, Paragraph, Wrap};

use crate::app::{App, COMMANDS, Level, Overlay, Screen, Toast, palette_matches};
use crate::door::{self, Door, Field};
use crate::editor::{Editor, Slot, date_text};
use crate::engine::{Code, Secret};
use crate::generator::Knob;
use crate::glyphs::Glyph;
use crate::handover::{HandoverUi, Step};
use crate::input::Input;
use crate::settings::{self, Look, Setting};
use crate::join::{QUIET, Qr};
use crate::kit::{self, PaneLook, bar, fit, hint, pad, pane, pane_title, soft_pill, strong_pill, width};
use crate::link::{LinkUi, Role, Stage};
use crate::motion::Shown;
use crate::theme::{ALL, Theme, mix};
use crate::vault::{self, HEALTH_GROUPS, Line as DLine, Pane, Tab, VaultUi};

const MASK: &str = "••••••••••••";

/// Something on screen a click lands on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hit {
    /// Does what this key does.
    Key(KeyEvent),
    DoorField(Field),
    Recent(usize),
    Section(usize),
    Row(usize),
    Line(usize),
    Code(usize),
    Knob(usize),
    HealthGroup(usize),
    HealthEntry(usize),
    Setting(usize),
    PaletteRow(usize),
    PickRow(usize),
    ThemeRow(usize),
    EditorRow(usize),
    /// A custom field's name, or a security question's words.
    EditorName(usize),
    LinkDevice(usize),
    /// An overlay's own area, so a click on it reaches nothing beneath.
    Cover,
}

/// Where things were drawn this frame, in drawing order, and where the overlay's begin.
type Hits = (Vec<(Rect, Hit)>, Option<usize>);

thread_local! {
    /// Whether the last QR code drawn used big cells.
    static DREW_BIG: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Where the open popup's card is.
    static CARD: std::cell::Cell<Rect> = const { std::cell::Cell::new(Rect::ZERO) };
    static HITS: RefCell<Hits> = const { RefCell::new((Vec::new(), None)) };
}

/// Notes that a click inside `rect` means `hit`. Later notes sit on top of earlier ones.
fn hit(rect: Rect, what: Hit) {
    if rect.width > 0 && rect.height > 0 {
        HITS.with(|h| h.borrow_mut().0.push((rect, what)));
    }
}

/// What a click at `at` lands on: the topmost thing drawn there. With an overlay open, only
/// what it drew counts, and `Some(None)` means the click fell outside it.
pub fn hit_at(hits: &[(Rect, Hit)], overlay_from: Option<usize>, at: Position) -> Option<Option<Hit>> {
    let from = overlay_from.unwrap_or(0).min(hits.len());
    let found = hits[from..].iter().rev().find(|(r, _)| r.contains(at)).map(|(_, h)| h.clone());
    match (overlay_from, found) {
        (Some(_), found) => Some(found),
        (None, Some(found)) => Some(Some(found)),
        (None, None) => None,
    }
}

/// The key a hint names, when a click can press it.
fn key_of(name: &str) -> Option<KeyEvent> {
    let code = match name {
        "Enter" => KeyCode::Enter,
        "Esc" => KeyCode::Esc,
        "Tab" => KeyCode::Tab,
        "Space" => KeyCode::Char(' '),
        _ => {
            if let Some(rest) = name.strip_prefix('^')
                && let [ch] = rest.chars().collect::<Vec<_>>()[..]
            {
                return Some(KeyEvent::new(KeyCode::Char(ch.to_ascii_lowercase()), KeyModifiers::CONTROL));
            }
            let mut chars = name.chars();
            match (chars.next(), chars.next()) {
                (Some(ch), None) => KeyCode::Char(ch),
                _ => return None,
            }
        }
    };
    Some(KeyEvent::new(code, KeyModifiers::NONE))
}

/// Hints as they are drawn, each with the key a click presses.
type Hints<'a> = Vec<(Vec<Span<'a>>, Option<KeyEvent>)>;

/// The hints as they will be drawn, and their whole width.
/// Keys lose their caps when there is no room for them, and then some hints go; the first few
/// and the last two stay longest.
fn fit_hints<'a>(theme: &Theme, keys: &[(&str, &str)], under: Color, room: usize) -> (Hints<'a>, usize) {
    let total = |parts: &Hints<'_>| -> usize {
        parts.iter().map(|(spans, _)| spans.iter().map(Span::width).sum::<usize>() + HINT_GAP).sum::<usize>().saturating_sub(HINT_GAP)
    };
    let make = |close: bool| -> Hints<'a> { keys.iter().map(|(key, what)| (hint(theme, key, what, under, close), key_of(key))).collect() };
    let mut parts = make(false);
    if total(&parts) > room {
        parts = make(true);
    }
    while total(&parts) > room && !parts.is_empty() {
        let at = match parts.len() {
            len @ 4.. => len - 3,
            len => len / 2,
        };
        parts.remove(at);
    }
    let whole = total(&parts);
    (parts, whole)
}

const HINT_GAP: usize = 2;

/// A row of key hints, each one a button.
fn hint_bar(frame: &mut Frame, area: Rect, theme: &Theme, keys: &[(&str, &str)], align: Alignment) {
    let Some(under) = frame.buffer_mut().cell((area.x, area.y)).map(|c| c.bg).filter(|_| area.width > 0 && area.height > 0) else { return };
    let (parts, whole) = fit_hints(theme, keys, under, usize::from(area.width));
    let spare = area.width - whole as u16;
    let mut x = area.x
        + match align {
            Alignment::Left => 0,
            Alignment::Center => spare / 2,
            Alignment::Right => spare,
        };
    for (spans, key) in parts {
        let line = Line::from(spans);
        let rect = Rect { x, y: area.y, width: line.width() as u16, height: 1 };
        frame.render_widget(Paragraph::new(line), rect);
        if let Some(event) = key {
            hit(rect, Hit::Key(event));
        }
        x += rect.width + HINT_GAP as u16;
    }
}

/// Key hints over as many of `area`'s rows as they need, centred.
fn hint_rows(frame: &mut Frame, area: Rect, theme: &Theme, keys: &[(&str, &str)]) {
    let under = theme.bg;
    let mut rest = keys;
    for down in 0..area.height {
        if rest.is_empty() {
            return;
        }
        let last = down + 1 == area.height;
        let mut take = rest.len();
        while !last && take > 1 && fit_hints(theme, &rest[..take], under, usize::MAX).1 > usize::from(area.width) {
            take -= 1;
        }
        hint_bar(frame, kit::row(area, down), theme, &rest[..take], Alignment::Center);
        rest = &rest[take..];
    }
}

/// Draws a frame.
pub fn draw(frame: &mut Frame, app: &mut App) {
    HITS.with(|h| *h.borrow_mut() = (Vec::new(), None));
    draw_all(frame, app);
    app.theme.finish(frame.buffer_mut());
    let (hits, from) = HITS.with(|h| std::mem::take(&mut *h.borrow_mut()));
    app.hits = hits;
    app.overlay_from = from;
    app.link_drew_big = DREW_BIG.get();
}

/// A frame in layers: the page, the dimming behind a popup, the popup, and last the message.
fn draw_all(frame: &mut Frame, app: &mut App) {
    let theme = app.theme;
    let area = frame.area();
    frame.render_widget(Block::new().style(theme.base()), area);
    if area.width < 40 || area.height < 12 {
        let text = Paragraph::new("Make the window a little bigger").style(theme.dim()).alignment(Alignment::Center);
        frame.render_widget(text, centered(area, area.width, 1));
        return;
    }
    let page = match &app.screen {
        Screen::Door(_) => 1,
        Screen::Vault(ui) => 2 + ui.tab as u8,
    };
    let shown = Shown { page, popup: app.overlay.as_ref().map_or(0, Overlay::kind), message: app.toast.as_ref().map(|t| t.at) };
    app.motion.begin(shown, app.prefs.motion && theme.smooth());
    let lock_in = app.lock_in();
    let clip_left = app.clip.seconds_left();
    let moving = match &mut app.screen {
        Screen::Door(door) => {
            draw_door(frame, area, door, &theme, &app.prefs.recent);
            area
        }
        Screen::Vault(ui) => {
            let around = Around { lock_in, clip_left, prefs: &app.prefs };
            draw_vault(frame, area, ui, &theme, &around)
        }
    };
    app.motion.page(frame.buffer_mut(), moving);
    if let Some(overlay) = &mut app.overlay {
        app.motion.backdrop(frame.buffer_mut(), &theme);
        HITS.with(|h| {
            let mut h = h.borrow_mut();
            h.1 = Some(h.0.len());
        });
        let ui = match &app.screen {
            Screen::Vault(ui) => Some(&**ui),
            Screen::Door(_) => None,
        };
        CARD.set(Rect::ZERO);
        draw_overlay(frame, area, overlay, &theme, ui);
        app.motion.popup(frame.buffer_mut(), CARD.get());
    }
    if let Some(toast) = &app.toast {
        let at = draw_toast(frame, area, toast, &theme);
        app.motion.message(frame.buffer_mut(), at);
    }
}

fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height - height) / 2,
        width,
        height,
    }
}

/// Marks a row as the picked one, under the text that is drawn next.
fn band(frame: &mut Frame, area: Rect, theme: &Theme, colour: Color, focused: bool) {
    if theme.flat() {
        frame.buffer_mut().set_style(area, theme.selected(focused));
    } else {
        let under = frame.buffer_mut().cell((area.x, area.y)).map_or(theme.bg, |c| c.bg);
        kit::ground(frame, area, theme.row(under, colour, focused));
    }
    kit::edge(frame, area, if focused { colour } else { theme.low });
}

/// A strength meter of five segments.
fn meter<'a>(score: u8, theme: &Theme) -> Vec<Span<'a>> {
    let colour = theme.score(score);
    (0..5u8)
        .map(|n| {
            let on = n <= score;
            // Which are lit can also be told without colour.
            Span::styled(format!("{}{}", if on { "━━" } else { "──" }, if n == 4 { "" } else { " " }), Style::new().fg(if on { colour } else { theme.line }))
        })
        .collect()
}

fn score_word(score: u8) -> &'static str {
    match score {
        0 => "Very weak",
        1 => "Weak",
        2 => "Fair",
        3 => "Strong",
        _ => "Very strong",
    }
}

/// The message, over the foot of the page. Answers where it is.
fn draw_toast(frame: &mut Frame, area: Rect, toast: &Toast, theme: &Theme) -> Rect {
    let (icon, colour) = match toast.level {
        Level::Info => (Glyph::News, theme.info),
        Level::Good => (Glyph::Done, theme.ok),
        Level::Warn => (Glyph::Warning, theme.warn),
        Level::Bad => (Glyph::Problem, theme.danger),
    };
    let icon = theme.g.get(icon);
    let room = usize::from(area.width.saturating_sub(4));
    let used = width(icon) + 2 + width(&toast.text) + 4;
    let height = if area.height >= 22 && !theme.flat() { 3 } else { 1 };
    let w = (used as u16).min(area.width);
    let rect = Rect { x: area.right() - w, y: area.bottom() - height, width: w, height };
    frame.render_widget(Clear, rect);
    frame.render_widget(Block::new().style(Style::new().fg(theme.text).bg(theme.tint(theme.raised, colour, 0.18))), rect);
    kit::edge(frame, rect, colour);
    let line = Line::from(vec![
        Span::styled(format!("{icon}  "), Style::new().fg(colour).add_modifier(Modifier::BOLD)),
        Span::styled(fit(&toast.text, room.saturating_sub(width(icon) + 2)), theme.title()),
    ]);
    frame.render_widget(Paragraph::new(line), Rect { x: rect.x + 2, width: w.saturating_sub(2), ..kit::row(rect, height / 2) });
    rect
}

fn shield(theme: &Theme) -> Vec<Line<'static>> {
    const ART: [&str; 6] = ["▗▄▄▄▄▄▄▄▄▄▄▖", "▐██████████▌", "▐████▀▀████▌", "▐████  ████▌", " ▜████████▛ ", "   ▀▜██▛▀   "];
    ART.iter()
        .enumerate()
        .map(|(n, row)| {
            let t = n as f32 / (ART.len() - 1) as f32;
            Line::from(Span::styled(*row, Style::new().fg(theme.gradient(t)))).centered()
        })
        .collect()
}

fn brand_word(theme: &Theme) -> Line<'static> {
    let word = "W M   P A S S";
    let len = word.chars().count().max(2) - 1;
    let spans: Vec<Span> = word
        .chars()
        .enumerate()
        .map(|(n, ch)| Span::styled(ch.to_string(), Style::new().fg(theme.gradient(n as f32 / len as f32)).add_modifier(Modifier::BOLD)))
        .collect();
    Line::from(spans).centered()
}

/// The name and its mark, as the sidebar and the top bar show it.
fn brand(theme: &Theme) -> Line<'static> {
    Line::from(vec![
        Span::styled(theme.g.get(Glyph::Brand), Style::new().fg(theme.primary)),
        Span::styled(" WM", Style::new().fg(theme.gradient(0.2)).add_modifier(Modifier::BOLD)),
        Span::styled(" Pass", Style::new().fg(theme.gradient(0.9)).add_modifier(Modifier::BOLD)),
    ])
}

/// How a text box looks.
struct BoxLook<'a> {
    label: &'a str,
    secret: bool,
    focused: bool,
    placeholder: &'a str,
}

/// The part of what was typed that fits in `room`, and the cursor's column in it.
fn visible(input: &Input, secret: bool, room: usize) -> (String, u16) {
    let (line, col) = input.cursor_line_col();
    let text: Vec<char> = if secret { vec!['•'; input.text().chars().count()] } else { input.text().split('\n').nth(line).unwrap_or("").chars().collect() };
    let col = col.min(text.len());
    // Each character measured once: a long paste would otherwise cost its length squared a frame.
    let widths: Vec<usize> = text.iter().map(|c| c.width().unwrap_or(0)).collect();
    let mut before: usize = widths[..col].iter().sum();
    let mut skip = 0;
    while skip < col && before >= room.max(1) {
        before -= widths[skip];
        skip += 1;
    }
    (fit_chars(&text[skip..], &widths[skip..], room), u16::try_from(before).unwrap_or(u16::MAX))
}

/// The characters that fit in `room` columns, given each one's width, with nothing to say it
/// was cut: the cursor does.
fn fit_chars(chars: &[char], widths: &[usize], room: usize) -> String {
    let mut used = 0;
    chars
        .iter()
        .zip(widths)
        .take_while(|(_, w)| {
            used += **w;
            used <= room
        })
        .map(|(c, _)| *c)
        .collect()
}

/// The ground of a box to type in, set into what it lies on.
fn field_ground(theme: &Theme, under: Color, focused: bool) -> Color {
    if theme.flat() {
        return if focused { theme.select } else { theme.surface };
    }
    if under == theme.bg {
        return if focused { theme.raised } else { theme.surface };
    }
    mix(under, theme.bg, if focused { 0.95 } else { 0.5 })
}

/// Draws a text box, three rows with its label; returns where the cursor goes.
fn text_box(frame: &mut Frame, area: Rect, theme: &Theme, input: &Input, look: &BoxLook<'_>) -> Option<Position> {
    let BoxLook { label, secret, focused, placeholder } = *look;
    let label_style = if focused { theme.brand() } else { theme.dim() };
    let inner = if theme.flat() {
        let mut block = Block::bordered().border_type(BorderType::Rounded).border_style(theme.border(focused));
        if !label.is_empty() {
            block = block.title(Span::styled(format!(" {label} "), label_style));
        }
        let inner = block.inner(area);
        frame.render_widget(block, area);
        inner
    } else {
        frame.render_widget(Paragraph::new(Span::styled(label, label_style)), kit::row(area, 0));
        let boxed = kit::row(area, 1);
        let under = frame.buffer_mut().cell((boxed.x, boxed.y)).map_or(theme.bg, |c| c.bg);
        kit::ground(frame, boxed, field_ground(theme, under, focused));
        if focused {
            kit::edge(frame, boxed, theme.primary);
        }
        Rect { x: boxed.x + 2, width: boxed.width.saturating_sub(3), ..boxed }
    };
    let (shown, col) = visible(input, secret, usize::from(inner.width.saturating_sub(1)));
    let text = if input.is_empty() { Span::styled(placeholder.to_owned(), theme.faint()) } else { Span::styled(shown, theme.body()) };
    frame.render_widget(Paragraph::new(text), inner);
    focused.then(|| Position::new(inner.x + col, inner.y))
}

fn draw_door(frame: &mut Frame, area: Rect, door: &Door, theme: &Theme, recent: &[std::path::PathBuf]) {
    let fields = door.fields();
    let extra = if door.mode == door::Mode::Create { 2 } else { 0 };
    let form = 3 * fields.len() as u16 + 2 + extra;
    let logo_h = 6;
    // The hints go under the card; the shield gives way first when there is no room for all.
    let hints_h = match area.height {
        23.. => 3,
        16..23 => 2,
        _ => 1,
    };
    let room = area.height.saturating_sub(hints_h + 1);
    let logo = if form + logo_h + 6 <= room { logo_h } else { 0 };
    let height = (form + logo + 5).min(room);
    let stack = centered(area, 66, height + hints_h + 1);
    let card = Rect { height, ..stack };
    let inner = if theme.flat() {
        let block = Block::bordered().border_type(BorderType::Rounded).border_style(theme.border(false));
        let inner = block.inner(card).inner(Margin::new(2, 0));
        frame.render_widget(block, card);
        inner
    } else {
        kit::ground(frame, card, theme.surface);
        kit::glow(frame, card, theme, theme.primary, 9);
        card.inner(Margin::new(4, 1))
    };

    let mut y = inner.y;
    if logo > 0 {
        frame.render_widget(Paragraph::new(shield(theme)), Rect { y, height: logo, ..inner }.intersection(inner));
        y += logo;
    }
    frame.render_widget(Paragraph::new(brand_word(theme)), Rect { y, height: 1, ..inner }.intersection(inner));
    y += 1;
    let subtitle = match door.mode {
        door::Mode::Unlock if door::place_label(door.path.text()).is_some() => "Unlock the WM Pass app's vault".to_owned(),
        door::Mode::Unlock => {
            let name = std::path::Path::new(door.path.text())
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "your vault".into());
            format!("Unlock {name}")
        }
        door::Mode::Create => "A new vault, on this device only".to_owned(),
    };
    let subtitle = Line::from(Span::styled(fit(&subtitle, usize::from(inner.width)), theme.dim())).centered();
    frame.render_widget(Paragraph::new(subtitle), Rect { y, height: 1, ..inner }.intersection(inner));
    y += 2;

    let mut cursor = None;
    for field in &fields {
        if y + 2 > inner.bottom() {
            break;
        }
        let rect = Rect { y, height: 3, ..inner }.intersection(area);
        let focused = door.focus == *field && door.recent.is_none() && door.busy.is_none();
        let (label, input, secret, hint) = match field {
            Field::Path => ("Vault file", &door.path, false, door::default_new_path().to_string_lossy().into_owned()),
            Field::Name => ("Name", &door.name, false, "Personal".to_owned()),
            Field::Password => ("Password", &door.password, !door.show, if door.mode == door::Mode::Create { "Four or five random words work well".to_owned() } else { String::new() }),
            Field::Confirm => ("Password again", &door.confirm, !door.show, String::new()),
            Field::KeyFile => ("Key file", &door.key_file, false, "Path to the key file".to_owned()),
        };
        // The app's folder reads as what it is until the box is picked to change it.
        let shown;
        let input = match door::place_label(input.text()) {
            Some(place) if *field == Field::Path && !focused => {
                shown = Input::with(place);
                &shown
            }
            _ => input,
        };
        if let Some(at) = text_box(frame, rect, theme, input, &BoxLook { label, secret, focused, placeholder: &hint }) {
            cursor = Some(at);
        }
        hit(rect, Hit::DoorField(*field));
        y += 3;
        if *field == Field::Password
            && door.mode == door::Mode::Create
            && let Some((score, time)) = &door.strength
        {
            let mut spans = meter(*score, theme);
            spans.push(Span::styled(format!("  {}", score_word(*score)), Style::new().fg(theme.score(*score))));
            spans.push(Span::styled(format!(" · {time} to guess"), theme.faint()));
            frame.render_widget(Paragraph::new(Line::from(spans)), Rect { y, height: 1, ..inner }.intersection(inner));
            y += 2;
        }
    }
    let status: Line = if let Some(busy) = door.busy {
        Line::from(Span::styled(format!("◐ {busy}"), theme.brand())).centered()
    } else if let Some(error) = &door.error {
        Line::from(Span::styled(format!("{} {error}", theme.g.get(Glyph::Problem)), Style::new().fg(theme.danger))).centered()
    } else if let Some(notice) = &door.notice {
        Line::from(Span::styled(notice.clone(), Style::new().fg(theme.info))).centered()
    } else {
        Line::default()
    };
    if y < inner.bottom() {
        frame.render_widget(Paragraph::new(status).wrap(Wrap { trim: true }), Rect { y, height: 2.min(inner.bottom() - y), ..inner });
    }
    let hints = match door.mode {
        door::Mode::Unlock => {
            let mut keys = vec![("Enter", "unlock"), ("Tab", "next"), ("^N", "new vault"), ("^G", "from another device"), ("^B", "from a backup")];
            if !recent.is_empty() {
                keys.push(("^R", "recent"));
            }
            keys.push(("^F", "key file"));
            keys.push(("^S", "recovery shares"));
            keys.push(("Esc", "quit"));
            keys
        }
        door::Mode::Create => vec![("Enter", "next"), ("Tab", "move"), ("^P", "make a passphrase"), ("^R", if door.show { "hide" } else { "show" }), ("Esc", "back")],
    };
    let below = Rect { y: card.bottom() + 1, height: hints_h, ..area }.intersection(area).inner(Margin::new(1, 0));
    hint_rows(frame, Rect { height: below.height, width: below.width, ..below }, theme, &hints);
    if let Some(at) = door.recent {
        draw_recent(frame, area, theme, recent, at);
    } else if let Some(at) = cursor {
        frame.set_cursor_position(at);
    }
}

/// The vaults opened before, over the door.
fn draw_recent(frame: &mut Frame, area: Rect, theme: &Theme, recent: &[std::path::PathBuf], at: usize) {
    let inner = popup(frame, area, 72, recent.len() as u16 + 2, theme, "Recent vaults", theme.primary);
    let first = at.saturating_sub(usize::from(inner.height.saturating_sub(1)));
    for (n, path) in recent.iter().enumerate().skip(first).take(usize::from(inner.height)) {
        let line = kit::row(inner, (n - first) as u16);
        if n == at {
            band(frame, line, theme, theme.primary, true);
        }
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let dir = path.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
        let room = usize::from(line.width).saturating_sub(width(&name) + 7);
        let text = Line::from(vec![
            Span::styled(format!("  {} ", theme.g.get(Glyph::Brand)), Style::new().fg(theme.primary)),
            Span::styled(name, theme.title()),
            Span::styled(format!("  {}", fit(&dir, room)), theme.faint()),
        ]);
        frame.render_widget(Paragraph::new(text), line);
        hit(line, Hit::Recent(n));
    }
}

/// What the vault screen shows besides the vault: timers and the settings.
struct Around<'a> {
    lock_in: Option<std::time::Duration>,
    clip_left: Option<u64>,
    prefs: &'a crate::store::Prefs,
}

const SIDEBAR: u16 = 30;

/// How far apart two panes side by side are. Lines around them need no gap.
fn gutter(theme: &Theme) -> u16 {
    if theme.flat() { 0 } else { 2 }
}

/// Draws the vault; answers the part that changes with the tab.
fn draw_vault(frame: &mut Frame, area: Rect, ui: &mut VaultUi, theme: &Theme, around: &Around<'_>) -> Rect {
    // Room to breathe, where there is room.
    let gap = u16::from(area.height >= 22 && !theme.flat());
    let side_w = if area.width >= 110 { SIDEBAR } else { 0 };
    let main = Rect { x: area.x + side_w, width: area.width - side_w, ..area };
    let main = main.inner(Margin::new(if theme.flat() { 0 } else if main.width >= 70 { 2 } else { 1 }, 0));
    let [_, header, _, body, _, footer] = Layout::vertical([
        Constraint::Length(gap),
        Constraint::Length(1),
        Constraint::Length(gap),
        Constraint::Min(0),
        Constraint::Length(gap),
        Constraint::Length(1),
    ])
    .areas(main);
    ui.areas.sidebar = Rect::default();
    let card = side_w > 0 && draw_sidebar(frame, Rect { width: side_w, ..area }, ui, theme, Some(around));
    draw_header(frame, header, ui, theme, around, side_w == 0, !card);
    let cursor = match ui.tab {
        Tab::Items => draw_items(frame, body, ui, theme, side_w > 0),
        Tab::Codes => draw_codes(frame, body, ui, theme),
        Tab::Generator => {
            draw_generator(frame, body, ui, theme, around.prefs.gen_show_bits);
            None
        }
        Tab::Health => {
            draw_health(frame, body, ui, theme, around.prefs.health_score);
            None
        }
        Tab::Settings => {
            draw_settings(frame, body, ui, theme, around.prefs);
            None
        }
    };
    draw_footer(frame, footer, ui, theme);
    if let Some(at) = cursor {
        frame.set_cursor_position(at);
    }
    body
}

/// "4:05" to go.
fn clock(left: std::time::Duration) -> String {
    format!("{}:{:02}", left.as_secs() / 60, left.as_secs() % 60)
}

/// The colour of the time left before the vault locks.
fn lock_colour(left: std::time::Duration, theme: &Theme) -> Color {
    if left.as_secs() < 60 { theme.warn } else { theme.mid }
}

/// `whole` when there is no sidebar to hold the name; `notes` when the sidebar's card is not
/// showing the vault's name and countdowns either, so the header says them.
fn draw_header(frame: &mut Frame, area: Rect, ui: &mut VaultUi, theme: &Theme, around: &Around<'_>, whole: bool, notes: bool) {
    let mut x = area.x;
    if whole {
        // The name goes before the tabs where there is no sidebar to hold it.
        let name = if area.width >= 76 { brand(theme) } else { Line::from(Span::styled(theme.g.get(Glyph::Brand), theme.brand())) };
        let w = name.width() as u16;
        frame.render_widget(Paragraph::new(name), Rect { x, width: w.min(area.width), ..area });
        x += w + 1;
    }

    // What is worth saying about the vault, the most pressing first.
    let says = notes;
    let mut notes: Vec<Vec<Span>> = Vec::new();
    if says {
        if let Some(left) = around.clip_left {
            notes.push(vec![Span::styled(format!("{} {left}s", theme.g.get(Glyph::Clipboard)), Style::new().fg(theme.accent))]);
        }
        if let Some(left) = around.lock_in {
            notes.push(vec![Span::styled(format!("{} {}", theme.g.get(Glyph::Timer), clock(left)), Style::new().fg(lock_colour(left, theme)))]);
        }
    }
    if ui.engine.read_only {
        notes.push(soft_pill(theme, "read-only", theme.warn, theme.bg));
    }
    if ui.shelf_open {
        notes.push(soft_pill(theme, &format!("{} shelf open", theme.g.get(Glyph::Hidden)), theme.warn, theme.bg));
    }
    if says {
        notes.push(vec![Span::styled(whereabouts(ui), theme.title())]);
    }

    let names: Vec<(String, String)> = Tab::ALL
        .iter()
        .enumerate()
        .map(|(n, tab)| {
            let icon = theme.g.get(Glyph::Tab(n));
            let name = if icon.is_empty() { tab.name().to_owned() } else { format!("{icon} {}", tab.name()) };
            ((n + 1).to_string(), name)
        })
        .collect();
    let full: usize = names.iter().map(|(n, name)| width(n) + width(name) + 3).sum();
    // Without room for every name, only the open tab has one.
    let short = usize::from(area.right().saturating_sub(x)) < full;
    for (n, tab) in Tab::ALL.iter().enumerate() {
        let (number, name) = &names[n];
        let on = *tab == ui.tab;
        let spans = if on {
            strong_pill(theme, &format!("{number} {name}"), theme.primary)
        } else if short {
            vec![Span::styled(format!(" {number} "), theme.dim())]
        } else {
            vec![Span::styled(format!(" {number} "), theme.faint()), Span::styled(format!("{name} "), theme.dim().add_modifier(Modifier::BOLD))]
        };
        let line = Line::from(spans);
        let w = line.width() as u16;
        if x + w > area.right() {
            break;
        }
        let rect = Rect { x, width: w, ..area };
        frame.render_widget(Paragraph::new(line), rect);
        ui.areas.tabs[n] = rect;
        hit(rect, Hit::Key(KeyEvent::new(KeyCode::Char(char::from(b'1' + n as u8)), KeyModifiers::NONE)));
        x += w;
    }
    let mut right = area.right();
    for note in notes {
        let line = Line::from(note);
        let w = line.width() as u16;
        if x + w + 2 > right {
            break;
        }
        right -= w;
        frame.render_widget(Paragraph::new(line), Rect { x: right, width: w, ..area });
        right = right.saturating_sub(2);
    }
}

fn draw_footer(frame: &mut Frame, area: Rect, ui: &VaultUi, theme: &Theme) {
    let hints: Vec<(&str, &str)> = match ui.tab {
        Tab::Items if ui.searching => vec![("Enter", "done"), ("Esc", "clear")],
        Tab::Items if ui.in_trash() => vec![("u", "restore"), ("D", "delete for good"), ("?", "keys")],
        Tab::Items => match ui.pane {
            Pane::Sidebar if ui.picked_tag().is_some() => vec![("R", "rename tag"), ("D", "delete tag"), ("n", "new"), (":", "commands"), ("?", "keys")],
            Pane::Sidebar if ui.picked_folder().is_some() => vec![("R", "rename folder"), ("D", "remove folder"), ("n", "new"), (":", "commands"), ("?", "keys")],
            Pane::Detail => vec![("r", "show"), ("y", "copy line"), ("e", "edit"), (":", "commands"), ("?", "keys")],
            _ if !ui.marked.is_empty() => vec![("Space", "mark"), ("Esc", "unmark"), ("d", "trash"), ("m", "folder"), (":", "more"), ("?", "keys")],
            _ => vec![("/", "search"), ("c", "copy"), ("u", "user"), ("n", "new"), ("Space", "mark"), (":", "commands"), ("?", "keys")],
        },
        Tab::Codes => vec![("Enter", "copy"), ("/", "filter"), ("o", "open item"), (":", "commands"), ("?", "keys")],
        Tab::Generator => vec![("←→", "change"), ("Enter", if ui.generator.knob() == Knob::Pattern { "edit" } else { "again" }), ("c", "copy"), ("p", "presets"), ("s", "save as login"), (":", "commands"), ("?", "keys")],
        Tab::Health => vec![("←→", "group"), ("Enter", "open"), ("i", "ignore"), ("m", "merge duplicates"), ("r", "check again"), (":", "commands"), ("?", "keys")],
        Tab::Settings => vec![("↑↓", "move"), ("←→", "change"), ("Enter", "open"), (":", "commands"), ("?", "keys")],
    };
    hint_bar(frame, area, theme, &hints, Alignment::Left);
}

fn draw_items(frame: &mut Frame, area: Rect, ui: &mut VaultUi, theme: &Theme, beside: bool) -> Option<Position> {
    let mut area = area;
    if !beside && ui.pane == Pane::Sidebar {
        // Where the sidebar is not always there, it comes out when it has the keyboard.
        let [side, rest] = Layout::horizontal([Constraint::Length(SIDEBAR - 2), Constraint::Min(0)]).spacing(gutter(theme)).areas(area);
        draw_sidebar(frame, side, ui, theme, None);
        area = rest;
    }
    ui.areas.list = Rect::default();
    ui.areas.detail = Rect::default();
    if area.width < 72 {
        if ui.pane == Pane::Detail {
            draw_detail(frame, area, ui, theme);
            return None;
        }
        return draw_list(frame, area, ui, theme);
    }
    let [list, detail] = Layout::horizontal([Constraint::Percentage(44), Constraint::Min(30)]).spacing(gutter(theme)).areas(area);
    let cursor = draw_list(frame, list, ui, theme);
    draw_detail(frame, detail, ui, theme);
    cursor
}

/// Answers whether the vault's card, its name and countdowns, had room to show.
fn draw_sidebar(frame: &mut Frame, area: Rect, ui: &mut VaultUi, theme: &Theme, around: Option<&Around<'_>>) -> bool {
    ui.areas.sidebar = area;
    let here = ui.tab == Tab::Items;
    let focused = here && ui.pane == Pane::Sidebar;
    let title = match around {
        Some(_) => brand(theme),
        None => Line::from(pane_title(theme, "Vault", focused)),
    };
    let mut inner = pane(frame, area, theme, PaneLook { title, note: Line::default(), shade: theme.surface, focused });
    let mut card = false;
    if let Some(around) = around {
        let rest = draw_vault_card(frame, inner, ui, theme, around);
        card = rest != inner;
        inner = rest;
    }

    // Each line: a section by its number, or a gap over a heading where there is room for them.
    let headings = ui.sections.iter().filter(|s| s.heading).count();
    let gaps = ui.sections.len() + headings <= usize::from(inner.height);
    let mut lines: Vec<Option<usize>> = Vec::new();
    for (n, section) in ui.sections.iter().enumerate() {
        if section.heading && gaps {
            lines.push(None);
        }
        lines.push(Some(n));
    }
    let room = usize::from(inner.height);
    let picked_line = lines.iter().position(|n| *n == Some(ui.section)).unwrap_or(0);
    let first = (picked_line + 2).saturating_sub(room).min(lines.len().saturating_sub(room));
    let cells = usize::from(inner.width);
    for (down, n) in lines.iter().skip(first).take(room).enumerate() {
        let Some(n) = *n else { continue };
        let section = &ui.sections[n];
        let line = kit::row(inner, down as u16);
        if section.heading {
            frame.render_widget(Paragraph::new(Span::styled(section.label.to_uppercase(), theme.heading())), line);
            continue;
        }
        let picked = n == ui.section && here;
        if picked {
            let wide = if theme.flat() { line } else { Rect { x: line.x - 1, width: line.width + 2, ..line } };
            band(frame, wide, theme, theme.primary, focused);
        }
        let count = if section.count == 0 { String::new() } else { section.count.to_string() };
        let label = pad(&section.label, cells.saturating_sub(width(&count) + 4));
        let text = Line::from(vec![
            Span::styled(format!(" {} ", theme.g.get(section.icon)), Style::new().fg(if picked { theme.primary } else { theme.low })),
            Span::styled(label, if picked { theme.title() } else { theme.dim() }),
            Span::styled(format!(" {count}"), theme.faint()),
        ]);
        frame.render_widget(Paragraph::new(text), if theme.flat() { line } else { Rect { x: line.x, ..line } });
        hit(line, Hit::Section(n));
    }
    card
}

/// The vault's name, after that of the one it is nested in.
fn whereabouts(ui: &VaultUi) -> String {
    ui.engine.nested_in().map_or_else(|| ui.engine.name.clone(), |outer| format!("{outer} › {}", ui.engine.name))
}

/// The vault's name and what is counting down, at the foot of the sidebar. Answers what is left
/// for the rest of it.
fn draw_vault_card(frame: &mut Frame, inner: Rect, ui: &VaultUi, theme: &Theme, around: &Around<'_>) -> Rect {
    let cells = inner.width.saturating_sub(if theme.flat() { 0 } else { 3 });
    let mut lines = vec![Line::from(Span::styled(fit(&whereabouts(ui), usize::from(cells)), theme.title()))];
    let mut countdown = |what: &str, icon: Glyph, left: String, ratio: f64, colour: Color| {
        let label = format!("{} {what}", theme.g.get(icon));
        let gap = usize::from(cells).saturating_sub(width(&label) + width(&left));
        lines.push(Line::from(vec![
            Span::styled(label, theme.dim()),
            Span::raw(" ".repeat(gap)),
            Span::styled(left, Style::new().fg(colour)),
        ]));
        lines.push(Line::from(bar(cells, ratio, colour, theme)));
    };
    if let Some(left) = around.lock_in {
        let whole = f64::from(around.prefs.lock_minutes.max(1)) * 60.0;
        let colour = if left.as_secs() < 60 { theme.warn } else { theme.primary };
        countdown("Locks in", Glyph::Timer, clock(left), left.as_secs_f64() / whole, colour);
    }
    if let Some(left) = around.clip_left {
        let whole = f64::from(around.prefs.clip_seconds.max(1));
        countdown("Clipboard clears", Glyph::Clipboard, format!("{left}s"), left as f64 / whole, theme.accent);
    }
    let height = lines.len() as u16;
    if inner.height < height + 12 {
        return inner;
    }
    let rect = Rect { y: inner.bottom() - height, height, ..inner };
    if theme.flat() {
        frame.render_widget(Paragraph::new(lines), rect);
    } else {
        kit::ground(frame, rect, theme.raised);
        kit::edge(frame, rect, theme.primary);
        frame.render_widget(Paragraph::new(lines), Rect { x: rect.x + 2, width: cells, ..rect });
    }
    Rect { height: inner.height - height - 1, ..inner }
}

/// A box to search in, over two rows with the gap under it. Returns where the cursor goes.
fn search_box(frame: &mut Frame, area: Rect, theme: &Theme, input: &Input, active: bool, placeholder: &str) -> Option<Position> {
    let boxed = kit::row(area, 0);
    if theme.flat() {
        let rule = "─".repeat(usize::from(area.width));
        frame.render_widget(Paragraph::new(Span::styled(rule, Style::new().fg(theme.line))), kit::row(area, 1));
    } else {
        kit::ground(frame, boxed, field_ground(theme, theme.bg, active));
        if active {
            kit::edge(frame, boxed, theme.primary);
        }
    }
    let icon = format!("  {} ", theme.g.get(Glyph::Search));
    let lead = width(&icon) as u16;
    let (shown, col) = visible(input, false, usize::from(boxed.width.saturating_sub(lead + 1)));
    let text = if input.is_empty() && !active { Span::styled(fit(placeholder, usize::from(boxed.width.saturating_sub(lead + 1))), theme.faint()) } else { Span::styled(shown, theme.body()) };
    let line = Line::from(vec![Span::styled(icon, if active { theme.brand() } else { theme.faint() }), text]);
    // The edge is already in the first column.
    let mut at = boxed;
    let mut line = line;
    if active && !theme.flat() && at.width > 1 {
        at = Rect { x: at.x + 1, width: at.width - 1, ..at };
        line.spans[0] = Span::styled(format!(" {} ", theme.g.get(Glyph::Search)), theme.brand());
    }
    frame.render_widget(Paragraph::new(line), at);
    active.then(|| Position::new(boxed.x + lead + col, boxed.y))
}

fn draw_list(frame: &mut Frame, area: Rect, ui: &mut VaultUi, theme: &Theme) -> Option<Position> {
    let focused = ui.pane == Pane::List || ui.searching;
    let section = ui.sections.get(ui.section).map(|s| s.label.clone()).unwrap_or_default();
    let shown = ui.rows.len();
    let count = if shown == ui.total || ui.search.is_empty() { shown.to_string() } else { format!("{shown} of {}", ui.total) };
    let mut title = vec![pane_title(theme, section, focused), Span::styled(format!("  {count}"), theme.faint())];
    if !ui.marked.is_empty() {
        title.push(Span::raw("  "));
        title.extend(strong_pill(theme, &format!("{} marked", ui.marked.len()), theme.primary));
    }
    let note = Line::from(Span::styled(format!("by {}", ui.sort.name()), theme.faint()));
    let inner = pane(frame, area, theme, PaneLook { title: Line::from(title), note, shade: theme.bg, focused });
    let [search, list_area] = Layout::vertical([Constraint::Length(2), Constraint::Min(0)]).areas(inner);
    ui.areas.list = list_area;
    let cursor = search_box(frame, search, theme, &ui.search, ui.searching, "Search   tag:work  has:otp  weak  kind:card");

    if ui.rows.is_empty() {
        let (icon, text) = if ui.total == 0 { (Glyph::All, "Nothing here yet") } else { (Glyph::Search, "No matches") };
        empty(frame, list_area, theme, icon, text);
        if ui.total == 0 && list_area.height > 6 {
            let line = kit::row(list_area, (list_area.height / 3 + 4).min(list_area.height - 1));
            hint_bar(frame, line, theme, &[("n", "new item"), (":", "import")], Alignment::Center);
        }
        return cursor;
    }
    // Two columns for the picked row's edge, one at the far side for the scroll bar.
    let cells = usize::from(list_area.width.saturating_sub(4));
    let items: Vec<ListItem> = ui
        .rows
        .iter()
        .map(|row| {
            let colour = theme.label(row.color.as_deref(), &row.kind);
            let badges: Vec<Span> = [
                (row.pinned, Glyph::Pinned, theme.info),
                (row.favourite, Glyph::Favourite, theme.warn),
                (row.has_otp, Glyph::Codes, theme.accent),
                (row.has_passkey, Glyph::Passkey, theme.violet),
                (row.attachments > 0, Glyph::Attachment, theme.mid),
            ]
            .into_iter()
            .filter(|(on, ..)| *on)
            .map(|(_, glyph, colour)| Span::styled(format!(" {}", theme.g.get(glyph)), Style::new().fg(colour)))
            .collect();
            let badge_w: usize = badges.iter().map(Span::width).sum();
            // A marked row wears a tick where its kind's icon was.
            let (icon, icon_style) = if ui.is_marked(&row.id) {
                (theme.g.get(Glyph::Done), theme.brand())
            } else {
                (theme.g.kind(&row.kind), Style::new().fg(colour))
            };
            let lead = width(icon) + 1;
            let mut first = vec![
                Span::styled(format!("{icon} "), icon_style),
                Span::styled(pad(&row.title, cells.saturating_sub(badge_w + lead)), theme.title()),
            ];
            first.extend(badges);
            let mut sub = row.subtitle.clone();
            if let Some(site) = &row.site
                && !sub.contains(site.as_str())
            {
                if !sub.is_empty() {
                    sub.push_str(" · ");
                }
                sub.push_str(site);
            }
            let tags: Vec<String> = row.tags.iter().map(|t| format!("#{t}")).collect();
            let tags = tags.join(" ");
            let room = cells.saturating_sub(lead);
            let sub = fit(&sub, room);
            let left = room.saturating_sub(width(&sub) + 2);
            let mut second = vec![Span::raw(" ".repeat(lead)), Span::styled(sub, theme.faint())];
            if !tags.is_empty() && left > 2 {
                second.push(Span::styled(format!("  {}", fit(&tags, left)), Style::new().fg(theme.mid)));
            }
            ListItem::new(Text::from(vec![Line::from(first), Line::from(second)]))
        })
        .collect();
    let picked = ui.current().map_or(theme.primary, |row| theme.label(row.color.as_deref(), &row.kind));
    let (style, symbol) = if theme.flat() {
        (theme.selected(focused), Span::styled("▌ ", Style::new().fg(theme.primary)))
    } else {
        (Style::new().bg(theme.row(theme.bg, picked, focused)), Span::styled("▎ ", Style::new().fg(if focused { picked } else { theme.low })))
    };
    let list = List::new(items)
        .highlight_style(style)
        .highlight_symbol(symbol)
        .repeat_highlight_symbol(true)
        .highlight_spacing(HighlightSpacing::Always);
    frame.render_stateful_widget(list, list_area, &mut ui.list);
    let first = ui.list.offset();
    for n in first..ui.rows.len() {
        let Some(y) = u16::try_from((n - first) * 2).ok().and_then(|down| list_area.y.checked_add(down)) else {
            break;
        };
        if y >= list_area.bottom() {
            break;
        }
        hit(Rect { y, height: 2.min(list_area.bottom() - y), ..list_area }, Hit::Row(n));
    }
    kit::scrollbar(frame, list_area, theme, first, usize::from(list_area.height / 2), ui.rows.len());
    cursor
}

/// What a pane says when it has nothing in it.
fn empty(frame: &mut Frame, area: Rect, theme: &Theme, icon: Glyph, text: &str) {
    let lines = vec![
        Line::from(Span::styled(theme.g.get(icon), theme.faint())).centered(),
        Line::default(),
        Line::from(Span::styled(text.to_owned(), theme.dim())).centered(),
    ];
    let down = (area.height / 3).min(area.height.saturating_sub(3));
    frame.render_widget(Paragraph::new(lines), Rect { y: area.y + down, height: area.height - down, ..area });
}

fn human_size(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{:.0} KB", bytes as f64 / 1024.0),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
    }
}

fn spaced_code(code: &str) -> String {
    let chars: Vec<char> = code.chars().collect();
    match chars.len() {
        6 => format!("{} {}", chars[..3].iter().collect::<String>(), chars[3..].iter().collect::<String>()),
        8 => format!("{} {}", chars[..4].iter().collect::<String>(), chars[4..].iter().collect::<String>()),
        _ => code.to_owned(),
    }
}

/// A one-time code with the time it has left under it, in big digits if asked and possible, or
/// dots in its place if `hidden`.
fn code_lines<'a>(code: &Code, theme: &Theme, cells: u16, big: bool, look: &vault::CodeLook, hidden: bool) -> Vec<Line<'a>> {
    let written = |code: &str| if look.groups { spaced_code(code) } else { code.to_owned() };
    let period = code.otp.period.unwrap_or(30).max(1);
    let left = code.seconds_left.unwrap_or(0);
    let colour = if left <= 5 { theme.danger } else if left <= 10 { theme.warn } else { theme.primary };
    let next = code
        .next_code
        .as_ref()
        .filter(|_| look.next)
        .map(|next| Span::styled(format!("   next {}", written(next.as_str())), theme.faint()));
    let Some(value) = &code.code else {
        return vec![Line::from(Span::styled("press Enter for the next code", theme.faint()))];
    };
    // A counter-based code has no time to run out. It is used up, and only here.
    let counted = code.otp.kind == "hotp";
    let colour = if counted { theme.primary } else { colour };
    let seconds = Span::styled(if counted { String::new() } else { format!("  {left}s") }, Style::new().fg(if left <= 10 { colour } else { theme.low }));
    if hidden {
        let dots = if look.groups { "••• •••" } else { "••••••" };
        return vec![Line::from(vec![Span::styled(dots, theme.dim()), seconds]), Line::from(bar(cells, f64::from(left) / f64::from(period), colour, theme))];
    }
    let mut out = match kit::big_code(value.as_str(), look.groups, colour, theme).filter(|lines| big && lines[0].width() + 5 <= usize::from(cells)) {
        Some(mut lines) => {
            lines[1].spans.push(seconds);
            if let Some(next) = next.filter(|next| lines[2].width() + next.width() <= usize::from(cells)) {
                lines[2].spans.push(next);
            }
            lines
        }
        None => {
            let mut line = vec![Span::styled(written(value.as_str()), Style::new().fg(colour).add_modifier(Modifier::BOLD)), seconds];
            line.extend(next);
            vec![Line::from(line)]
        }
    };
    out.push(if counted {
        Line::from(Span::styled("used up, shown for a minute", theme.faint()))
    } else {
        Line::from(bar(cells, f64::from(left) / f64::from(period), colour, theme))
    });
    out
}

/// `text` over as many lines of `room` columns as it needs, breaking at spaces if `words`.
fn wrapped(text: &str, room: usize, words: bool) -> Vec<String> {
    let room = room.max(1);
    let mut out = Vec::new();
    for line in text.lines() {
        let mut rest = line;
        while width(rest) > room {
            let mut end = 0;
            for (at, ch) in rest.char_indices() {
                let next = at + ch.len_utf8();
                if width(&rest[..next]) > room && end > 0 {
                    break;
                }
                end = next;
            }
            let cut = rest[..end].rfind(' ').filter(|at| words && *at > 0).map_or(end, |at| at + 1);
            out.push(rest[..cut].to_owned());
            rest = &rest[cut..];
        }
        out.push(rest.to_owned());
    }
    if out.is_empty() {
        out.push(String::new());
    }
    out
}

fn draw_detail(frame: &mut Frame, area: Rect, ui: &mut VaultUi, theme: &Theme) {
    ui.areas.detail = area;
    let focused = ui.pane == Pane::Detail;
    let Some(detail) = &ui.detail else {
        let look = PaneLook { title: Line::default(), note: Line::default(), shade: theme.surface, focused };
        let inner = pane(frame, area, theme, look);
        empty(frame, inner, theme, Glyph::Brand, "Pick an item to see it here");
        return;
    };
    let row = &detail.row;
    let colour = theme.label(row.color.as_deref(), &row.kind);
    let kind = vault::kind_name(&row.kind);
    let icon = theme.g.kind(&row.kind);
    let title = if theme.flat() { Line::from(Span::styled(kind, Style::new().fg(colour))) } else { Line::default() };
    let mut inner = pane(frame, area, theme, PaneLook { title, note: Line::default(), shade: theme.surface, focused });
    kit::glow(frame, area, theme, colour, 7);

    // At the top, and staying there: the kind, the title, and where the item is kept.
    let mut flags = Vec::new();
    for (on, glyph, word, colour) in [
        (row.favourite, Glyph::Favourite, "", theme.warn),
        (row.pinned, Glyph::Pinned, " pinned", theme.info),
        (row.trashed, Glyph::Trash, " in the trash", theme.danger),
    ] {
        if on {
            flags.push(Span::styled(format!("  {}{word}", theme.g.get(glyph)), Style::new().fg(colour)));
        }
    }
    let mut chips = Vec::new();
    if let Some(folder) = row.folder.as_ref().and_then(|id| ui.folders.iter().find(|f| f.id == *id)) {
        chips.extend(soft_pill(theme, &format!("{} {}", theme.g.get(Glyph::Folder), folder.name), theme.mid, theme.surface));
        chips.push(Span::raw(" "));
    }
    for tag in &row.tags {
        chips.extend(soft_pill(theme, &format!("#{tag}"), theme.accent, theme.surface));
        chips.push(Span::raw(" "));
    }
    let tall = !theme.flat() && inner.height >= 16;
    let cells = usize::from(inner.width);
    let mut head: Vec<Line> = Vec::new();
    if tall {
        let mut first = strong_pill(theme, &format!("{icon} {kind}"), colour);
        first.append(&mut flags);
        head.push(Line::from(first));
        head.push(Line::default());
        head.push(Line::from(Span::styled(fit(&row.title, cells), theme.title())));
    } else {
        let flags_w: usize = flags.iter().map(Span::width).sum();
        let mut first = vec![
            Span::styled(format!("{icon} "), Style::new().fg(colour).add_modifier(Modifier::BOLD)),
            Span::styled(fit(&row.title, cells.saturating_sub(flags_w + 3)), theme.title()),
        ];
        first.append(&mut flags);
        head.push(Line::from(first));
    }
    if !chips.is_empty() {
        head.push(Line::from(chips));
    }
    head.push(if theme.flat() { Line::from(Span::styled("─".repeat(cells), Style::new().fg(theme.line))) } else { Line::default() });
    let head_h = (head.len() as u16).min(inner.height);
    frame.render_widget(Paragraph::new(head), Rect { height: head_h, ..inner });
    inner = Rect { y: inner.y + head_h, height: inner.height - head_h, ..inner };

    // On a shade the picked line's band reaches into the room around it, and text lines up
    // with the title; between lines, the mark needs columns of its own.
    let indent = if theme.flat() { "  " } else { "" };
    let label_w = ui
        .lines
        .iter()
        .filter_map(|line| if let DLine::Value { label, .. } = line { Some(width(label) + 2) } else { None })
        .max()
        .unwrap_or(0)
        .clamp(15, 22)
        .min(cells / 2);
    let value_w = cells.saturating_sub(label_w + indent.len());
    let labelled = |label: &str, style: Style| Span::styled(format!("{indent}{}", pad(&fit(label, label_w.saturating_sub(1)), label_w)), style);
    let mut lines: Vec<Line> = Vec::new();
    let mut starts = Vec::new();
    for (n, line) in ui.lines.iter().enumerate() {
        starts.push(lines.len());
        let picked = focused && n == ui.line;
        let label_style = if picked { theme.body() } else { theme.dim() };
        match line {
            DLine::Heading(title) => {
                lines.push(Line::default());
                lines.push(Line::from(Span::styled(title.to_uppercase(), theme.heading())));
            }
            DLine::Value { label, text, secret, has_value } => {
                let revealed = secret.as_ref().and_then(|s| ui.revealed_text(s));
                let mut head = Some(labelled(label, label_style));
                if secret.is_some() && revealed.is_none() && *has_value {
                    lines.push(Line::from(vec![labelled(label, label_style), Span::styled(MASK, theme.faint())]));
                    continue;
                }
                let value = revealed.or(text.as_deref().filter(|_| secret.is_none())).unwrap_or_default();
                for part in wrapped(value, value_w, revealed.is_none()) {
                    let mut spans = vec![head.take().unwrap_or_else(|| labelled("", label_style))];
                    if revealed.is_some() {
                        spans.extend(coloured_value(&part, theme).spans);
                    } else {
                        spans.push(Span::styled(part, theme.body()));
                    }
                    lines.push(Line::from(spans));
                }
            }
            DLine::Code => match &ui.code {
                Some(code) => {
                    let big = !theme.flat() && inner.height >= 14;
                    for (k, mut line) in code_lines(code, theme, (value_w as u16).min(42), big, &ui.code_look, false).into_iter().enumerate() {
                        line.spans.insert(0, labelled(if k == 0 { "One-time code" } else { "" }, label_style));
                        lines.push(line);
                    }
                }
                None => lines.push(Line::from(vec![labelled("One-time code", label_style), Span::styled("…", theme.faint())])),
            },
            DLine::Link(id) => {
                let (title, kind) = ui.titles.get(id).cloned().unwrap_or_default();
                lines.push(Line::from(vec![
                    Span::styled(format!("{indent}{} ", theme.g.kind(&kind)), Style::new().fg(theme.label(None, &kind))),
                    Span::styled(fit(&title, cells.saturating_sub(4)), theme.body()),
                ]));
            }
            DLine::File(file) => lines.push(Line::from(vec![
                Span::styled(format!("{indent}{} ", theme.g.get(Glyph::Attachment)), Style::new().fg(theme.accent)),
                Span::styled(file.name.clone(), theme.body()),
                Span::styled(format!("  {}", human_size(file.size)), theme.faint()),
            ])),
            DLine::Past { index, field, at_ms } => {
                let head = labelled(&format!("{field} {}", date_text(*at_ms)), label_style);
                let mut spans = vec![head];
                match ui.revealed_text(&Secret::History(*index)) {
                    Some(shown) => spans.extend(coloured_value(shown, theme).spans),
                    None => spans.push(Span::styled(MASK, theme.faint())),
                }
                lines.push(Line::from(spans));
            }
        }
    }
    lines.push(Line::default());
    lines.push(Line::from(Span::styled(
        format!("{indent}Made {} · changed {}", date_text(detail.created_ms), date_text(row.modified_ms)),
        theme.faint(),
    )));

    // Keep the picked line in sight.
    let height = usize::from(inner.height);
    let total = lines.len();
    let end_of = |n: usize| starts.get(n + 1).copied().unwrap_or(total.saturating_sub(2)).max(starts[n] + 1);
    let picked_end = if ui.line < starts.len() { end_of(ui.line) } else { 0 };
    let picked_start = starts.get(ui.line).copied().unwrap_or(0);
    let scroll = (picked_end + 1).saturating_sub(height).min(picked_start).min(total.saturating_sub(height));
    let place = |from: usize, to: usize| -> Rect {
        let top = from.max(scroll) - scroll;
        let bottom = to.saturating_sub(scroll).min(height).max(top);
        Rect { y: inner.y + top.min(height) as u16, height: bottom.saturating_sub(top) as u16, ..inner }
    };
    let mut note: Option<(Rect, Vec<(&str, &str)>)> = None;
    for (n, start) in starts.iter().enumerate() {
        let rect = place(*start, end_of(n));
        if !ui.lines[n].selectable() || rect.height == 0 {
            continue;
        }
        hit(rect, Hit::Line(n));
        if !focused || n != ui.line {
            continue;
        }
        let wide = if theme.flat() { rect } else { Rect { x: rect.x - 1, width: rect.width + 2, ..rect } };
        band(frame, wide, theme, colour, true);
        let keys = match &ui.lines[n] {
            DLine::Value { secret: Some(secret), has_value: true, .. } => vec![("r", if ui.revealed_text(secret).is_some() { "hide" } else { "show" }), ("y", "copy")],
            DLine::Value { text: Some(text), .. } if !text.is_empty() => vec![("y", "copy")],
            DLine::Code => vec![("y", "copy")],
            DLine::Link(_) => vec![("Enter", "open"), ("x", "unlink")],
            DLine::File(_) => vec![("o", "save"), ("x", "remove")],
            DLine::Past { index, .. } => vec![("r", if ui.revealed_text(&Secret::History(*index)).is_some() { "hide" } else { "show" }), ("y", "copy")],
            _ => Vec::new(),
        };
        // Only beside the line, never over it.
        let used = lines[*start].width() as u16 + 2;
        if *start >= scroll && used < rect.width {
            note = Some((Rect { x: rect.x + used, width: rect.width - used, height: 1, ..rect }, keys));
        }
    }
    frame.render_widget(Paragraph::new(lines).scroll((scroll as u16, 0)), inner);
    if let Some((at, keys)) = note {
        hint_bar(frame, at, theme, &keys, Alignment::Right);
    }
    if !theme.flat() {
        kit::scrollbar(frame, Rect { width: inner.width + 2, ..inner }, theme, scroll, height, total);
    }
}

fn draw_codes(frame: &mut Frame, area: Rect, ui: &mut VaultUi, theme: &Theme) -> Option<Position> {
    let title = Line::from(vec![pane_title(theme, "One-time codes", true), Span::styled(format!("  {}", ui.codes.len()), theme.faint())]);
    let inner = pane(frame, area, theme, PaneLook { title, note: Line::default(), shade: theme.bg, focused: true });
    let [filter, grid] = Layout::vertical([Constraint::Length(2), Constraint::Min(0)]).areas(inner);
    let cursor = search_box(frame, filter, theme, &ui.code_filter, ui.filtering_codes, "Filter by name");
    ui.areas.codes = grid;
    if ui.codes.is_empty() {
        let text = if ui.code_filter.is_empty() { "No one-time codes yet" } else { "No matches" };
        empty(frame, grid, theme, Glyph::Codes, text);
        if ui.code_filter.is_empty() {
            let line = kit::row(grid, grid.height / 3 + 3);
            frame.render_widget(Paragraph::new(Line::from(Span::styled("Edit a login and paste its otpauth:// link or seed", theme.faint())).centered()), line);
        }
        return cursor;
    }
    let gap = gutter(theme);
    let cols = ((grid.width + gap) / (34 + gap)).max(1);
    ui.areas.code_cols = cols;
    let card_w = (grid.width.saturating_sub(gap * (cols - 1))) / cols;
    let rows = ui.codes.len().div_ceil(usize::from(cols));
    // Big digits while a few rows of them fit, small cards when there are many codes.
    let big = !theme.flat() && !theme.colourless() && (rows * 9 <= usize::from(grid.height) + 1 || grid.height >= 26);
    let (card_h, step) = if theme.flat() { (5, 5) } else if big { (8, 9) } else { (4, 5) };
    let rows_fit = ((grid.height + (step - card_h)) / step).max(1);
    let row_of = (ui.code_at / usize::from(cols)) as u16;
    let first_row = row_of.saturating_sub(rows_fit - 1);
    for (n, code) in ui.codes.iter().enumerate() {
        let (r, c) = ((n / usize::from(cols)) as u16, (n % usize::from(cols)) as u16);
        if r < first_row || r >= first_row + rows_fit {
            continue;
        }
        let rect = Rect { x: grid.x + c * (card_w + gap), y: grid.y + (r - first_row) * step, width: card_w, height: card_h }.intersection(grid);
        let picked = n == ui.code_at;
        hit(rect, Hit::Code(n));
        let mut name = Line::from(vec![
            Span::styled(format!("{} ", theme.g.get(Glyph::Codes)), Style::new().fg(if picked { theme.primary } else { theme.low })),
            Span::styled(fit(&code.title, usize::from(card_w.saturating_sub(16))), theme.title()),
        ]);
        let body = if theme.flat() {
            let block = Block::bordered()
                .border_type(if picked { BorderType::Thick } else { BorderType::Rounded })
                .border_style(theme.border(picked))
                .title(Line::from([vec![Span::raw(" ")], std::mem::take(&mut name.spans), vec![Span::raw(" ")]].concat()));
            let body = block.inner(rect).inner(Margin::new(1, 0));
            frame.render_widget(block, rect);
            body
        } else {
            kit::ground(frame, rect, theme.surface);
            if picked {
                // Quieter than a row's band, over so much more.
                let shade = if theme.truecolor { theme.tint(theme.surface, theme.primary, 0.14) } else { theme.select };
                kit::ground(frame, rect, shade);
                kit::edge(frame, rect, theme.primary);
            }
            let body = rect.inner(Margin::new(2, u16::from(big)));
            frame.render_widget(Paragraph::new(name), kit::row(body, 0));
            Rect { y: body.y + 1.min(body.height), height: body.height.saturating_sub(1), ..body }
        };
        let who = [code.otp.account.as_str(), code.site.as_deref().unwrap_or("")]
            .iter()
            .filter(|s| !s.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join(" · ");
        let mut lines = code_lines(code, theme, body.width, big, &ui.code_look, ui.code_is_hidden(&code.id));
        // A code that is not digits stands in the middle of where they would be.
        while big && lines.len() < 4 {
            let at = if lines.len() == 2 { 0 } else { 2.min(lines.len()) };
            lines.insert(at, Line::default());
        }
        lines.push(Line::from(Span::styled(fit(&who, usize::from(body.width)), theme.faint())));
        frame.render_widget(Paragraph::new(lines), body);
        if picked && !theme.flat() {
            let head = Rect { y: body.y.saturating_sub(1), height: 1, ..body };
            hint_bar(frame, Rect { x: head.right().saturating_sub(8), width: 8.min(head.width), ..head }, theme, &[("Enter", "copy")], Alignment::Right);
        }
    }
    kit::scrollbar(frame, Rect { width: grid.width + gap.min(1), ..grid }, theme, usize::from(first_row), usize::from(rows_fit), rows);
    cursor
}

fn coloured_value<'a>(value: &str, theme: &Theme) -> Line<'a> {
    let spans: Vec<Span> = value
        .chars()
        .map(|ch| {
            let colour = if theme.colourless() {
                Color::Reset
            } else if ch.is_ascii_digit() {
                // None of the sixteen colours' blues can be relied on over a selected row.
                if theme.flat() { theme.text } else { theme.info }
            } else if ch.is_alphabetic() {
                theme.text
            } else if ch == ' ' || ch == '-' {
                theme.low
            } else {
                theme.warn
            };
            Span::styled(ch.to_string(), Style::new().fg(colour).add_modifier(Modifier::BOLD))
        })
        .collect();
    Line::from(spans)
}

fn draw_generator(frame: &mut Frame, area: Rect, ui: &mut VaultUi, theme: &Theme, show_bits: bool) {
    let [left, right] = Layout::horizontal([Constraint::Length(38), Constraint::Min(30)]).spacing(gutter(theme)).areas(area);
    let generator = &ui.generator;
    let look = PaneLook { title: Line::from(pane_title(theme, "Options", true)), note: Line::default(), shade: theme.surface, focused: true };
    let inner = pane(frame, left, theme, look);
    let knobs = generator.knobs();
    for (n, knob) in knobs.iter().enumerate() {
        let line = kit::row(inner, n as u16);
        if line.height == 0 {
            break;
        }
        let (label, value) = generator.describe(*knob);
        let picked = n == generator.at;
        let under = if picked { theme.row(theme.surface, theme.primary, true) } else { theme.surface };
        if picked {
            let wide = if theme.flat() { line } else { Rect { x: line.x - 1, width: line.width + 2, ..line } };
            band(frame, wide, theme, theme.primary, true);
        }
        let toggle = matches!(knob, Knob::Lower | Knob::Upper | Knob::Digits | Knob::Symbols | Knob::Ambiguous | Knob::Capitalise | Knob::WordDigit);
        let mut shown = Vec::new();
        if toggle {
            shown = kit::switch(theme, value == "on", under);
        } else {
            let (open, close) = if picked { ("‹ ", " ›") } else { ("  ", "  ") };
            if let Some((now, least, most)) = generator.range(*knob) {
                let ratio = f64::from(now - least) / f64::from((most - least).max(1));
                shown.extend(bar(12, ratio, if picked { theme.primary } else { theme.mid }, theme));
                shown.push(Span::raw(" "));
            }
            let value = fit(&value, usize::from(line.width).saturating_sub(width(label) + 6));
            shown.push(Span::styled(open, theme.faint()));
            shown.push(Span::styled(value, if picked { theme.title() } else { theme.body() }));
            shown.push(Span::styled(close, theme.faint()));
        }
        let shown_w: usize = shown.iter().map(Span::width).sum();
        let mut spans = vec![Span::styled(
            format!(" {}", pad(label, usize::from(line.width).saturating_sub(shown_w + 1))),
            if picked { theme.body() } else { theme.dim() },
        )];
        spans.append(&mut shown);
        frame.render_widget(Paragraph::new(Line::from(spans)), line);
        hit(line, Hit::Knob(n));
    }

    let look = PaneLook { title: Line::from(pane_title(theme, generator.mode.name(), theme.flat())), note: Line::default(), shade: theme.bg, focused: false };
    let inner = pane(frame, right, theme, look);
    // What was made, on a card of its own.
    let cells = usize::from(inner.width.saturating_sub(6).max(1));
    let parts = wrapped(generator.value.as_str(), cells, false);
    let card_h = (parts.len() as u16 + 4).min(inner.height);
    let card = Rect { height: card_h, ..inner };
    if !theme.flat() {
        kit::ground(frame, card, theme.surface);
        kit::glow(frame, card, theme, generator.strength.as_ref().map_or(theme.primary, |s| theme.score(s.score)), card_h);
    }
    let value: Vec<Line> = parts.iter().map(|part| coloured_value(part, theme).centered()).collect();
    frame.render_widget(Paragraph::new(value), card.inner(Margin::new(3.min(card.width / 2), 2.min(card.height / 2))));
    let rest = Rect { y: card.bottom(), height: inner.bottom() - card.bottom(), ..inner };

    let bits = generator.bits;
    let bits_colour = if bits < 50.0 { theme.danger } else if bits < 80.0 { theme.warn } else { theme.primary };
    let mut lines = vec![Line::default()];
    let fact = |label: &str, label_w: u16, mut value: Vec<Span<'static>>| {
        let mut spans = vec![Span::styled(pad(label, usize::from(label_w)), theme.dim())];
        spans.append(&mut value);
        Line::from(spans)
    };
    // The short labels only keep to the long ones' column where there is room.
    let label_w = if inner.width >= 52 { 22 } else { 12 };
    let bar_w = inner.width.saturating_sub(label_w + 11).min(40);
    if show_bits {
        let mut entropy = bar(bar_w, bits / 128.0, bits_colour, theme);
        entropy.push(Span::styled(format!("  {bits:.0} bits"), theme.title()));
        lines.push(fact("Randomness", label_w, entropy));
    }
    if let Some(strength) = &generator.strength {
        let mut spans = if inner.width >= label_w + 28 { meter(strength.score, theme) } else { Vec::new() };
        if !spans.is_empty() {
            spans.push(Span::raw("  "));
        }
        spans.push(Span::styled(score_word(strength.score), Style::new().fg(theme.score(strength.score))));
        lines.push(fact("Strength", label_w, spans));
        lines.push(Line::default());
        lines.push(fact("Offline, slow hash", 22, vec![Span::styled(strength.crack_slow_hash.clone(), theme.body())]));
        lines.push(fact("Offline, fast hash", 22, vec![Span::styled(strength.crack_fast_hash.clone(), theme.body())]));
        if let Some(warning) = &strength.warning {
            lines.push(Line::default());
            lines.push(Line::from(Span::styled(format!("{} {warning}", theme.g.get(Glyph::Warning)), Style::new().fg(theme.warn))));
        }
    }
    let used = lines.len() as u16;
    frame.render_widget(Paragraph::new(lines), rest);
    hint_bar(frame, kit::row(rest, used + 1), theme, if generator.knob() == Knob::Pattern { &[("Enter", "edit the pattern"), ("g", "make another"), ("c", "copy")] } else { &[("Enter", "make another"), ("c", "copy"), ("⇧←→", "faster")] }, Alignment::Left);
}

/// The score, on a card of its own.
fn draw_score(frame: &mut Frame, top: Rect, score: u8, theme: &Theme) {
    let colour = match score {
        0..50 => theme.danger,
        50..80 => theme.warn,
        _ => theme.primary,
    };
    let verdict = match score {
        0..50 => "Your vault needs work",
        50..80 => "Your vault could be better",
        90.. => "Your vault is in great shape",
        _ => "Your vault is in good shape",
    };
    let mut inner = if theme.flat() {
        pane(frame, top, theme, PaneLook { title: Line::from(pane_title(theme, "Health", true)), note: Line::default(), shade: theme.bg, focused: false })
    } else {
        kit::ground(frame, top, theme.surface);
        kit::glow(frame, top, theme, colour, 5);
        top.inner(Margin::new(2, 1))
    };
    let big = kit::big_number(&score.to_string(), colour, theme).filter(|_| inner.width >= 60);
    let mut first = vec![Span::styled(verdict, theme.title())];
    if let Some(number) = big {
        let w = number[0].width() as u16;
        frame.render_widget(Paragraph::new(number), Rect { width: w, ..inner });
        inner = Rect { x: inner.x + w + 3, width: inner.width - w - 3, ..inner };
        first.splice(0..0, [Span::styled("/ 100   ", theme.faint())]);
    } else {
        first.splice(0..0, [Span::styled(score.to_string(), Style::new().fg(colour).add_modifier(Modifier::BOLD)), Span::styled(" / 100  ", theme.faint())]);
    }
    let lines = vec![
        Line::from(first),
        Line::from(bar(inner.width, f64::from(score) / 100.0, colour, theme)),
        Line::from(Span::styled("Checked on this device. Nothing is sent anywhere.", theme.faint())),
    ];
    frame.render_widget(Paragraph::new(lines), inner);
}

fn draw_health(frame: &mut Frame, area: Rect, ui: &mut VaultUi, theme: &Theme, show_score: bool) {
    ui.areas.health = area;
    let Some(health) = &ui.health else {
        empty(frame, area, theme, Glyph::Tab(3), "Checking…");
        return;
    };
    let mut rest = area;
    if show_score {
        let gap = gutter(theme).min(1);
        let [top, below] = Layout::vertical([Constraint::Length(5), Constraint::Min(0)]).spacing(gap).areas(area);
        draw_score(frame, top, health.score, theme);
        rest = below;
    }

    let [groups, entries] = Layout::horizontal([Constraint::Length(34), Constraint::Min(20)]).spacing(gutter(theme)).areas(rest);
    let look = PaneLook { title: Line::from(pane_title(theme, "Findings", true)), note: Line::default(), shade: theme.surface, focused: true };
    let inner = pane(frame, groups, theme, look);
    let shown = ui.health_shown();
    for (down, n) in shown.iter().copied().enumerate() {
        let label = HEALTH_GROUPS[n].0;
        let line = kit::row(inner, down as u16);
        if line.height == 0 {
            break;
        }
        let count = ui.health_ids(n).len();
        let picked = n == ui.health_group;
        let ignored = n == vault::IGNORED_GROUP;
        let badge_colour = if ignored { theme.mid } else if count == 0 { theme.ok } else if n <= 1 { theme.danger } else { theme.warn };
        let badge = if count == 0 && !ignored { theme.g.get(Glyph::Done).to_owned() } else { count.to_string() };
        if picked {
            let wide = if theme.flat() { line } else { Rect { x: line.x - 1, width: line.width + 2, ..line } };
            band(frame, wide, theme, badge_colour, true);
        }
        let room = usize::from(line.width).saturating_sub(width(&badge) + 2);
        let text = Line::from(vec![
            Span::styled(format!(" {}", pad(label, room)), if picked { theme.title() } else if ignored || count == 0 { theme.dim() } else { theme.body() }),
            Span::styled(badge, Style::new().fg(badge_colour).add_modifier(Modifier::BOLD)),
        ]);
        frame.render_widget(Paragraph::new(text), line);
        hit(line, Hit::HealthGroup(n));
    }

    let rows = ui.health_lines(ui.health_group);
    let title = HEALTH_GROUPS.get(ui.health_group).filter(|_| !shown.is_empty()).map_or("", |g| g.0);
    let look = PaneLook { title: Line::from(pane_title(theme, title, false)), note: Line::default(), shade: theme.surface, focused: false };
    let inner = pane(frame, entries, theme, look);
    if rows.is_empty() {
        let text = if shown.is_empty() { "Settings has every kind of problem turned off" } else { "Nothing to fix here" };
        empty(frame, inner, theme, Glyph::Done, text);
        return;
    }
    // Each line with the item number it stands for, so the cursor and clicks skip headings.
    let mut numbered = Vec::with_capacity(rows.len());
    let mut item = 0;
    for row in &rows {
        match row {
            vault::HealthLine::Heading(_) => numbered.push(None),
            vault::HealthLine::Item { .. } => {
                numbered.push(Some(item));
                item += 1;
            }
        }
    }
    let picked_line = numbered.iter().position(|n| *n == Some(ui.health_at)).unwrap_or(0);
    let fits = usize::from(inner.height);
    let skip = picked_line.saturating_sub(fits.saturating_sub(1));
    let keys: &[(&str, &str)] = if ui.health_group == vault::IGNORED_GROUP { &[("i", "count again")] } else if ui.health_group == vault::DUPLICATES_GROUP {
        &[("Enter", "open"), ("m", "merge"), ("i", "ignore")]
    } else {
        &[("Enter", "open"), ("i", "ignore")]
    };
    for (down, (row, n)) in rows.iter().zip(&numbered).skip(skip).take(fits).enumerate() {
        let line = kit::row(inner, down as u16);
        let (id, check) = match row {
            vault::HealthLine::Heading(text) => {
                frame.render_widget(Paragraph::new(Span::styled(text.clone(), theme.heading())), line);
                continue;
            }
            vault::HealthLine::Item { id, check } => (id, check),
        };
        let (title, kind) = ui.titles.get(id).cloned().unwrap_or_else(|| ("A deleted item".into(), String::new()));
        let picked = *n == Some(ui.health_at);
        let colour = theme.label(None, &kind);
        if picked {
            let wide = if theme.flat() { line } else { Rect { x: line.x - 1, width: line.width + 2, ..line } };
            band(frame, wide, theme, colour, true);
        }
        let mut spans = vec![
            Span::styled(format!(" {} ", theme.g.kind(&kind)), Style::new().fg(colour)),
            Span::styled(fit(&title, usize::from(line.width).saturating_sub(4)), if picked { theme.title() } else { theme.body() }),
        ];
        if let Some(check) = check {
            spans.push(Span::styled(format!("  {}", vault::check_label(check)), theme.faint()));
        }
        let text = Line::from(spans);
        let used = text.width() as u16 + 2;
        frame.render_widget(Paragraph::new(text), line);
        if let Some(n) = n {
            hit(line, Hit::HealthEntry(*n));
        }
        if picked && used < line.width {
            hint_bar(frame, Rect { x: line.x + used, width: line.width - used, ..line }, theme, keys, Alignment::Right);
        }
    }
    if !theme.flat() {
        kit::scrollbar(frame, Rect { width: inner.width + 2, ..inner }, theme, skip, fits, rows.len());
    }
}

/// What a setting is set to now, as the list shows it.
fn setting_value(setting: Setting, ui: &VaultUi, theme: &Theme, prefs: &crate::store::Prefs) -> (String, Option<bool>) {
    let info = ui.info.as_ref();
    match setting {
        Setting::Theme => (theme.label.to_owned(), None),
        Setting::Icons => (String::new(), Some(theme.g.nerd)),
        Setting::Motion => (String::new(), Some(prefs.motion)),
        Setting::LockAfter => (settings::minutes(prefs.lock_minutes), None),
        Setting::ClipSeconds => (settings::seconds(prefs.clip_seconds), None),
        Setting::RevealSeconds => (settings::reveal(prefs.reveal_seconds), None),
        Setting::Shelf => (if ui.shelf_open { "open" } else { "closed" }.to_owned(), Some(ui.shelf_open)),
        Setting::VaultName => (ui.engine.name.clone(), None),
        Setting::TrashDays => (
            info.map_or_else(String::new, |i| if i.trash_days == 0 { "never".to_owned() } else { format!("{} days", i.trash_days) }),
            None,
        ),
        Setting::HistoryLimit => (
            info.map_or_else(String::new, |i| if i.history_limit == 0 { "all".to_owned() } else { i.history_limit.to_string() }),
            None,
        ),
        Setting::SyncSettings => (String::new(), Some(prefs.sync_settings)),
        Setting::CodeSort => (if prefs.code_sort == "name" { "by name" } else { "as in the vault" }.to_owned(), None),
        Setting::GenMode => {
            let known = settings::GEN_MODES.iter().find(|(mode, _)| *mode == prefs.gen_mode);
            (known.map_or_else(|| format!("{}, set in the app", prefs.gen_mode), |(_, name)| (*name).to_owned()), None)
        }
        Setting::GenLength => (prefs.gen_length.to_string(), None),
        Setting::GenWords => (prefs.gen_words.to_string(), None),
        Setting::HealthChecks => {
            let all = HEALTH_GROUPS.iter().filter(|(_, _, check)| !check.is_empty());
            let listed = all.clone().filter(|(_, _, check)| !prefs.health_hidden.iter().any(|hidden| hidden == check)).count();
            (format!("{listed} of {}", all.count()), None)
        }
        Setting::Nested if ui.engine.nested_in().is_some() => ("go back".to_owned(), None),
        Setting::Nested if ui.engine.app_folder().is_none() => ("app vault only".to_owned(), None),
        Setting::Panic if ui.engine.app_folder().is_none() => ("app vault only".to_owned(), None),
        Setting::IntoApp if ui.engine.app_folder().is_some() => ("already there".to_owned(), None),
        _ => (String::new(), setting.synced_toggle().and_then(|key| prefs.synced(key).as_bool())),
    }
}

fn draw_settings(frame: &mut Frame, area: Rect, ui: &mut VaultUi, theme: &Theme, prefs: &crate::store::Prefs) {
    ui.areas.settings = area;
    let list = settings::all();
    let at = ui.settings_at.min(list.len() - 1);
    let wide = area.width >= 96;
    let (left, right) = if wide {
        let [l, r] = Layout::horizontal([Constraint::Length((area.width * 11 / 20).min(66)), Constraint::Min(30)]).spacing(gutter(theme)).areas(area);
        (l, Some(r))
    } else {
        (area, None)
    };
    let look = PaneLook { title: Line::from(pane_title(theme, "Settings", true)), note: Line::default(), shade: theme.bg, focused: true };
    let inner = pane(frame, left, theme, look);
    // Without room for the side panel, the picked setting's words go along the bottom.
    let (list_area, about_area) = if wide || inner.height < 12 {
        (inner, None)
    } else {
        let [l, a] = Layout::vertical([Constraint::Min(0), Constraint::Length(4)]).spacing(1).areas(inner);
        (l, Some(a))
    };

    // Every line: a heading, a gap, or a setting.
    enum Row {
        Gap,
        Heading(&'static str),
        Setting(usize),
    }
    let mut lines = Vec::new();
    for n in 0..list.len() {
        if let Some(heading) = settings::heading_before(n) {
            if n > 0 {
                lines.push(Row::Gap);
            }
            lines.push(Row::Heading(heading));
        }
        lines.push(Row::Setting(n));
    }
    let picked_line = lines.iter().position(|row| matches!(row, Row::Setting(n) if *n == at)).unwrap_or(0);
    let height = usize::from(list_area.height);
    // Keep the group's heading in sight above the picked line when there is room.
    let first = (picked_line + 3).saturating_sub(height).min(lines.len().saturating_sub(height));
    for (down, row) in lines.iter().skip(first).take(height).enumerate() {
        let line = kit::row(list_area, down as u16);
        let n = match row {
            Row::Gap => continue,
            Row::Heading(text) => {
                frame.render_widget(Paragraph::new(Span::styled(text.to_uppercase(), theme.heading())), line);
                continue;
            }
            Row::Setting(n) => *n,
        };
        let setting = list[n];
        let picked = n == at;
        let under = if picked { theme.row(theme.bg, theme.primary, true) } else { theme.bg };
        if picked {
            band(frame, Rect { width: line.width.saturating_sub(2), ..line }, theme, theme.primary, true);
        }
        let (value, flag) = setting_value(setting, ui, theme, prefs);
        let mut shown: Vec<Span> = match (setting.look(), flag) {
            (Look::Toggle, flag) => kit::switch(theme, flag == Some(true), under),
            (Look::Steps, _) if picked => vec![Span::styled("‹ ", theme.faint()), Span::styled(value, theme.title()), Span::styled(" ›", theme.faint())],
            (Look::Steps, _) => vec![Span::styled(format!("{value}  "), theme.body())],
            (Look::Action, _) => vec![Span::styled(fit(&value, 28), theme.dim()), Span::styled("  ›", if picked { theme.brand() } else { theme.faint() })],
        };
        let shown_w: usize = shown.iter().map(Span::width).sum();
        let room = usize::from(line.width).saturating_sub(shown_w + 5);
        let mut spans = vec![Span::styled(format!("  {}", pad(setting.label(), room)), if picked { theme.title() } else { theme.dim() })];
        if picked {
            // The edge is already in the first column.
            spans = vec![Span::styled(format!(" {}", pad(setting.label(), room)), theme.title())];
        }
        spans.append(&mut shown);
        let text_at = if picked { Rect { x: line.x + 1, width: line.width - 1, ..line } } else { line };
        frame.render_widget(Paragraph::new(Line::from(spans)), text_at);
        hit(line, Hit::Setting(n));
    }
    kit::scrollbar(frame, list_area, theme, first, height, lines.len());

    let setting = list[at];
    let app_timer = matches!(setting, Setting::LockAfter | Setting::ClipSeconds | Setting::RevealSeconds) && ui.engine.app_folder().is_some();
    let app_note = "This vault is the WM Pass app's, so the app's own timer is taken each time it opens.";
    let keys: Vec<(&str, &str)> = match setting {
        Setting::Theme => vec![("←→", "change"), ("Enter", "see them all")],
        Setting::CodeSort | Setting::GenMode => vec![("←→", "change")],
        _ => match setting.look() {
            Look::Toggle => vec![("Enter", "turn on or off")],
            Look::Steps => vec![("←→", "change"), ("Enter", "type a value")],
            Look::Action => vec![("Enter", "open")],
        },
    };
    match (right, about_area) {
        (Some(right), _) => {
            let look = PaneLook { title: Line::from(pane_title(theme, setting.label(), false)), note: Line::default(), shade: theme.surface, focused: false };
            let inner = pane(frame, right, theme, look);
            let cells = usize::from(inner.width);
            let mut text: Vec<Line> = wrapped(setting.about(), cells, true).into_iter().map(|l| Line::from(Span::styled(l, theme.body()))).collect();
            if app_timer {
                text.push(Line::default());
                text.extend(wrapped(app_note, cells, true).into_iter().map(|l| Line::from(Span::styled(l, Style::new().fg(theme.warn)))));
            }
            let used = text.len() as u16;
            frame.render_widget(Paragraph::new(text), inner);
            hint_bar(frame, kit::row(inner, used + 1), theme, &keys, Alignment::Left);
            // The vault itself, at the foot.
            let mut foot = vec![Line::from(Span::styled("THIS VAULT", theme.heading()))];
            let mut fact = |label: &str, value: String| {
                for (n, part) in wrapped(&value, cells.saturating_sub(8), false).into_iter().enumerate() {
                    foot.push(Line::from(vec![Span::styled(pad(if n == 0 { label } else { "" }, 8), theme.dim()), Span::styled(part, theme.body())]));
                }
            };
            fact("Name", whereabouts(ui));
            fact("Items", ui.info.as_ref().map_or(ui.total, |i| i.entries).to_string());
            fact("File", ui.engine.path().display().to_string());
            fact("App", format!("WM Pass {}", env!("CARGO_PKG_VERSION")));
            if ui.engine.read_only {
                foot.push(Line::from(Span::styled("Read-only: changes to the vault are turned off", Style::new().fg(theme.warn))));
            }
            let foot_h = foot.len() as u16;
            if inner.height > foot_h + used + 3 {
                frame.render_widget(Paragraph::new(foot), Rect { y: inner.bottom() - foot_h, height: foot_h, ..inner });
            }
        }
        (None, Some(about_area)) => {
            let text = if app_timer { format!("{} {app_note}", setting.about()) } else { setting.about().to_owned() };
            frame.render_widget(Paragraph::new(text).style(theme.dim()).wrap(Wrap { trim: true }), Rect { height: about_area.height.saturating_sub(1), ..about_area });
            hint_bar(frame, Rect { y: about_area.bottom() - 1, height: 1, ..about_area }, theme, &keys, Alignment::Left);
        }
        (None, None) => {}
    }
}

/// A popup's card in the middle of `area`; answers the room inside. The height is that of a box
/// with lines around it, and a card without them takes the little more it needs.
fn popup(frame: &mut Frame, area: Rect, width: u16, height: u16, theme: &Theme, title: &str, colour: Color) -> Rect {
    let extra = kit::card_extra(theme);
    let rect = centered(area, width.saturating_add(extra), height.saturating_add(extra));
    let inner = kit::card(frame, rect, theme, title, colour);
    CARD.set(rect);
    hit(rect, Hit::Cover);
    inner
}

/// The places in `label` of what was typed to find it.
fn found_at(label: &str, typed: &str) -> Vec<usize> {
    let label: Vec<char> = label.to_lowercase().chars().collect();
    let typed: Vec<char> = typed.to_lowercase().chars().collect();
    if typed.is_empty() {
        return Vec::new();
    }
    if let Some(at) = label.windows(typed.len()).position(|part| part == typed) {
        return (at..at + typed.len()).collect();
    }
    let mut from = 0;
    let mut out = Vec::new();
    for ch in typed {
        let Some(at) = label[from..].iter().position(|c| *c == ch) else { return Vec::new() };
        out.push(from + at);
        from += at + 1;
    }
    out
}

fn draw_palette(frame: &mut Frame, area: Rect, theme: &Theme, input: &Input, at: usize) {
    let found = palette_matches(input.text());
    let height = (found.len() as u16 + 6).clamp(8, 24).min(area.height.saturating_sub(4));
    let inner = popup(frame, area, 64, height, theme, "Commands", theme.primary);
    let [boxed, _, rows, _, foot] =
        Layout::vertical([Constraint::Length(1), Constraint::Length(1), Constraint::Min(0), Constraint::Length(1), Constraint::Length(1)]).areas(inner);
    kit::ground(frame, boxed, field_ground(theme, theme.raised, true));
    let (shown, col) = visible(input, false, usize::from(boxed.width.saturating_sub(4)));
    let text = if input.is_empty() { Span::styled("Type what you want to do", theme.faint()) } else { Span::styled(shown, theme.body()) };
    frame.render_widget(Paragraph::new(Line::from(vec![Span::styled(" › ", theme.brand()), text])), boxed);
    frame.set_cursor_position(Position::new(boxed.x + 3 + col, boxed.y));
    if found.is_empty() {
        frame.render_widget(Paragraph::new(Span::styled(" Nothing by that name", theme.dim())), rows);
    }
    let fits = usize::from(rows.height);
    let skip = at.saturating_sub(fits.saturating_sub(1));
    for (n, (_, label, key)) in found.iter().enumerate().skip(skip).take(fits) {
        let line = Rect { width: rows.width.saturating_sub(2), ..kit::row(rows, (n - skip) as u16) };
        if n == at {
            band(frame, line, theme, theme.primary, true);
        }
        let hits = found_at(label, input.text());
        let mut spans: Vec<Span> = label
            .chars()
            .enumerate()
            .map(|(n, ch)| Span::styled(ch.to_string(), if hits.contains(&n) { theme.brand().add_modifier(Modifier::UNDERLINED) } else { theme.body() }))
            .collect();
        let gap = usize::from(line.width).saturating_sub(width(label) + width(key) + 4);
        spans.push(Span::raw(" ".repeat(gap)));
        spans.push(Span::styled(*key, theme.dim().add_modifier(Modifier::BOLD)));
        frame.render_widget(Paragraph::new(Line::from(spans)), Rect { x: line.x + 2, width: line.width.saturating_sub(2), ..line });
        hit(line, Hit::PaletteRow(n));
    }
    kit::scrollbar(frame, rows, theme, skip, fits, found.len());
    hint_bar(frame, foot, theme, &[("↑↓", "choose"), ("Enter", "do it"), ("Esc", "close")], Alignment::Left);
}

fn draw_themes(frame: &mut Frame, area: Rect, theme: &Theme, at: usize) {
    let height = (ALL.len() as u16 + 4).min(area.height.saturating_sub(2));
    let inner = popup(frame, area, 52, height, theme, &format!("{} Theme", theme.g.get(Glyph::Theme)), theme.primary);
    let [rows, _, foot] = Layout::vertical([Constraint::Min(0), Constraint::Length(1), Constraint::Length(1)]).areas(inner);
    let fits = usize::from(rows.height);
    let skip = at.saturating_sub(fits.saturating_sub(1));
    for (n, other) in ALL.iter().enumerate().skip(skip).take(fits) {
        let line = Rect { width: rows.width.saturating_sub(2), ..kit::row(rows, (n - skip) as u16) };
        if n == at {
            band(frame, line, theme, theme.primary, true);
        }
        let swatch_w = 9.min(line.width);
        let name = Rect { x: line.x + 2, width: line.width.saturating_sub(swatch_w + 3), ..line };
        let style = if n == at { theme.title() } else { theme.body() };
        frame.render_widget(Paragraph::new(Span::styled(fit(other.label, usize::from(name.width)), style)), name);
        // Each shows its own colours, on its own ground.
        if !other.colourless() && !theme.colourless() {
            let other = theme.to(*other);
            let ground = Style::new().bg(other.bg);
            let dots = [other.primary, other.info, other.warn, other.danger].map(|c| Span::styled(" ●", ground.fg(c)));
            let mut spans = Vec::from(dots);
            spans.push(Span::styled(" ", ground));
            frame.render_widget(Paragraph::new(Line::from(spans)), Rect { x: line.right() - swatch_w, width: swatch_w, ..line });
        }
        hit(line, Hit::ThemeRow(n));
    }
    kit::scrollbar(frame, rows, theme, skip, fits, ALL.len());
    hint_bar(frame, foot, theme, &[("↑↓", "try"), ("Enter", "keep"), ("Esc", "back")], Alignment::Left);
}

fn draw_pick(frame: &mut Frame, area: Rect, theme: &Theme, title: &str, items: &[(String, String)], at: usize, then: &crate::app::PickFor) {
    let height = (items.len() as u16 + 4).min(area.height.saturating_sub(2));
    let inner = popup(frame, area, 60, height, theme, title, theme.primary);
    let [rows, _, foot] = Layout::vertical([Constraint::Min(0), Constraint::Length(1), Constraint::Length(1)]).areas(inner);
    let fits = usize::from(rows.height);
    let skip = at.saturating_sub(fits.saturating_sub(1));
    for (n, (id, label)) in items.iter().enumerate().skip(skip).take(fits) {
        let line = Rect { width: rows.width.saturating_sub(2), ..kit::row(rows, (n - skip) as u16) };
        // Each color shows itself; the first, the site's own, shows the login's.
        let colour = match then {
            crate::app::PickFor::Color(_) => Some(theme.label((!id.is_empty()).then_some(id.as_str()), "login")),
            _ => None,
        };
        if n == at {
            band(frame, line, theme, colour.unwrap_or(theme.primary), true);
        }
        let mut spans = Vec::new();
        if let Some(colour) = colour {
            spans.push(Span::styled("● ", Style::new().fg(colour)));
        }
        spans.push(Span::styled(fit(label, usize::from(line.width).saturating_sub(5)), if n == at { theme.title() } else { theme.body() }));
        frame.render_widget(Paragraph::new(Line::from(spans)), Rect { x: line.x + 2, width: line.width.saturating_sub(2), ..line });
        hit(line, Hit::PickRow(n));
    }
    kit::scrollbar(frame, rows, theme, skip, fits, items.len());
    hint_bar(frame, foot, theme, &[("↑↓", "move"), ("Enter", "pick"), ("Esc", "cancel")], Alignment::Left);
}

fn draw_overlay(frame: &mut Frame, area: Rect, overlay: &mut Overlay, theme: &Theme, ui: Option<&VaultUi>) {
    match overlay {
        Overlay::Help { scroll } => draw_help(frame, area, theme, scroll),
        Overlay::Themes { at } => draw_themes(frame, area, theme, *at),
        Overlay::Palette { input, at } => draw_palette(frame, area, theme, input, *at),
        Overlay::Confirm { title, body, danger, .. } => {
            let colour = if *danger { theme.danger } else { theme.primary };
            // As tall as its words, which say what cannot be undone and must all be seen.
            let words = Paragraph::new(Span::styled(body.clone(), theme.body())).wrap(Wrap { trim: true });
            let lines = wrapped(body, 54, true).len() as u16;
            let inner = popup(frame, area, 60, (lines + 4).max(8), theme, title, colour);
            frame.render_widget(words, Rect { height: inner.height.saturating_sub(2), ..inner });
            let row = Rect { y: inner.bottom().saturating_sub(1), height: 1, ..inner };
            buttons(frame, row, theme, &[('y', "Yes", Some(colour)), ('n', "No", None)], Alignment::Left);
        }
        Overlay::Prompt { title, hint, input, secret, .. } => {
            let lines = (wrapped(hint, 64, true).len() as u16).max(2);
            let inner = popup(frame, area, 70, lines + 7, theme, title, theme.primary);
            // A small screen keeps the box, and loses the last of the words.
            let lines = lines.min(inner.height.saturating_sub(5)).max(2);
            frame.render_widget(Paragraph::new(Span::styled(hint.clone(), theme.dim())).wrap(Wrap { trim: true }), Rect { height: lines.min(inner.height), ..inner });
            let look = BoxLook { label: "", secret: *secret, focused: true, placeholder: "" };
            // Without lines around it, the box has its row above to itself already.
            let down = lines;
            if let Some(at) = text_box(frame, Rect { y: inner.y + down, height: 3, ..inner }.intersection(inner), theme, input, &look) {
                frame.set_cursor_position(at);
            }
            hint_bar(frame, Rect { y: inner.bottom().saturating_sub(1), height: 1, ..inner }, theme, &[("Enter", "done"), ("Esc", "cancel")], Alignment::Left);
        }
        Overlay::Pick { title, items, at, then } => draw_pick(frame, area, theme, title, items, *at, then),
        Overlay::Import(preview) => {
            let inner = popup(frame, area, 70, (area.height - 4).min(22), theme, "Import", theme.primary);
            let mut lines = vec![
                Line::from(vec![
                    Span::styled(format!("{} ", preview.count), theme.brand()),
                    Span::styled(format!("items found in a {} file", preview.format), theme.body()),
                ]),
                Line::default(),
            ];
            for title in preview.titles.iter().take(usize::from(inner.height.saturating_sub(9))) {
                lines.push(Line::from(vec![Span::styled("  • ", theme.faint()), Span::styled(title.clone(), theme.dim())]));
            }
            if preview.count > preview.titles.len() {
                lines.push(Line::from(Span::styled(format!("  and {} more", preview.count - preview.titles.len()), theme.faint())));
            }
            for note in preview.skipped.iter().take(3) {
                lines.push(Line::from(Span::styled(format!("{} {note}", theme.g.get(Glyph::Warning)), Style::new().fg(theme.warn))));
            }
            lines.push(Line::default());
            lines.push(Line::from(Span::styled("Items already in the vault are left as they are.", theme.faint())));
            frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), Rect { height: inner.height.saturating_sub(1), ..inner });
            let row = Rect { y: inner.bottom().saturating_sub(1), height: 1, ..inner };
            buttons(frame, row, theme, &[('y', "Import", Some(theme.primary)), ('n', "Cancel", None)], Alignment::Left);
        }
        Overlay::Editor(editor) => draw_editor(frame, area, editor, theme, ui),
        Overlay::Link(link) => draw_link(frame, area, link, theme),
        Overlay::Handover(ui) => draw_handover(frame, area, ui, theme),
        Overlay::Restore(ui) => draw_restore(frame, area, ui, theme),
        Overlay::Notice { title, body, scroll } => {
            let lines = wrapped(body.as_str(), 70, true);
            let inner = popup(frame, area, 76, (lines.len() as u16 + 4).min(area.height.saturating_sub(2)), theme, title, theme.primary);
            let [words, _, foot] = Layout::vertical([Constraint::Min(0), Constraint::Length(1), Constraint::Length(1)]).areas(inner);
            let fits = usize::from(words.height);
            let lines = wrapped(body.as_str(), usize::from(words.width.saturating_sub(1)), true);
            *scroll = (*scroll).min(lines.len().saturating_sub(fits) as u16);
            for (down, line) in lines.iter().skip(usize::from(*scroll)).take(fits).enumerate() {
                frame.render_widget(Paragraph::new(Span::styled(line.clone(), theme.body())), kit::row(words, down as u16));
            }
            kit::scrollbar(frame, Rect { width: words.width + 1, ..words }, theme, usize::from(*scroll), fits, lines.len());
            let keys: &[(&str, &str)] = if lines.len() > fits { &[("↑↓", "scroll"), ("Esc", "close")] } else { &[("Esc", "close")] };
            hint_bar(frame, foot, theme, keys, Alignment::Left);
        }
        Overlay::WifiCode { ssid, qr } => draw_wifi_code(frame, area, ssid, qr, theme),
    }
}

/// A saved app's package, with the name people know it by when there is one.
fn app_names(packages: &str) -> String {
    packages
        .split([',', ' '])
        .filter(|p| !p.is_empty())
        .map(|p| match wmpass_core::related::app_name(p) {
            Some(name) => format!("{name} ({p})"),
            None => p.to_owned(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn draw_editor(frame: &mut Frame, area: Rect, editor: &Editor, theme: &Theme, ui: Option<&VaultUi>) {
    let title = match (&editor.id, ui.and_then(|u| u.detail.as_ref())) {
        (Some(_), Some(detail)) => format!("{}  Edit {}", theme.g.kind(&editor.kind), detail.row.title),
        _ => format!("{}  New {}", theme.g.kind(&editor.kind), vault::kind_name(&editor.kind).to_lowercase()),
    };
    let wide = area.width.saturating_sub(8).min(96);
    let height = area.height.saturating_sub(2 + kit::card_extra(theme));
    let colour = theme.label(None, &editor.kind);
    let inner = popup(frame, area, wide, height, theme, &title, colour);
    let under = if theme.flat() { theme.bg } else { theme.raised };
    let [body, error, foot] = Layout::vertical([Constraint::Min(0), Constraint::Length(1), Constraint::Length(1)]).areas(inner);

    // Each row is a label and a box; a multiline box gets more height when picked, and a group
    // of added fields or questions gets a heading above it.
    let longest = editor
        .rows
        .iter()
        .filter(|r| !r.is_action())
        .map(|r| if r.is_named() { r.name.text().chars().count() + 2 } else { r.label.chars().count() })
        .max()
        .unwrap_or(10);
    let label_w = (longest as u16 + 3).clamp(16, 28).min(body.width / 3);
    let heights: Vec<u16> = editor
        .rows
        .iter()
        .enumerate()
        .map(|(n, r)| {
            let own = if r.multiline() && n == editor.at { 6 } else { 1 };
            own + 1 + u16::from(editor.heading(n).is_some())
        })
        .collect();
    let at = editor.at.min(heights.len() - 1);
    let mut first = 0;
    while first < at && heights[first..=at].iter().sum::<u16>() > body.height {
        first += 1;
    }
    let mut y = body.y;
    let mut cursor = None;
    let mut last_drawn = first;
    for (n, row) in editor.rows.iter().enumerate().skip(first) {
        let h = heights[n] - 1 - u16::from(editor.heading(n).is_some());
        if let Some(heading) = editor.heading(n) {
            if y + 1 + h > body.bottom() {
                break;
            }
            let rule = "─".repeat(usize::from(body.width.saturating_sub(heading.chars().count() as u16 + 4)));
            frame.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(format!(" {heading} "), theme.heading()),
                    Span::styled(rule, Style::new().fg(theme.line)),
                ])),
                Rect { x: body.x, y, width: body.width, height: 1 },
            );
            y += 1;
        }
        if y + h > body.bottom() {
            break;
        }
        last_drawn = n;
        let picked = n == editor.at;
        hit(Rect { x: body.x, y, width: body.width, height: h }, Hit::EditorRow(n));
        if row.is_action() {
            let style = if picked { theme.brand().bg(theme.select) } else { Style::new().fg(theme.primary) };
            let text = format!("  + {}", row.label);
            let w = (text.chars().count() as u16 + 2).min(body.width);
            frame.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(if picked { "▌" } else { " " }, Style::new().fg(theme.primary)),
                    Span::styled(text, style),
                    Span::styled(" ", style),
                ])),
                Rect { x: body.x, y, width: w + 1, height: 1 },
            );
            y += h + 1;
            continue;
        }
        let label_style = if picked { theme.brand() } else { theme.dim() };
        frame.render_widget(Span::styled(if picked { "▌" } else { " " }, Style::new().fg(theme.primary)), Rect { x: body.x, y, width: 1, height: 1 });
        let label_box = Rect { x: body.x + 1, y, width: label_w.saturating_sub(2), height: 1 };
        if row.is_named() {
            // The name is a box of its own.
            let on = picked && editor.on_name;
            let style = if on { theme.body().bg(field_ground(theme, under, true)) } else { theme.dim().bg(field_ground(theme, under, false)) };
            frame.render_widget(Block::new().style(style), label_box);
            let text: Text = if row.name.is_empty() {
                Text::from(Span::styled(if row.slot == Slot::Question { "Question" } else { "Name" }, theme.faint()))
            } else {
                Text::from(Span::styled(row.name.text().to_owned(), style))
            };
            let col = row.name.cursor() as u16;
            let inner_w = label_box.width.saturating_sub(2);
            let hscroll = if on { col.saturating_sub(inner_w.saturating_sub(1)) } else { 0 };
            let text_box = Rect { x: label_box.x + 1, width: inner_w, ..label_box };
            frame.render_widget(Paragraph::new(text).scroll((0, hscroll)), text_box);
            hit(label_box, Hit::EditorName(n));
            if on {
                cursor = Some(Position::new(text_box.x + (col - hscroll).min(inner_w.saturating_sub(1)), y));
            }
        } else {
            let label: String = row.label.chars().take(usize::from(label_box.width)).collect();
            frame.render_widget(Span::styled(label, label_style), label_box);
        }
        let field = Rect { x: body.x + label_w, y, width: body.width.saturating_sub(label_w), height: h };
        let on_value = picked && !editor.on_name;
        let field_bg = field_ground(theme, under, on_value);
        frame.render_widget(Block::new().style(Style::new().bg(field_bg)), field);
        let text_area = Rect { x: field.x + 1, width: field.width.saturating_sub(2), ..field };
        let suggest_hint = format!("such as {}", row.suggestions.iter().take(3).cloned().collect::<Vec<_>>().join(", "));
        let masked = |count: usize| Span::styled("•".repeat(count.min(64)), Style::new().fg(theme.text));
        let shown: Text = match row.input.as_str() {
            "toggle" => Text::from(Line::from(kit::switch(theme, row.flag, field_bg))),
            "choice" => Text::from(Line::from(vec![
                Span::styled("‹ ", theme.faint()),
                Span::styled(row.value.text().to_owned(), Style::new().fg(theme.text)),
                Span::styled(" ›", theme.faint()),
            ])),
            _ if row.unloaded() && row.value.is_empty() => {
                let hint = match row.slot {
                    Slot::Otp => "  saved · paste an otpauth:// link or seed to replace",
                    _ if on_value => "  saved · type to edit, ^R to show",
                    _ => "  saved",
                };
                Text::from(Line::from(vec![Span::styled(MASK, theme.dim()), Span::styled(hint, theme.faint())]))
            }
            _ if row.secret && !editor.show && !row.value.is_empty() => {
                let lines: Vec<Line> = row.value.text().split('\n').map(|l| Line::from(masked(l.chars().count().max(1)))).collect();
                Text::from(lines)
            }
            _ if row.value.is_empty() => {
                let placeholder = match (&row.slot, row.secret) {
                    (Slot::Otp, _) => "otpauth://… link or base32 seed",
                    (Slot::Sites, ..) => "github.com, https://example.com/login",
                    (Slot::Apps, ..) => "com.example.app",
                    (Slot::Tags, ..) => "work, family",
                    (Slot::Question, _) => "the answer",
                    (Slot::Custom, true) => "hidden value",
                    _ if !row.suggestions.is_empty() => &suggest_hint,
                    _ if row.input == "date" => "2026-12-31",
                    _ if row.input == "password" => "^G makes a strong one",
                    _ => "",
                };
                Text::from(Span::styled(placeholder, theme.faint()))
            }
            _ if row.slot == Slot::Apps && !on_value => Text::from(app_names(row.value.text())).style(Style::new().fg(theme.text)),
            _ => Text::from(row.value.text().to_owned()).style(Style::new().fg(theme.text)),
        };
        let (line, col) = row.value.cursor_line_col();
        let scroll = (line as u16).saturating_sub(h.saturating_sub(1));
        let hscroll = (col as u16).saturating_sub(text_area.width.saturating_sub(1));
        let hscroll = if row.multiline() { 0 } else { hscroll };
        frame.render_widget(Paragraph::new(shown).scroll((scroll, hscroll)), text_area);
        // The rest of an offered value, faint after the cursor, and how strong a password is.
        if on_value
            && !row.multiline()
            && row.value.cursor() == row.value.text().chars().count()
            && let Some(offer) = row.suggestion()
        {
            let rest: String = offer.chars().skip(row.value.text().chars().count()).collect();
            let x = text_area.x + (col as u16).saturating_sub(hscroll);
            let w = (rest.chars().count() as u16 + 9).min(text_area.right().saturating_sub(x));
            frame.render_widget(
                Paragraph::new(Line::from(vec![Span::styled(rest, theme.faint()), Span::styled("  → take", theme.faint())])),
                Rect { x, y: text_area.y, width: w, height: 1 },
            );
        }
        if on_value
            && row.input == "password"
            && let Some(score) = editor.strength
        {
            let mut spans = meter(score, theme);
            spans.push(Span::styled(format!(" {}", score_word(score)), Style::new().fg(theme.score(score))));
            let line = Line::from(spans);
            let w = line.width() as u16;
            if text_area.width > w + 20 {
                let at = Rect { x: text_area.right() - w, y: text_area.y, width: w, height: 1 };
                frame.render_widget(Clear, Rect { x: at.x - 1, width: w + 1, ..at });
                frame.render_widget(Block::new().style(Style::new().bg(field_bg)), Rect { x: at.x - 1, width: w + 1, ..at });
                frame.render_widget(Paragraph::new(line), at);
            }
        }
        if on_value && !matches!(row.input.as_str(), "toggle" | "choice") && !(row.unloaded() && row.value.is_empty()) {
            let cx = col as u16 - hscroll;
            cursor = Some(Position::new(text_area.x + cx.min(text_area.width.saturating_sub(1)), text_area.y + (line as u16 - scroll)));
        } else if on_value && row.unloaded() {
            cursor = Some(Position::new(text_area.x, text_area.y));
        }
        y += h + 1;
    }
    // Where the list goes on past the box.
    let shown_rows = last_drawn + 1 - first;
    kit::scrollbar(frame, Rect { width: body.width + 2, ..body }, theme, first, shown_rows, editor.rows.len());
    if editor.confirm_discard {
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled("Discard your changes?  ", Style::new().fg(theme.warn).add_modifier(Modifier::BOLD)),
                Span::styled("y", theme.key()),
                Span::styled(" discard  ", theme.dim()),
                Span::styled("^S", theme.key()),
                Span::styled(" save  ", theme.dim()),
                Span::styled("any other key", theme.key()),
                Span::styled(" keep editing", theme.dim()),
            ])),
            error,
        );
    } else if editor.confirm_key {
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled("Replace the key that is here?  ", Style::new().fg(theme.warn).add_modifier(Modifier::BOLD)),
                Span::styled("y", theme.key()),
                Span::styled(" replace  ", theme.dim()),
                Span::styled("any other key", theme.key()),
                Span::styled(" keep it", theme.dim()),
            ])),
            error,
        );
    } else if let Some(note) = editor.note.as_ref().filter(|_| editor.error.is_none()) {
        frame.render_widget(Paragraph::new(Span::styled(format!("{} {note}", theme.g.get(Glyph::Done)), Style::new().fg(theme.ok))), error);
    } else if let Some(e) = &editor.error {
        frame.render_widget(Paragraph::new(Span::styled(format!("{} {e}", theme.g.get(Glyph::Problem)), Style::new().fg(theme.danger))), error);
    }
    let row = &editor.rows[at];
    let mut keys = vec![("^S", "save"), ("Esc", "cancel")];
    if row.is_action() {
        keys.insert(0, ("Enter", "add"));
    } else {
        keys.insert(0, ("Tab", "next"));
    }
    if row.slot == Slot::Custom {
        keys.insert(1, ("^O", if row.secret { "unhide" } else { "hide" }));
        keys.insert(1, ("^X", "remove"));
    } else if row.slot == Slot::Question {
        keys.insert(1, ("^X", "remove"));
    } else if !row.is_action() {
        keys.insert(1, ("^N", "add field"));
    }
    if row.input == "password" {
        keys.insert(1, ("^G", "generate"));
    } else if editor.on_ssh_key() {
        keys.insert(1, ("^G", "make a new key"));
    }
    if row.secret && !row.is_action() {
        keys.insert(1, ("^R", if editor.show { "hide" } else { "show" }));
    }
    if matches!(row.input.as_str(), "toggle" | "choice") {
        keys.insert(1, ("Space", "change"));
    }
    if row.multiline() {
        keys.insert(1, ("Enter", "new line"));
    }
    hint_bar(frame, foot, theme, &keys, Alignment::Left);
    if let Some(at) = cursor {
        frame.set_cursor_position(at);
    }
}

fn draw_help(frame: &mut Frame, area: Rect, theme: &Theme, scroll: &mut u16) {
    let height = 34.min(area.height.saturating_sub(2));
    let inner = popup(frame, area, 100, height, theme, &format!("{} Keys", theme.g.get(Glyph::Keys)), theme.primary);
    let groups: [(&str, &[(&str, &str)]); 7] = [
        ("Anywhere", &[("1-5", "go to a tab"), (": or ^K", "commands"), ("^L", "lock now"), ("^O", "nested vaults, and back"), ("^T", "themes"), ("?", "this list"), ("q", "quit")]),
        ("Moving", &[("↑↓ or j k", "move"), ("←→ or h l", "pane"), ("Tab", "next pane"), ("g G", "top, bottom"), ("Enter", "open")]),
        ("Search", &[("/", "search"), ("Esc", "clear"), ("tag:work", "by tag"), ("kind:card", "by kind"), ("has:otp", "with codes"), ("weak reused old", "health")]),
        ("In the editor", &[("Tab ⇧Tab", "next, back"), ("^S Esc", "save, cancel"), ("^N ^X", "add, remove a field"), ("^O", "hide a field's value"), ("^G ^R", "make password or key, show"), ("→", "take the value offered")]),
        ("Item", &[("c", "copy password"), ("u", "copy username"), ("t", "copy code"), ("r", "show password"), ("e n", "edit, new"), ("d", "trash"), ("f p", "favorite, pin"), ("m + -", "folder, tags"), ("a", "attach a file"), ("w", "Wi-Fi QR code"), ("Space", "mark, to act on several")]),
        ("In an item", &[("r Space", "show or hide"), ("y Enter", "copy the line"), ("o", "save a file"), ("x", "remove a file or link")]),
        ("Elsewhere", &[("u D", "trash: restore, delete for good"), ("i r m", "Health: ignore, recheck, merge"), ("p s", "Generator: presets, save login"), ("R D", "tag, folder: rename, remove"), ("←→ Enter", "Settings: change, open")]),
    ];
    let [body, _, foot] = Layout::vertical([Constraint::Min(0), Constraint::Length(1), Constraint::Length(1)]).areas(inner);
    // Side by side where there is room, one under the other where there is not, and scrolled
    // where that is too tall.
    let columns = if body.width >= 78 { 2 } else { 1 };
    let mut col = [Vec::new(), Vec::new()];
    for (n, (title, keys)) in groups.iter().enumerate() {
        let side = &mut col[usize::from(columns == 2 && n >= 4)];
        if !side.is_empty() {
            side.push(Line::default());
        }
        side.push(Line::from(Span::styled(title.to_uppercase(), theme.heading())));
        for (key, what) in keys.iter() {
            side.push(Line::from(vec![Span::styled(pad(key, 16), theme.key()), Span::styled(*what, theme.body())]));
        }
    }
    let total = col[0].len().max(col[1].len());
    let fits = usize::from(body.height);
    *scroll = (*scroll).min(total.saturating_sub(fits) as u16);
    let [l, r] = col;
    let [left, right] = Layout::horizontal([Constraint::Fill(1), Constraint::Fill(columns - 1)]).spacing((columns - 1) * 2).areas(body);
    frame.render_widget(Paragraph::new(l).scroll((*scroll, 0)), left);
    frame.render_widget(Paragraph::new(r).scroll((*scroll, 0)), right);
    kit::scrollbar(frame, Rect { width: body.width + 1, ..body }, theme, usize::from(*scroll), fits, total);
    let mut keys = vec![("Esc", "close")];
    if total > fits {
        keys.insert(0, ("↑↓", "scroll"));
    }
    hint_bar(frame, foot, theme, &keys, Alignment::Left);
    let note = format!("{} commands under :", COMMANDS.len());
    let w = (width(&note) as u16).min(foot.width);
    if foot.width > w + 30 {
        frame.render_widget(Paragraph::new(Span::styled(note, theme.faint())), Rect { x: foot.right() - w, width: w, ..foot });
    }
}

/// Digits five cells tall, for the six to compare.
const BIG: [[&str; 5]; 10] = [
    ["███", "█ █", "█ █", "█ █", "███"],
    [" █ ", "██ ", " █ ", " █ ", "███"],
    ["███", "  █", "███", "█  ", "███"],
    ["███", "  █", "███", "  █", "███"],
    ["█ █", "█ █", "███", "  █", "  █"],
    ["███", "█  ", "███", "  █", "███"],
    ["███", "█  ", "███", "█ █", "███"],
    ["███", "  █", "  █", " █ ", " █ "],
    ["███", "█ █", "███", "█ █", "███"],
    ["███", "█ █", "███", "  █", "███"],
];

/// Six digits in large type, each cell doubled across so they keep their shape.
fn big_digits<'a>(code: &str, colour: Color) -> Vec<Line<'a>> {
    (0..5)
        .map(|row| {
            let mut text = String::new();
            for (n, ch) in code.chars().enumerate() {
                if n == 3 {
                    text.push_str("    ");
                } else if n > 0 {
                    text.push_str("  ");
                }
                let glyph = ch.to_digit(10).map_or("   ", |d| BIG[d as usize][row]);
                for c in glyph.chars() {
                    text.push(c);
                    text.push(c);
                }
            }
            Line::from(Span::styled(text, Style::new().fg(colour))).centered()
        })
        .collect()
}

/// How big a QR code draws: two cells across and one down per module, or half that height
/// with half blocks.
fn qr_size(qr: &Qr, big: bool) -> (u16, u16) {
    let side = qr.width as u16 + 2 * QUIET as u16;
    if big { (side * 2, side) } else { (side, side.div_ceil(2)) }
}

/// Draws a QR code in fixed black and white, whatever the theme. Big codes paint whole cells,
/// which leave no seam in the line spacing; small ones use a half block only where the two
/// halves of a cell differ, so filled areas stay solid there too.
fn draw_qr(frame: &mut Frame, at: Rect, qr: &Qr, big: bool) {
    let (dark, light) = (Color::Indexed(16), Color::Indexed(231));
    let buf = frame.buffer_mut();
    let side = qr.width as isize + 2 * QUIET;
    let (w, h) = qr_size(qr, big);
    for row in 0..h.min(at.height) {
        for col in 0..w.min(at.width) {
            let cell = &mut buf[(at.x + col, at.y + row)];
            if big {
                let (x, y) = ((col / 2) as isize - QUIET, row as isize - QUIET);
                cell.set_symbol(" ").set_bg(if qr.dark(x, y) { dark } else { light });
            } else {
                let (x, y) = (col as isize - QUIET, row as isize * 2 - QUIET);
                let top = qr.dark(x, y);
                let bottom = y + 1 < side - QUIET && qr.dark(x, y + 1);
                if top == bottom {
                    cell.set_symbol(" ").set_bg(if top { dark } else { light });
                } else {
                    cell.set_symbol("▀").set_fg(if top { dark } else { light }).set_bg(if bottom { dark } else { light });
                }
            }
        }
    }
}

/// Answers side by side, each one clickable: the key that gives it, what it says, and its
/// colour when it is the one that acts.
fn buttons(frame: &mut Frame, area: Rect, theme: &Theme, answers: &[(char, &str, Option<Color>)], align: Alignment) {
    let made: Vec<(char, Line)> = answers
        .iter()
        .map(|(key, label, colour)| {
            let text = format!("{key}  {label}");
            let spans = match colour {
                Some(colour) => strong_pill(theme, &text, *colour),
                None if theme.flat() => vec![Span::styled(format!(" {key}  "), theme.key()), Span::styled(format!("{label} "), theme.body())],
                None => kit::pill(theme, &text, theme.text, mix(theme.raised, theme.text, 0.16)),
            };
            (*key, Line::from(spans))
        })
        .collect();
    let whole: u16 = made.iter().map(|(_, line)| line.width() as u16 + 2).sum::<u16>().saturating_sub(2);
    let mut x = area.x + if align == Alignment::Center { area.width.saturating_sub(whole) / 2 } else { 0 };
    for (key, line) in made {
        let rect = Rect { x, width: line.width() as u16, height: 1, ..area }.intersection(area);
        x += line.width() as u16 + 2;
        frame.render_widget(Paragraph::new(line), rect);
        hit(rect, Hit::Key(KeyEvent::new(KeyCode::Char(key), KeyModifiers::NONE)));
    }
}

/// A Wi-Fi network's code, as big as the terminal allows, with what it gives away under it.
fn draw_wifi_code(frame: &mut Frame, area: Rect, ssid: &str, qr: &Qr, theme: &Theme) {
    let note = "Point another phone's camera at this to join the network. The password is in the code, so anyone who can see it can read it.";
    let (bw, bh) = qr_size(qr, true);
    let big = bw + 8 <= area.width && bh + 8 + kit::card_extra(theme) <= area.height;
    let (w, h) = qr_size(qr, big);
    let width = (w + 6).max(48).min(area.width);
    let height = (h + 7).min(area.height);
    let title = if ssid.is_empty() { "Wi-Fi network" } else { ssid };
    let inner = popup(frame, area, width, height, theme, title, theme.primary);
    let qr_area = Rect { x: inner.x + inner.width.saturating_sub(w) / 2, y: inner.y + 1, width: w.min(inner.width), height: h.min(inner.height) };
    draw_qr(frame, qr_area, qr, big);
    let below = Rect { y: qr_area.bottom() + 1, height: inner.bottom().saturating_sub(qr_area.bottom() + 1), ..inner };
    let words = Rect { height: below.height.saturating_sub(1), ..below };
    frame.render_widget(Paragraph::new(Span::styled(note, theme.dim())).wrap(Wrap { trim: true }).centered(), words);
    hint_bar(frame, kit::row(below, below.height.saturating_sub(1)), theme, &[("Esc", "close")], Alignment::Center);
}

/// Choices side by side, over as many rows of `room` columns as they need, with the one taken
/// standing out.
fn choice_rows<'a>(labels: &[&'a str], at: usize, room: usize, theme: &Theme) -> Vec<Vec<Span<'a>>> {
    let mut rows: Vec<Vec<Span>> = vec![Vec::new()];
    let mut used = 0;
    for (n, label) in labels.iter().enumerate() {
        let spans = if n == at { strong_pill(theme, label, theme.primary) } else { vec![Span::styled(format!(" {label} "), theme.dim())] };
        let cells: usize = spans.iter().map(Span::width).sum();
        if used > 0 && used + cells > room {
            rows.push(Vec::new());
            used = 0;
        }
        used += cells;
        if let Some(row) = rows.last_mut() {
            row.extend(spans);
        }
    }
    rows
}

fn draw_restore(frame: &mut Frame, area: Rect, ui: &crate::restore::RestoreUi, theme: &Theme) {
    use crate::restore::{Field as F, Kind, Need, Stage as S, Trust};
    const LABEL: usize = 14;
    const WIDTH: u16 = 76;
    let rows = ui.fields().len() as u16;
    let inner = popup(frame, area, WIDTH, (rows + 14).max(18), theme, "Restore from a backup location", theme.primary);
    let [body, foot] = Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).areas(inner);
    let body = body.inner(Margin::new(u16::from(theme.flat()), 0));
    let text = Style::new().fg(theme.text);
    let cells = usize::from(body.width);
    let words = |lines: &mut Vec<Line>, what: &str, style: Style| lines.extend(wrapped(what, cells, true).into_iter().map(|l| Line::from(Span::styled(l, style))));
    let mut lines: Vec<Line> = Vec::new();
    let mut cursor = None;
    let keys: Vec<(&str, &str)> = match &ui.stage {
        S::Form | S::Busy(_) => {
            let value_w = cells.saturating_sub(LABEL + 3).max(4);
            let kinds: Vec<&str> = Kind::ALL.iter().map(|k| k.label()).collect();
            let kind_at = Kind::ALL.iter().position(|k| *k == ui.kind).unwrap_or(0);
            // Each line of the form, and the row it starts on.
            let mut form: Vec<Line> = Vec::new();
            let mut focus_row = 0;
            for field in ui.fields() {
                let focused = ui.focus == field && matches!(ui.stage, S::Form);
                if ui.focus == field {
                    focus_row = form.len();
                }
                let mark = Span::styled(if focused { "▌ " } else { "  " }, theme.brand());
                let label = Span::styled(format!("{:<LABEL$} ", field.label(ui.kind)), if focused { theme.brand() } else { theme.dim() });
                let choices = field.choices(ui.kind);
                if field == F::Kind || !choices.is_empty() {
                    let (labels, at) = if field == F::Kind { (kinds.clone(), kind_at) } else { (choices.iter().map(|c| c.1).collect(), ui.choice(field)) };
                    for (n, row) in choice_rows(&labels, at, value_w, theme).into_iter().enumerate() {
                        let lead = if n == 0 { vec![mark.clone(), label.clone()] } else { vec![Span::raw(" ".repeat(LABEL + 3))] };
                        form.push(Line::from([lead, row].concat()));
                    }
                    continue;
                }
                let value = match ui.input(field) {
                    Some(input) if !input.is_empty() => {
                        let shown: String = if field.secret() { "•".repeat(input.text().chars().count()) } else { input.text().to_owned() };
                        let skip = input.cursor().saturating_sub(value_w.saturating_sub(1));
                        Span::styled(shown.chars().skip(skip).take(value_w).collect::<String>(), text)
                    }
                    _ => Span::styled(field.hint(ui.kind).to_owned(), theme.faint()),
                };
                if focused && let Some(input) = ui.input(field) {
                    let col = input.cursor().min(value_w.saturating_sub(1));
                    cursor = Some(((LABEL + 3 + col) as u16, form.len()));
                }
                form.push(Line::from(vec![mark, label, value]));
            }
            // What is wrong or going on comes first in a small window, then the line being typed.
            let mut under: Vec<Line> = Vec::new();
            let keys = if let S::Busy(what) = &ui.stage {
                under.push(Line::from(Span::styled(format!("{} {what}", ui.spinner()), theme.brand())));
                vec![("Esc", "stop")]
            } else {
                match (&ui.error, ui.note()) {
                    (Some(error), _) => words(&mut under, &format!("✕ {error}"), Style::new().fg(theme.danger)),
                    (None, Some(note)) => words(&mut under, note, theme.faint()),
                    (None, None) => {}
                }
                let mut keys = vec![("Tab", "next"), ("^S", "look for copies"), ("Esc", "back")];
                if ui.focus == F::Kind {
                    keys.insert(0, ("←→", "kind"));
                } else if !ui.focus.choices(ui.kind).is_empty() {
                    keys.insert(0, ("←→", "change"));
                }
                keys
            };
            let height = usize::from(body.height);
            if height >= form.len() + under.len() + 3 {
                words(&mut lines, "Copies are encrypted; the vault opens with its master password.", theme.dim());
                lines.push(Line::default());
            }
            let room = height.saturating_sub(lines.len() + under.len() + 1).max(1);
            let skip = (focus_row + 1).saturating_sub(room).min(form.len().saturating_sub(room));
            let top = lines.len();
            cursor = cursor.filter(|(_, row)| (skip..skip + room).contains(row)).map(|(x, row)| (x, row - skip + top));
            lines.extend(form.into_iter().skip(skip).take(room));
            lines.push(Line::default());
            lines.extend(under);
            keys
        }
        S::Trust { what, fingerprint } => {
            match what {
                Trust::Certificate(_) => {
                    words(&mut lines, "The NAS shows this certificate, which it made itself. Your password has not been sent yet.", text);
                    lines.push(Line::default());
                    lines.push(Line::from(Span::styled("SHA-256", theme.dim())));
                }
                Trust::HostKey(_) => {
                    words(&mut lines, "This is the first connection to this server, and it shows this key.", text);
                    lines.push(Line::default());
                    lines.push(Line::from(Span::styled("Server key", theme.dim())));
                }
            }
            let chars: Vec<char> = fingerprint.chars().collect();
            // Whole pairs to a row, so the two can be read side by side.
            for row in chars.chunks((cells.min(48) / 3).max(4) * 3) {
                lines.push(Line::from(Span::styled(row.iter().collect::<String>(), Style::new().fg(theme.accent))));
            }
            lines.push(Line::default());
            match what {
                Trust::Certificate(_) => words(&mut lines, "Compare it with the one in the NAS's own settings, or in a browser that already trusts it. Is it the same?", text),
                Trust::HostKey(_) => words(&mut lines, "Compare it with the server's own, which ssh-keygen -lf prints there from its .pub key file. Is it the same?", text),
            }
            vec![]
        }
        S::Ask { need, input } => {
            words(&mut lines, need.question(), text);
            lines.push(Line::default());
            if !matches!(need, Need::Approval { .. }) {
                let label = if *need == Need::MailboxPassword { "Mailbox password" } else { "Code" };
                let at = Rect { y: body.y + lines.len() as u16, height: 3, ..body }.intersection(body);
                let look = BoxLook { label, secret: *need == Need::MailboxPassword, focused: true, placeholder: "" };
                if let Some(at) = text_box(frame, at, theme, input, &look) {
                    frame.set_cursor_position(at);
                }
            }
            vec![("Enter", "go on"), ("Esc", "back")]
        }
        S::Copies { list, at } => {
            lines.push(Line::from(Span::styled(format!("{} {} there, newest first. Pick one to restore.", list.len(), if list.len() == 1 { "copy" } else { "copies" }), text)));
            lines.push(Line::default());
            let room = usize::from(body.height).saturating_sub(lines.len() + 3).max(1);
            let skip = at.saturating_sub(room - 1);
            for (n, copy) in list.iter().enumerate().skip(skip).take(room) {
                let picked = n == *at;
                let base = if picked { theme.selected(true) } else { Style::new() };
                let row = crate::restore::describe(copy);
                let pad = cells.saturating_sub(row.chars().count() + 2);
                lines.push(Line::from(vec![Span::styled(if picked { "▌ " } else { "  " }, base.fg(theme.primary)), Span::styled(format!("{row}{}", " ".repeat(pad)), base.fg(theme.text))]));
            }
            if let Some(error) = &ui.error {
                lines.push(Line::default());
                words(&mut lines, &format!("✕ {error}"), Style::new().fg(theme.danger));
            }
            vec![("↑↓", "move"), ("Enter", "restore"), ("Esc", "back")]
        }
    };
    let used = lines.len() as u16;
    if used > 0 {
        frame.render_widget(Paragraph::new(lines), Rect { height: used, ..body }.intersection(body));
    }
    if let Some((x, row)) = cursor {
        frame.set_cursor_position(Position::new(body.x + x, body.y + row as u16));
    }
    if matches!(ui.stage, S::Trust { .. }) {
        buttons(frame, foot, theme, &[('y', "It is the same", Some(theme.primary)), ('n', "No, or not sure", None)], Alignment::Left);
    } else {
        hint_bar(frame, foot, theme, &keys, Alignment::Left);
    }
}

/// Where a QR code goes in `body` and what is left beside or under it for `words` columns and
/// `rows` rows of text, with whether it takes big cells. `None` when it does not fit whole: part
/// of a code is no use to a camera.
fn seat_qr(body: Rect, qr: &Qr, choice: Option<bool>, words: u16, rows: u16) -> Option<(Rect, Rect, bool)> {
    let seat = |big: bool| {
        let (w, h) = qr_size(qr, big);
        if w + words + 3 <= body.width && h <= body.height {
            let at = Rect { x: body.x, y: body.y + (body.height - h) / 2, width: w, height: h };
            Some((at, Rect { x: body.x + w + 3, width: body.width - w - 3, ..body }, big))
        } else if w <= body.width && h + 1 + rows <= body.height {
            let at = Rect { x: body.x + (body.width - w) / 2, y: body.y, width: w, height: h };
            Some((at, Rect { y: body.y + h + 1, height: body.height - h - 1, ..body }, big))
        } else {
            None
        }
    };
    let first = choice.unwrap_or(true);
    seat(first).or_else(|| seat(!first))
}

fn draw_handover(frame: &mut Frame, area: Rect, ui: &HandoverUi, theme: &Theme) {
    let title = if matches!(ui.step, Step::Offer { .. }) { "Receive an item" } else { "Send to a device" };
    let inner = popup(frame, area, area.width, area.height, theme, title, theme.primary);
    let [body, foot] = Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).areas(inner);
    let body = body.inner(Margin::new(1, 0));
    let text = Style::new().fg(theme.text);
    let strong = text.add_modifier(Modifier::BOLD);
    let mut keys: Vec<(&str, &str)> = Vec::new();
    let qr = ui.code().and_then(Qr::new);
    let mut side = body;
    if let Some(qr) = &qr
        && let Some((at, rest, big)) = seat_qr(body, qr, ui.big, 46, 12)
    {
        draw_qr(frame, at, qr, big);
        DREW_BIG.set(big);
        side = rest;
        let typing = matches!(ui.step, Step::Offer { .. });
        let (w, h) = qr_size(qr, !big);
        if w <= body.width && h <= body.height {
            keys.push((if typing { "^Z" } else { "z" }, if big { "smaller code" } else { "bigger code" }));
        }
    }
    let shown = side != body;
    let cells = usize::from(side.width);
    let words = |lines: &mut Vec<Line>, what: &str, style: Style| lines.extend(wrapped(what, cells, true).into_iter().map(|l| Line::from(Span::styled(l, style))));
    let mut lines: Vec<Line> = Vec::new();
    // The code in full or not at all, since what is copied off the screen has to be whole.
    let code_lines = |code: &str, room: usize| -> Option<Vec<Line>> {
        let chars: Vec<char> = code.chars().collect();
        let rows: Vec<Line> = chars.chunks(cells.max(10)).map(|c| Line::from(Span::styled(c.iter().collect::<String>(), Style::new().fg(theme.mid)))).collect();
        (rows.len() <= room).then_some(rows)
    };
    let mut boxed = None;
    match &ui.step {
        Step::Offer { text: code, .. } => {
            words(&mut lines, "On the other device", strong);
            words(&mut lines, "Open the item, choose Send to a device, and scan or paste this. Then paste here the answer it gives you.", text);
            words(&mut lines, "This works once and stops in two minutes, and nothing travels over a network.", theme.dim());
            lines.push(Line::default());
            let room = usize::from(side.height).saturating_sub(lines.len() + 6);
            if let Some(rows) = code_lines(code, room) {
                lines.extend(rows);
            }
            let left = ui.seconds_left();
            lines.push(Line::from(Span::styled(format!("{}:{:02} left", left / 60, left % 60), Style::new().fg(if left < 20 { theme.warn } else { theme.low }))));
            if !shown {
                words(&mut lines, "Make the window bigger to see its QR code.", theme.faint());
            }
            boxed = Some(("Its answer", "wmpass-share:1:…"));
            keys.insert(0, ("^Y", "copy the code"));
            keys.insert(0, ("Enter", "open it"));
            keys.push(("Esc", "stop"));
        }
        Step::Ask { title, .. } => {
            lines.push(Line::from(vec![Span::styled("Sending  ", theme.dim()), Span::styled(fit(title, cells.saturating_sub(9)), strong)]));
            lines.push(Line::default());
            words(&mut lines, "On the other device, choose Sync and accounts, then Receive an item. It shows a code. Paste its text here. Nothing travels over a network.", text);
            words(&mut lines, "Only a code from that device's own screen will do: whoever made the code can open the item. Attached files and earlier values stay here.", theme.dim());
            boxed = Some(("The other device's code", "wmpass-offer:1:…"));
            keys.extend([("Enter", "seal it"), ("Esc", "stop")]);
        }
        Step::Sealed { text: code, title } => {
            lines.push(Line::from(vec![Span::styled("Sealed  ", theme.dim()), Span::styled(fit(title, cells.saturating_sub(8)), strong)]));
            lines.push(Line::default());
            words(&mut lines, "Scan or paste this on the other device. It can be opened only there, once.", text);
            if !shown {
                words(&mut lines, "It is too long for a QR code in this window. Make the window bigger, or press c to copy it and paste it on the other device.", Style::new().fg(theme.warn));
            }
            lines.push(Line::default());
            let room = usize::from(side.height).saturating_sub(lines.len());
            match code_lines(code, room) {
                Some(rows) => lines.extend(rows),
                None => words(&mut lines, "c copies its text.", theme.dim()),
            }
            keys.insert(0, ("c", "copy it"));
            keys.push(("Enter", "done"));
        }
    }
    let used = (lines.len() as u16).min(side.height);
    frame.render_widget(Paragraph::new(lines), side);
    if let Some((label, placeholder)) = boxed {
        // On a small screen the box stays, over the last of the words.
        let at = Rect { y: (side.y + used + 1).min(side.bottom().saturating_sub(4)).max(side.y), height: 3, ..side }.intersection(side);
        frame.render_widget(Clear, at);
        frame.render_widget(Block::new().style(theme.base()), at);
        let look = BoxLook { label, secret: false, focused: true, placeholder };
        if let Some(cursor) = text_box(frame, at, theme, &ui.input, &look) {
            frame.set_cursor_position(cursor);
        }
        if let Some(error) = &ui.error {
            let under = Rect { y: at.bottom(), height: side.bottom().saturating_sub(at.bottom()).min(2), ..side };
            frame.render_widget(Paragraph::new(Span::styled(format!("✕ {error}"), Style::new().fg(theme.danger))).wrap(Wrap { trim: true }), under);
        }
    }
    hint_bar(frame, foot, theme, &keys, Alignment::Left);
}

fn draw_link(frame: &mut Frame, area: Rect, link: &LinkUi, theme: &Theme) {
    let title = match link.role {
        Role::Receive => "Get your vault from another device",
        Role::Send => "Add a new device",
    };
    // The whole screen: what is behind it has nothing to do with this.
    let inner = popup(frame, area, area.width, area.height, theme, title, theme.primary);
    let [body, foot] = Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).areas(inner);
    let body = body.inner(Margin::new(1, 0));
    let text = |s: String| Line::from(Span::styled(s, Style::new().fg(theme.text)));
    let dim = |s: String| Line::from(Span::styled(s, theme.dim()));
    let faint = |s: String| Line::from(Span::styled(s, theme.faint()));
    let mut keys: Vec<(&str, &str)> = Vec::new();

    match &link.stage {
        Stage::Starting => {
            frame.render_widget(Paragraph::new(Line::from(Span::styled(format!("{} Getting ready…", link.spinner()), theme.brand()))), body);
            keys.push(("Esc", "stop"));
        }
        Stage::Waiting { code, address } => {
            let qr = code.as_deref().and_then(Qr::new);
            // The code goes left and the steps right when both fit, else the steps go under.
            let text_w = 50u16;
            let mut steps = body;
            if let Some(qr) = &qr {
                let fits = |big: bool| {
                    let (w, h) = qr_size(qr, big);
                    (w + text_w + 3 <= body.width && h <= body.height) || (w <= body.width && h + 12 <= body.height)
                };
                let big = link.big.unwrap_or_else(|| fits(true));
                let (w, h) = qr_size(qr, big);
                let qr_area = if w + text_w + 3 <= body.width {
                    steps = Rect { x: body.x + w + 3, width: body.width - w - 3, ..body };
                    Rect { x: body.x, y: body.y + body.height.saturating_sub(h) / 2, width: w, height: h.min(body.height) }
                } else {
                    steps = Rect { y: body.y + h + 1, height: body.height.saturating_sub(h + 1), ..body };
                    Rect { x: body.x + body.width.saturating_sub(w) / 2, y: body.y, width: w.min(body.width), height: h.min(body.height) }
                };
                draw_qr(frame, qr_area, qr, big);
                DREW_BIG.set(big);
                keys.push(("c", "copy the code"));
                keys.push(("z", if big { "smaller code" } else { "bigger code" }));
            }
            let mut lines = vec![
                Line::from(vec![Span::styled("1  ", theme.brand()), Span::styled("On the device that has your vault, open", Style::new().fg(theme.text))]),
                Line::from(vec![Span::raw("   "), Span::styled("Settings › Sync and accounts", Style::new().fg(theme.accent).add_modifier(Modifier::BOLD))]),
                Line::from(vec![Span::raw("   "), Span::styled("On a computer: ", theme.faint()), Span::styled("Add a new device", Style::new().fg(theme.text))]),
                Line::from(vec![Span::raw("   "), Span::styled("On a phone: ", theme.faint()), Span::styled("Add a device, No, it has no vault yet", Style::new().fg(theme.text))]),
                Line::default(),
                Line::from(vec![Span::styled("2  ", theme.brand()), Span::styled("Then do one of these:", Style::new().fg(theme.text))]),
            ];
            if qr.is_some() {
                lines.push(Line::from(vec![Span::styled("   ▸ ", theme.brand()), Span::styled("Scan this code", Style::new().fg(theme.text).add_modifier(Modifier::BOLD)), Span::styled("  with a phone's camera", theme.faint())]));
            }
            lines.push(Line::from(vec![Span::styled("   ▸ ", theme.brand()), Span::styled("Find it on this network", Style::new().fg(theme.text).add_modifier(Modifier::BOLD)), Span::styled("  and compare six digits", theme.faint())]));
            if let Some(code) = code {
                lines.push(Line::from(vec![Span::styled("   ▸ ", theme.brand()), Span::styled("Paste its code", Style::new().fg(theme.text).add_modifier(Modifier::BOLD)), Span::styled("  c copies it here:", theme.faint())]));
                let room = usize::from(steps.width.saturating_sub(5)).max(10);
                let chars: Vec<char> = code.chars().collect();
                for chunk in chars.chunks(room) {
                    lines.push(Line::from(Span::styled(format!("     {}", chunk.iter().collect::<String>()), Style::new().fg(theme.mid))));
                }
            }
            lines.push(Line::default());
            let left = link.seconds_left();
            lines.push(Line::from(vec![
                Span::styled(format!("{} ", link.spinner()), theme.brand()),
                Span::styled("Waiting for your other device", Style::new().fg(theme.text)),
                Span::styled(format!("  {}:{:02} left", left / 60, left % 60), Style::new().fg(if left < 20 { theme.warn } else { theme.low })),
            ]));
            let here = match address {
                Some(address) => format!("This computer: {} · {address}", crate::join::device_name()),
                None => format!("This computer: {} · no network address for a code", crate::join::device_name()),
            };
            lines.push(faint(here));
            lines.push(Line::default());
            lines.push(faint("Both need the same network. The vault comes over encrypted and opens only with its master password.".into()));
            frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), steps);
            keys.push(("Esc", "stop"));
        }
        Stage::Searching => {
            let mut lines = vec![
                text("On the new device, choose I already have a vault, then Get it from another device.".into()),
                dim("It shows a code and waits. Pick it below, or paste the text under its code.".into()),
                Line::default(),
                Line::from(vec![
                    Span::styled("Devices waiting on this network  ", theme.brand()),
                    Span::styled(link.spinner(), theme.faint()),
                ]),
            ];
            let list_y = body.y + lines.len() as u16;
            if link.found.is_empty() {
                lines.push(faint("  Looking… none yet. Both need the same network.".into()));
            }
            for (n, address) in link.found.iter().enumerate() {
                let picked = n == link.at;
                let base = if picked { theme.selected(true) } else { Style::new() };
                lines.push(Line::from(vec![
                    Span::styled(if picked { "▌ " } else { "  " }, base.fg(theme.primary)),
                    Span::styled(format!("{} ", theme.g.get(Glyph::Brand)), base.fg(theme.accent)),
                    Span::styled(format!("New device at {address}"), base.fg(theme.text).add_modifier(Modifier::BOLD)),
                    Span::styled(if picked { "   Enter sends, after six digits match" } else { "" }, base.fg(theme.low)),
                ]));
            }
            for n in 0..link.found.len() {
                hit(Rect { x: body.x, y: list_y + n as u16, width: body.width, height: 1 }, Hit::LinkDevice(n));
            }
            lines.push(Line::default());
            lines.push(Line::from(Span::styled("Or paste its code", theme.brand())));
            let used = lines.len() as u16;
            frame.render_widget(Paragraph::new(lines), body);
            let boxed = Rect { y: body.y + used, height: 3, ..body };
            if boxed.bottom() <= body.bottom() {
                let look = BoxLook { label: "Code", secret: false, focused: true, placeholder: "wmpass-pair:1:…  (paste with your terminal's paste keys)" };
                if let Some(at) = text_box(frame, boxed, theme, &link.code, &look) {
                    frame.set_cursor_position(at);
                }
            }
            keys.extend([("↑↓", "pick"), ("Enter", "send"), ("Esc", "stop")]);
        }
        Stage::Busy(what) => {
            let lines = vec![Line::default(), Line::from(Span::styled(format!("{} {what}", link.spinner()), theme.brand())).centered()];
            frame.render_widget(Paragraph::new(lines), body);
            keys.push(("Esc", "stop"));
        }
        Stage::Digits { code, peer } => {
            let mut lines = vec![
                Line::default(),
                Line::from(Span::styled("Do both screens show these six digits?", Style::new().fg(theme.text).add_modifier(Modifier::BOLD))).centered(),
                Line::default(),
            ];
            if body.width >= 60 && body.height >= 14 {
                lines.extend(big_digits(code, theme.accent));
            } else {
                lines.push(Line::from(Span::styled(crate::join::spaced(code), Style::new().fg(theme.accent).add_modifier(Modifier::BOLD))).centered());
            }
            lines.push(Line::default());
            lines.push(Line::from(Span::styled(format!("The other device is {peer}"), theme.dim())).centered());
            lines.push(Line::default());
            let used = lines.len() as u16;
            frame.render_widget(Paragraph::new(lines), body);
            if used < body.height {
                let row = Rect { y: body.y + used, height: 1, ..body };
                buttons(frame, row, theme, &[('y', "They match", Some(theme.primary)), ('n', "They differ", Some(theme.danger))], Alignment::Center);
            }
            keys.extend([("y", "match"), ("n", "differ"), ("Esc", "stop")]);
        }
        Stage::Received { path, from } => {
            let lines = vec![
                Line::default(),
                Line::from(Span::styled("✓ Your vault is here", Style::new().fg(theme.ok).add_modifier(Modifier::BOLD))).centered(),
                Line::default(),
                Line::from(Span::styled(format!("It came from {from}, and is kept in {}.", path.display()), Style::new().fg(theme.text))).centered(),
                Line::from(Span::styled("The two are paired. Unlock it with the vault's master password.", theme.dim())).centered(),
            ];
            frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), body);
            keys.push(("Enter", "unlock it"));
        }
        Stage::Sent { to } => {
            let lines = vec![
                Line::default(),
                Line::from(Span::styled(format!("✓ Sent to {to}"), Style::new().fg(theme.ok).add_modifier(Modifier::BOLD))).centered(),
                Line::default(),
                Line::from(Span::styled("Unlock it there with this vault's master password.", Style::new().fg(theme.text))).centered(),
            ];
            frame.render_widget(Paragraph::new(lines), body);
            keys.push(("Enter", "done"));
        }
        Stage::Failed(problem) => {
            let lines = vec![
                Line::default(),
                Line::from(Span::styled(format!("✕ {problem}"), Style::new().fg(theme.danger))).centered(),
            ];
            frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), body);
            keys.extend([("r", "try again"), ("Esc", "close")]);
        }
    }
    hint_bar(frame, foot, theme, &keys, Alignment::Left);
}
