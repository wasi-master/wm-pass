//! The parts every screen is drawn with: text cut to fit, pills and keys, switches, bars, big
//! digits, panes and the cards popups sit on.
//!
//! A theme with shades tells its parts apart with them. A flat one, with the terminal's own
//! colours or none, has lines drawn around its panes instead, and the parts here know which.

use ratatui::buffer::Buffer;
use ratatui::layout::{Margin, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph};
use ratatui::Frame;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::theme::{Theme, mix};

/// The columns `s` takes.
pub fn width(s: &str) -> usize {
    s.width()
}

/// `s` cut to `room` columns, with "…" where it was cut.
pub fn fit(s: &str, room: usize) -> String {
    if width(s) <= room {
        return s.to_owned();
    }
    let mut out = String::new();
    let mut used = 1;
    for ch in s.chars() {
        used += ch.width().unwrap_or(0);
        if used > room {
            break;
        }
        out.push(ch);
    }
    if room > 0 {
        out.push('…');
    }
    out
}

/// `s` cut or padded to exactly `room` columns.
pub fn pad(s: &str, room: usize) -> String {
    let cut = fit(s, room);
    let gap = room.saturating_sub(width(&cut));
    cut + &" ".repeat(gap)
}

/// One row of `area`, `down` from its top, or an empty one past its end.
pub fn row(area: Rect, down: u16) -> Rect {
    Rect { y: area.y.saturating_add(down), height: 1, ..area }.intersection(area)
}

/// Gives `area` a ground, keeping what is written on it.
pub fn ground(frame: &mut Frame, area: Rect, colour: Color) {
    frame.buffer_mut().set_style(area, Style::new().bg(colour));
}

/// A line down the left edge of `area`.
pub fn edge(frame: &mut Frame, area: Rect, colour: Color) {
    if area.width == 0 {
        return;
    }
    for y in area.top()..area.bottom() {
        if let Some(cell) = frame.buffer_mut().cell_mut((area.x, y)) {
            cell.set_symbol("▎").set_fg(colour);
        }
    }
}

/// A word on its own ground, with round ends where the font has them.
pub fn pill<'a>(theme: &Theme, text: &str, fg: Color, bg: Color) -> Vec<Span<'a>> {
    let style = Style::new().fg(fg).add_modifier(Modifier::BOLD);
    if theme.colourless() {
        return vec![Span::styled(format!(" {text} "), style.add_modifier(Modifier::REVERSED))];
    }
    if !theme.g.nerd || theme.flat() {
        return vec![Span::styled(format!(" {text} "), style.bg(bg))];
    }
    vec![
        Span::styled("\u{e0b6}", Style::new().fg(bg)),
        Span::styled(text.to_owned(), style.bg(bg)),
        Span::styled("\u{e0b4}", Style::new().fg(bg)),
    ]
}

/// A pill at full strength, for what is picked or wants an answer.
pub fn strong_pill<'a>(theme: &Theme, text: &str, colour: Color) -> Vec<Span<'a>> {
    pill(theme, text, theme.on(colour), colour)
}

/// A quiet pill on `under`, for a tag or a folder.
pub fn soft_pill<'a>(theme: &Theme, text: &str, colour: Color, under: Color) -> Vec<Span<'a>> {
    if theme.colourless() {
        return vec![Span::raw(format!("[{text}]"))];
    }
    if theme.flat() {
        return vec![Span::styled(format!("[{text}]"), Style::new().fg(colour))];
    }
    let bg = theme.tint(under, colour, 0.2);
    pill(theme, text, mix(colour, theme.text, 0.45), bg)
}

/// A key as the key on a keyboard, for hints.
fn key_cap<'a>(theme: &Theme, name: &str, under: Color) -> Vec<Span<'a>> {
    let name = match name {
        "Enter" => "↵",
        "Esc" => "esc",
        "Tab" => "tab",
        "Space" => "space",
        other => other,
    };
    if theme.flat() {
        return vec![Span::styled(name.to_owned(), theme.key())];
    }
    pill(theme, name, theme.text, mix(under, theme.text, 0.16))
}

/// A key and what it does. Set close, the key has no cap around it, which takes less room.
pub fn hint<'a>(theme: &Theme, key: &str, what: &str, under: Color, close: bool) -> Vec<Span<'a>> {
    let mut spans = if close { vec![Span::styled(key.to_owned(), theme.key())] } else { key_cap(theme, key, under) };
    if !what.is_empty() {
        spans.push(Span::styled(format!(" {what}"), theme.dim()));
    }
    spans
}

/// On or off, as a switch that also shows which by where its knob is.
pub fn switch<'a>(theme: &Theme, on: bool, under: Color) -> Vec<Span<'a>> {
    if theme.flat() {
        return vec![if on { Span::styled("● on ", theme.brand()) } else { Span::styled("○ off", theme.faint()) }];
    }
    let mut spans = match (theme.g.nerd, on) {
        (true, true) => pill(theme, "  ●", theme.on(theme.primary), theme.primary),
        (true, false) => pill(theme, "●  ", theme.mid, mix(under, theme.text, 0.2)),
        // Without round ends, switches one under another would run together, so theirs are thin.
        (false, true) => vec![Span::styled("━━━●", theme.brand())],
        (false, false) => vec![Span::styled("●", theme.dim()), Span::styled("━━━", Style::new().fg(theme.line))],
    };
    spans.push(Span::styled(if on { " on " } else { " off" }, if on { theme.body() } else { theme.faint() }));
    spans
}

/// A thin bar of `width` cells, `ratio` of it filled.
pub fn bar<'a>(width: u16, ratio: f64, filled: Color, theme: &Theme) -> Vec<Span<'a>> {
    let cells = usize::from(width);
    let full = ((ratio.clamp(0.0, 1.0) * cells as f64).round() as usize).min(cells);
    let track = if theme.flat() { "─" } else { "━" };
    vec![
        Span::styled("━".repeat(full), Style::new().fg(filled)),
        Span::styled(track.repeat(cells - full), Style::new().fg(theme.line)),
    ]
}

/// Digits three cells wide and five half rows tall.
const DIGITS: [[u8; 5]; 10] = [
    [0b111, 0b101, 0b101, 0b101, 0b111],
    [0b010, 0b110, 0b010, 0b010, 0b111],
    [0b111, 0b001, 0b111, 0b100, 0b111],
    [0b111, 0b001, 0b111, 0b001, 0b111],
    [0b101, 0b101, 0b111, 0b001, 0b001],
    [0b111, 0b100, 0b111, 0b001, 0b111],
    [0b111, 0b100, 0b111, 0b101, 0b111],
    [0b111, 0b001, 0b001, 0b010, 0b010],
    [0b111, 0b101, 0b111, 0b101, 0b111],
    [0b111, 0b101, 0b111, 0b001, 0b111],
];

/// A number three rows tall, split in two halves when it is a code's length. `None` when it is
/// not all digits, or on a theme for screen readers, which could not read it.
pub fn big_number<'a>(number: &str, colour: Color, theme: &Theme) -> Option<Vec<Line<'a>>> {
    big_code(number, true, colour, theme)
}

/// [`big_number`], with a gap in the middle of a long one if `groups`.
pub fn big_code<'a>(number: &str, groups: bool, colour: Color, theme: &Theme) -> Option<Vec<Line<'a>>> {
    let digits: Option<Vec<usize>> = number.chars().map(|ch| ch.to_digit(10).map(|d| d as usize)).collect();
    let digits = digits.filter(|d| !d.is_empty() && !theme.colourless())?;
    let split = if groups && digits.len() >= 6 && digits.len().is_multiple_of(2) { digits.len() / 2 } else { 0 };
    let lit = |digit: usize, half: usize, column: usize| half > 0 && DIGITS[digit][half - 1] >> (2 - column) & 1 == 1;
    let lines = (0..3).map(|row| {
        let mut text = String::new();
        for (n, digit) in digits.iter().enumerate() {
            if n > 0 {
                text.push_str(if n == split { "   " } else { " " });
            }
            for column in 0..3 {
                text.push(match (lit(*digit, row * 2, column), lit(*digit, row * 2 + 1, column)) {
                    (true, true) => '█',
                    (true, false) => '▀',
                    (false, true) => '▄',
                    (false, false) => ' ',
                });
            }
        }
        Line::from(Span::styled(text, Style::new().fg(colour)))
    });
    Some(lines.collect())
}

/// How a pane looks.
pub struct PaneLook<'a> {
    pub title: Line<'a>,
    /// Across from the title.
    pub note: Line<'a>,
    /// Its ground, where the theme has shades.
    pub shade: Color,
    pub focused: bool,
}

/// Draws a pane with its title; answers the room inside.
pub fn pane(frame: &mut Frame, area: Rect, theme: &Theme, look: PaneLook<'_>) -> Rect {
    let PaneLook { title, note, shade, focused } = look;
    if theme.flat() {
        let around = |line: Line<'_>| {
            let mut spans = vec![Span::raw(" ")];
            spans.extend(line.spans.into_iter().map(|s| Span::styled(s.content.into_owned(), s.style)));
            spans.push(Span::raw(" "));
            Line::from(spans)
        };
        let mut block = Block::bordered().border_type(BorderType::Rounded).border_style(theme.border(focused));
        if title.width() > 0 {
            block = block.title(around(title));
        }
        if note.width() > 0 {
            block = block.title_bottom(around(note).right_aligned());
        }
        let inner = block.inner(area);
        frame.render_widget(block, area);
        return inner.inner(Margin::new(1, 0));
    }
    ground(frame, area, shade);
    // A pane on the page's own ground lines up with the page; one on a shade has room around it.
    let own = shade != theme.bg;
    let roomy = area.height >= 14;
    let across = if own { 2 } else { 0 };
    let inner = area.inner(Margin::new(across.min(area.width / 2), u16::from(own && roomy)));
    if title.width() == 0 && note.width() == 0 {
        return inner;
    }
    let head = row(inner, 0);
    let note_w = note.width() as u16;
    let room = head.width.saturating_sub(title.width() as u16 + 2);
    frame.render_widget(Paragraph::new(title), head);
    if note_w > 0 && note_w <= room {
        frame.render_widget(Paragraph::new(note), Rect { x: head.right() - note_w, width: note_w, ..head });
    }
    let used = (1 + u16::from(roomy)).min(inner.height);
    Rect { y: inner.y + used, height: inner.height - used, ..inner }
}

/// A title for a pane, brighter when it has the keyboard.
pub fn pane_title<'a>(theme: &Theme, text: impl Into<String>, focused: bool) -> Span<'a> {
    Span::styled(text.into(), if focused { theme.brand() } else if theme.flat() { theme.dim() } else { theme.title() })
}

/// Shades the top of `area` with `colour`, fading into the ground that is there. Only where
/// colours can be moved between smoothly.
pub fn glow(frame: &mut Frame, area: Rect, theme: &Theme, colour: Color, rows: u16) {
    if !theme.smooth() || rows == 0 {
        return;
    }
    for down in 0..rows.min(area.height) {
        let t = 1.0 - f32::from(down) / f32::from(rows);
        let line = row(area, down);
        // A row is mostly one colour, and checking that a tint can be read on is not free.
        let mut last = None;
        for x in line.left()..line.right() {
            if let Some(cell) = frame.buffer_mut().cell_mut((x, line.y)) {
                let tinted = match last {
                    Some((bg, tinted)) if bg == cell.bg => tinted,
                    _ => theme.tint(cell.bg, colour, 0.22 * t),
                };
                last = Some((cell.bg, tinted));
                cell.set_bg(tinted);
            }
        }
    }
}

/// A popup's card, with its title; answers the room inside. One as big as the screen has no
/// shadow to throw.
pub fn card(frame: &mut Frame, rect: Rect, theme: &Theme, title: &str, colour: Color) -> Rect {
    let whole = rect == frame.area();
    if theme.flat() {
        frame.render_widget(Clear, rect);
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(Style::new().fg(colour))
            .title(Span::styled(format!(" {title} "), Style::new().fg(colour).add_modifier(Modifier::BOLD)));
        let inner = block.inner(rect).inner(Margin::new(1, 0));
        frame.render_widget(block, rect);
        return inner;
    }
    if !whole {
        shadow(frame.buffer_mut(), rect, theme);
    }
    frame.render_widget(Clear, rect);
    let shade = if whole { theme.bg } else { theme.raised };
    frame.render_widget(Block::new().style(Style::new().bg(shade).fg(theme.text)), rect);
    let (across, down) = pads(rect);
    // No further than the title, or a picked row under it would be lost in it.
    glow(frame, rect, theme, colour, 1 + down * 2);
    let inner = rect.inner(Margin::new(across, down));
    let head = row(inner, 0);
    frame.render_widget(Paragraph::new(Span::styled(fit(title, usize::from(head.width)), theme.title())), head);
    let used = (1 + down).min(inner.height);
    Rect { y: inner.y + used, height: inner.height - used, ..inner }
}

/// The room a card leaves inside its edges.
fn pads(rect: Rect) -> (u16, u16) {
    (if rect.width > 44 { 3 } else { 1 }, u16::from(rect.height >= 8))
}

/// How many more rows a card takes than a box with lines around it would.
pub fn card_extra(theme: &Theme) -> u16 {
    if theme.flat() { 0 } else { 2 }
}

fn shadow(buf: &mut Buffer, rect: Rect, theme: &Theme) {
    let depth = if theme.light() { 0.25 } else { 0.55 };
    let black = Color::Rgb(0, 0, 0);
    let under = Rect { x: rect.x.saturating_add(2), y: rect.y.saturating_add(1), ..rect }.intersection(buf.area);
    for at in under.positions() {
        let cell = &mut buf[at];
        cell.fg = mix(cell.fg, black, depth);
        cell.bg = mix(cell.bg, black, depth);
    }
}

/// A scroll bar down the right edge of `area`, when there is more than fits: `first` of `total`
/// is at the top, with room for `fits`.
pub fn scrollbar(frame: &mut Frame, area: Rect, theme: &Theme, first: usize, fits: usize, total: usize) {
    if total <= fits || area.height == 0 || area.width == 0 {
        return;
    }
    let height = usize::from(area.height);
    let size = (height * fits / total).clamp(1, height);
    let start = ((height - size) * first.min(total - fits)).div_ceil(total - fits);
    for down in 0..height {
        let on = (start..start + size).contains(&down);
        if let Some(cell) = frame.buffer_mut().cell_mut((area.right() - 1, area.y + down as u16)) {
            cell.set_symbol(if on { "▐" } else { " " }).set_fg(if on { theme.low } else { theme.line });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{ANSI, NIGHT, PLAIN};

    #[test]
    fn text_is_cut_and_padded_by_the_columns_it_takes() {
        assert_eq!(fit("GitHub", 6), "GitHub");
        assert_eq!(fit("GitHub", 4), "Git…");
        assert_eq!(fit("日本語", 4), "日…");
        assert_eq!(fit("日本語", 6), "日本語");
        assert_eq!(fit("abc", 1), "…");
        assert_eq!(fit("abc", 0), "");
        for text in ["", "a", "日本語ショップ", "GitHub"] {
            for room in 0..16 {
                assert_eq!(width(&pad(text, room)), room, "{text} in {room}");
            }
        }
    }

    #[test]
    fn bars_are_always_as_wide_as_asked() {
        for theme in [NIGHT, ANSI] {
            for cells in [0, 1, 7, 30] {
                for step in 0..=20 {
                    let spans = bar(cells, f64::from(step) / 20.0, theme.primary, &theme);
                    assert_eq!(spans.iter().map(Span::width).sum::<usize>(), usize::from(cells));
                }
            }
        }
    }

    #[test]
    fn big_numbers_are_for_digits_and_for_eyes() {
        let code = big_number("123456", NIGHT.primary, &NIGHT).expect("digits");
        assert_eq!(code.len(), 3);
        assert!(code.iter().all(|l| l.width() == 6 * 3 + 4 + 3));
        assert!(big_number("7KQ4B", NIGHT.primary, &NIGHT).is_none(), "a Steam code has letters");
        assert!(big_number("", NIGHT.primary, &NIGHT).is_none());
        assert!(big_number("123456", PLAIN.primary, &PLAIN).is_none());
        // Every digit looks like no other.
        let drawn: Vec<String> = (0..10)
            .map(|d| big_number(&d.to_string(), NIGHT.primary, &NIGHT).expect("digit").iter().map(ToString::to_string).collect())
            .collect();
        for (n, one) in drawn.iter().enumerate() {
            assert!(!drawn[..n].contains(one), "{n}");
        }
    }

    #[test]
    fn rows_stay_inside_their_area() {
        let area = Rect::new(2, 3, 10, 2);
        assert_eq!(row(area, 1), Rect::new(2, 4, 10, 1));
        assert_eq!(row(area, 2).height, 0);
    }
}
