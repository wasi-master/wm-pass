//! The app driven by keys and drawn into a buffer, as a person would see it.

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde_json::json;

use crate::app::{App, Overlay, Screen};
use crate::link::{LinkUi, Role, Stage};
use crate::engine;

const PASSWORD: &str = "Tr0ub4dor-and-3-horses";

fn vault(dir: &std::path::Path) -> Box<engine::Engine> {
    let mut engine = engine::create(&dir.join("t.wmvault"), "Personal", b"master-pw", 3).expect("create");
    let mut plain = serde_json::Map::new();
    plain.insert("username".into(), json!("octo"));
    let id = engine.create("login", "GitHub", &plain, &[json!({"Domain": "github.com"})]).expect("login");
    engine.set_secret(&id, "password", PASSWORD.as_bytes()).expect("password");
    engine.set_otp(&id, Some(b"otpauth://totp/GitHub:octo?secret=JBSWY3DPEHPK3PXP&issuer=GitHub"), None).expect("otp");
    engine.set_common(&id, json!({"tags": ["dev"], "favourite": true})).expect("tags");
    engine.create("note", "Wi-Fi at home", &serde_json::Map::new(), &[]).expect("note");
    Box::new(engine)
}

fn screen(app: &mut App, width: u16, height: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("terminal");
    terminal.draw(|frame| crate::draw::draw(frame, app)).expect("draw");
    let buffer = terminal.backend().buffer();
    let mut out = String::new();
    for y in 0..buffer.area.height {
        for x in 0..buffer.area.width {
            out.push_str(buffer[(x, y)].symbol());
        }
        out.push('\n');
    }
    out
}

fn press(app: &mut App, code: KeyCode) {
    app.key_for_test(KeyEvent::new(code, KeyModifiers::NONE));
}

fn ctrl(app: &mut App, ch: char) {
    app.key_for_test(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::CONTROL));
}

fn typed(app: &mut App, text: &str) {
    for ch in text.chars() {
        press(app, KeyCode::Char(ch));
    }
}

#[test]
fn a_secret_shows_only_when_asked_and_hides_on_lock() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    let shown = screen(&mut app, 140, 40);
    assert!(shown.contains("GitHub") && shown.contains("Wi-Fi at home"), "{shown}");
    assert!(shown.contains("octo"));
    assert!(!shown.contains(PASSWORD), "a password is never drawn unasked");

    // The list is sorted by title, so GitHub is first and picked.
    press(&mut app, KeyCode::Char('r'));
    let revealed = screen(&mut app, 140, 40);
    assert!(revealed.contains(PASSWORD), "{revealed}");
    press(&mut app, KeyCode::Char('r'));
    assert!(!screen(&mut app, 140, 40).contains(PASSWORD), "r hides it again");

    press(&mut app, KeyCode::Char('r'));
    ctrl(&mut app, 'l');
    assert!(matches!(app.screen, Screen::Door(_)));
    let door = screen(&mut app, 140, 40);
    assert!(!door.contains(PASSWORD) && !door.contains("GitHub"));
    assert!(door.contains("Unlock t.wmvault"), "{door}");
}

#[test]
fn every_tab_and_size_draws() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    for tab in ['1', '2', '3', '4', '5'] {
        press(&mut app, KeyCode::Char(tab));
        for (w, h) in [(160, 48), (100, 30), (70, 24), (44, 14), (30, 8)] {
            let shown = screen(&mut app, w, h);
            assert!(!shown.contains(PASSWORD), "tab {tab} at {w}x{h}");
        }
    }
    press(&mut app, KeyCode::Char('2'));
    let codes = screen(&mut app, 120, 30);
    assert!(codes.contains("GitHub") && codes.contains("octo"), "{codes}");
    press(&mut app, KeyCode::Char('3'));
    let generator = screen(&mut app, 120, 30);
    assert!(generator.contains("bits"), "{generator}");
    press(&mut app, KeyCode::Char('?'));
    assert!(screen(&mut app, 120, 40).contains("copy password"));
}

#[test]
fn a_new_login_from_the_keyboard() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    press(&mut app, KeyCode::Char('n'));
    assert!(matches!(app.overlay, Some(Overlay::Pick { .. })));
    press(&mut app, KeyCode::Enter);
    assert!(matches!(app.overlay, Some(Overlay::Editor(_))));
    typed(&mut app, "Mastodon");
    press(&mut app, KeyCode::Tab);
    typed(&mut app, "me@example.social");
    press(&mut app, KeyCode::Tab);
    ctrl(&mut app, 'g');
    press(&mut app, KeyCode::Tab);
    typed(&mut app, "mastodon.social");
    ctrl(&mut app, 's');
    assert!(app.overlay.is_none(), "saving closes the editor");

    let Screen::Vault(ui) = &mut app.screen else { panic!("locked") };
    let row = ui.current().cloned().expect("picked");
    assert_eq!(row.title, "Mastodon");
    assert_eq!(row.subtitle, "me@example.social");
    assert!(row.has_password, "^G filled the password");
    assert_eq!(row.site.as_deref(), Some("mastodon.social"));

    // It is in the file, not just in memory.
    let path = ui.engine.path().to_owned();
    let engine::Unlock::Opened(mut again, _) = engine::unlock(&path, b"master-pw", None, 4).expect("opens") else {
        panic!("did not open");
    };
    assert_eq!(again.list("mastodon", "").expect("list").len(), 1);
}

#[test]
fn search_trash_and_restore() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    press(&mut app, KeyCode::Char('/'));
    typed(&mut app, "tag:dev");
    press(&mut app, KeyCode::Enter);
    let Screen::Vault(ui) = &app.screen else { panic!("locked") };
    assert_eq!(ui.rows.len(), 1);

    press(&mut app, KeyCode::Char('d'));
    assert!(matches!(app.overlay, Some(Overlay::Confirm { .. })));
    press(&mut app, KeyCode::Char('y'));
    let Screen::Vault(ui) = &mut app.screen else { panic!("locked") };
    assert!(ui.rows.is_empty(), "gone from the list");
    let trash = ui.sections.iter().position(|s| s.query == "trashed").expect("trash");
    ui.search.clear();
    ui.section = trash;
    ui.refresh_list(None);
    assert_eq!(ui.rows.len(), 1);
    press(&mut app, KeyCode::Char('u'));
    let Screen::Vault(ui) = &app.screen else { panic!("locked") };
    assert!(ui.rows.is_empty(), "brought back out of the trash");
    assert_eq!(ui.total, 2);
}

#[test]
fn the_palette_finds_and_runs() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    press(&mut app, KeyCode::Char(':'));
    typed(&mut app, "health");
    press(&mut app, KeyCode::Enter);
    let Screen::Vault(ui) = &app.screen else { panic!("locked") };
    assert_eq!(ui.tab, crate::vault::Tab::Health);
    assert!(ui.health.is_some());
    assert!(screen(&mut app, 120, 30).contains("/ 100"));
}

#[test]
fn the_palette_sets_how_long_the_clipboard_keeps_a_secret() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    assert_eq!(app.prefs.clip_seconds, 60);
    press(&mut app, KeyCode::Char(':'));
    typed(&mut app, "clear the clipboard");
    press(&mut app, KeyCode::Enter);
    assert!(screen(&mut app, 120, 30).contains("Clear the clipboard after"));
    for _ in 0..2 {
        press(&mut app, KeyCode::Backspace);
    }
    typed(&mut app, "45");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.prefs.clip_seconds, 45);
    assert!(screen(&mut app, 120, 30).contains("cleared after 45 seconds"));
}

#[test]
fn nerd_font_icons_from_the_palette() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    assert!(screen(&mut app, 140, 40).contains('◉'), "plain icons by default");
    press(&mut app, KeyCode::Char(':'));
    typed(&mut app, "nerd");
    press(&mut app, KeyCode::Enter);
    let shown = screen(&mut app, 140, 40);
    assert!(shown.contains('\u{f084}') && !shown.contains('◉'), "{shown}");
    app.command(crate::app::Command::Theme);
    assert!(app.theme.g.nerd, "a new theme keeps the icons");
}

#[test]
fn themes_are_tried_before_one_is_kept() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    app.prefs.theme = "night".into();
    ctrl(&mut app, 't');
    let shown = screen(&mut app, 140, 40);
    assert!(shown.contains("Night") && shown.contains("Tokyo Night") && shown.contains("No color"), "{shown}");
    press(&mut app, KeyCode::Down);
    assert_eq!((app.theme.name, app.prefs.theme.as_str()), ("day", "night"), "only looked at");
    screen(&mut app, 140, 40);
    press(&mut app, KeyCode::Esc);
    assert!(app.overlay.is_none());
    assert_eq!(app.theme.name, "night", "Esc goes back");

    ctrl(&mut app, 't');
    press(&mut app, KeyCode::End);
    press(&mut app, KeyCode::Enter);
    assert!(app.overlay.is_none());
    assert_eq!((app.theme.name, app.prefs.theme.as_str()), ("plain", "plain"));

    // Locking with the list open goes back too.
    app.prefs.theme = "night".into();
    ctrl(&mut app, 't');
    press(&mut app, KeyCode::Up);
    app.lock("");
    assert_eq!(app.theme.name, "night");
}

#[test]
fn every_screen_draws_in_every_theme() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    for theme in crate::theme::ALL {
        for truecolor in [true, false] {
            app.theme = theme.ready(truecolor);
            app.theme.g.nerd = truecolor;
            let sizes: &[(u16, u16)] = if truecolor { &[(150, 44), (80, 24)] } else { &[(112, 30), (40, 12)] };
            for &(w, h) in sizes {
                for tab in ['2', '3', '4', '5', '1'] {
                    press(&mut app, KeyCode::Char(tab));
                    assert!(!screen(&mut app, w, h).contains(PASSWORD));
                }
                for open in ['?', ':', 'n', 'e', 'd'] {
                    press(&mut app, KeyCode::Char(open));
                    assert!(app.overlay.is_some(), "{open}");
                    screen(&mut app, w, h);
                    press(&mut app, KeyCode::Esc);
                    assert!(app.overlay.is_none(), "{open}");
                }
            }
        }
    }
}

#[test]
fn no_colour_means_none() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    app.theme = crate::theme::PLAIN;
    app.say(crate::app::Level::Warn, "Careful");
    for keys in ["1", "2", "3", "4", "5", "1?"] {
        for key in keys.chars() {
            press(&mut app, KeyCode::Char(key));
        }
        let mut terminal = Terminal::new(TestBackend::new(150, 44)).expect("terminal");
        terminal.draw(|frame| crate::draw::draw(frame, &mut app)).expect("draw");
        let reset = ratatui::style::Color::Reset;
        for cell in terminal.backend().buffer().content() {
            assert_eq!((cell.fg, cell.bg), (reset, reset), "{keys}: {:?}", cell.symbol());
        }
    }
}

#[test]
fn a_code_is_shown_in_digits_a_screen_reader_can_read_without_colour() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    press(&mut app, KeyCode::Char('2'));
    let Screen::Vault(ui) = &app.screen else { panic!("locked") };
    let code = ui.codes[0].code.as_ref().expect("code").as_str().to_owned();
    let spaced = format!("{} {}", &code[..3], &code[3..]);
    assert!(!screen(&mut app, 140, 40).contains(&spaced), "big digits where there is room");
    app.theme = crate::theme::PLAIN;
    assert!(screen(&mut app, 140, 40).contains(&spaced));
}

#[test]
fn the_sidebar_is_beside_every_tab_and_leads_back_to_the_items() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    press(&mut app, KeyCode::Char('4'));
    let shown = screen(&mut app, 140, 40);
    assert!(shown.contains("Locks in"), "{shown}");
    let (x, y) = find(&shown, "Notes");
    click(&mut app, x, y);
    let Screen::Vault(ui) = &app.screen else { panic!("locked") };
    assert_eq!((ui.tab, ui.rows.len()), (crate::vault::Tab::Items, 1));
    assert_eq!(ui.rows[0].title, "Wi-Fi at home");
    // Without room for it, the countdown is along the top.
    assert!(!screen(&mut app, 100, 30).contains("Locks in"));
}

#[test]
fn the_keys_scroll_where_they_do_not_fit() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    press(&mut app, KeyCode::Char('?'));
    assert!(!screen(&mut app, 70, 24).contains("Health: ignore"));
    for _ in 0..200 {
        press(&mut app, KeyCode::Down);
    }
    let last = screen(&mut app, 70, 24);
    assert!(last.contains("Settings: change, open"), "{last}");
    press(&mut app, KeyCode::Up);
    assert_ne!(screen(&mut app, 70, 24), last, "one step back moves at once");
}

/// Run with `cargo test --release -p wmpass-tui frame_times -- --ignored --nocapture`.
#[test]
#[ignore = "prints timings to look at"]
fn frame_times() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    let mut terminal = Terminal::new(TestBackend::new(200, 60)).expect("terminal");
    for keys in ["1", "2", "3", "4", "5", "1e"] {
        for key in keys.chars() {
            press(&mut app, KeyCode::Char(key));
        }
        let start = std::time::Instant::now();
        for _ in 0..100 {
            terminal.draw(|frame| crate::draw::draw(frame, &mut app)).expect("draw");
        }
        println!("{keys}: {:?} a frame", start.elapsed() / 100);
    }
}

#[test]
fn a_small_terminal_still_offers_every_way_in() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    app.lock("");
    let shown = screen(&mut app, 80, 24);
    for words in ["unlock", "new vault", "from another device", "from a backup", "key file", "recovery shares", "quit"] {
        assert!(shown.contains(words), "{words}\n{shown}");
    }
}

#[test]
fn a_shown_password_can_be_read_whole_in_the_sixteen_colours() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    app.theme = crate::theme::ANSI;
    press(&mut app, KeyCode::Char('l'));
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Char('r'));
    let shown = screen(&mut app, 140, 40);
    let (x, y) = find(&shown, PASSWORD);
    let mut terminal = Terminal::new(TestBackend::new(140, 40)).expect("terminal");
    terminal.draw(|frame| crate::draw::draw(frame, &mut app)).expect("draw");
    use ratatui::style::Color;
    for n in 0..PASSWORD.len() as u16 {
        let cell = &terminal.backend().buffer()[(x + n, y)];
        assert_eq!(cell.bg, Color::DarkGray, "the row is the picked one");
        assert!(!matches!(cell.fg, Color::DarkGray | Color::Blue | Color::Cyan | Color::Black), "{} is {:?}", cell.symbol(), cell.fg);
    }
}

#[test]
fn a_long_value_goes_on_over_more_lines() {
    let dir = tempfile::tempdir().expect("dir");
    let mut engine = vault(dir.path());
    let id = engine.create("login", "Aardvark", &serde_json::Map::new(), &[]).expect("login");
    let long = "Aa1-".repeat(40) + "end!";
    engine.set_secret(&id, "password", long.as_bytes()).expect("password");
    let mut app = App::over(engine);
    press(&mut app, KeyCode::Char('r'));
    let shown = screen(&mut app, 140, 40);
    assert!(shown.contains("end!"), "{shown}");
}

#[test]
fn editing_leaves_secrets_alone_unless_typed() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    press(&mut app, KeyCode::Char('e'));
    let Some(Overlay::Editor(editor)) = &app.overlay else { panic!("no editor") };
    assert!(editor.rows.iter().filter(|r| r.secret).all(|r| r.value.is_empty()), "no secret is loaded to edit a title");
    ctrl(&mut app, 'e');
    typed(&mut app, " Enterprise");
    ctrl(&mut app, 's');
    let Screen::Vault(ui) = &mut app.screen else { panic!("locked") };
    let id = ui.current_id().expect("picked");
    assert_eq!(ui.current().expect("row").title, "GitHub Enterprise");
    let password = ui.engine.reveal(&engine::Secret::Field("password".into()), &id).expect("reveal");
    assert_eq!(password.as_str(), PASSWORD);
    assert!(ui.detail.as_ref().expect("detail").history.is_empty(), "no revision for an untouched password");
}

/// Writes each screen as a coloured HTML page, for looking at the design without a terminal.
/// Run with `WMPASS_TUI_SNAPSHOTS=<dir> cargo test -p wmpass-tui snapshots -- --ignored`.
#[test]
#[ignore = "writes files; run by hand"]
fn snapshots() {
    use ratatui::style::{Color, Modifier};
    let Some(out) = std::env::var_os("WMPASS_TUI_SNAPSHOTS").map(std::path::PathBuf::from) else { return };
    std::fs::create_dir_all(&out).expect("dir");
    let colour = |c: Color, fallback: &str| match c {
        Color::Rgb(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
        _ => fallback.to_owned(),
    };
    let html = |app: &mut App, w: u16, h: u16| -> String {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).expect("terminal");
        terminal.draw(|frame| crate::draw::draw(frame, app)).expect("draw");
        let buffer = terminal.backend().buffer();
        let mut page = String::from("<html><head><meta charset=\"utf-8\"></head><body style=\"margin:0;background:#0E1513\"><pre style=\"font:14px/1.25 'FiraCode Nerd Font Mono','FiraCode Nerd Font','JetBrains Mono',Menlo,monospace;margin:12px\">");
        for y in 0..h {
            for x in 0..w {
                let cell = &buffer[(x, y)];
                let bold = if cell.modifier.contains(Modifier::BOLD) { "font-weight:bold;" } else { "" };
                let symbol = match cell.symbol() {
                    "<" => "&lt;",
                    ">" => "&gt;",
                    "&" => "&amp;",
                    other => other,
                };
                page.push_str(&format!(
                    "<span style=\"color:{};background:{};{bold}\">{symbol}</span>",
                    colour(cell.fg, "#DDE4E1"),
                    colour(cell.bg, "#0E1513"),
                ));
            }
            page.push('\n');
        }
        page.push_str("</pre></body></html>");
        page
    };
    let dir = tempfile::tempdir().expect("dir");
    let mut engine = vault(dir.path());
    for (title, user, site) in [("Proton Mail", "me@proton.me", "proton.me"), ("Amazon", "shopper@example.com", "amazon.com"), ("Bank of Somewhere", "acct-1234", "bank.example")] {
        let mut plain = serde_json::Map::new();
        plain.insert("username".into(), json!(user));
        let id = engine.create("login", title, &plain, &[json!({"Domain": site})]).expect("login");
        engine.set_secret(&id, "password", b"password1").expect("weak");
    }
    let mut plain = serde_json::Map::new();
    plain.insert("holder".into(), json!("Ada Lovelace"));
    plain.insert("issuer".into(), json!("Visa"));
    let card = engine.create("card", "Travel card", &plain, &[]).expect("card");
    engine.set_secret(&card, "number", b"4111111111111111").expect("number");
    let mut app = App::over(engine);
    std::fs::write(out.join("items.html"), html(&mut app, 150, 40)).expect("write");
    press(&mut app, KeyCode::Char('l'));
    press(&mut app, KeyCode::Char('r'));
    std::fs::write(out.join("detail.html"), html(&mut app, 150, 40)).expect("write");
    press(&mut app, KeyCode::Char('2'));
    std::fs::write(out.join("codes.html"), html(&mut app, 150, 40)).expect("write");
    press(&mut app, KeyCode::Char('3'));
    std::fs::write(out.join("generator.html"), html(&mut app, 150, 40)).expect("write");
    press(&mut app, KeyCode::Char('4'));
    std::fs::write(out.join("health.html"), html(&mut app, 150, 40)).expect("write");
    press(&mut app, KeyCode::Char('5'));
    std::fs::write(out.join("settings.html"), html(&mut app, 150, 40)).expect("write");
    std::fs::write(out.join("settings-narrow.html"), html(&mut app, 80, 30)).expect("write");
    press(&mut app, KeyCode::Char('1'));
    press(&mut app, KeyCode::Char('e'));
    std::fs::write(out.join("editor.html"), html(&mut app, 150, 40)).expect("write");
    ctrl(&mut app, 'n');
    typed(&mut app, "Recovery email");
    press(&mut app, KeyCode::Tab);
    typed(&mut app, "backup@example.com");
    std::fs::write(out.join("editor-custom.html"), html(&mut app, 150, 40)).expect("write");
    {
        let Some(Overlay::Editor(editor)) = &mut app.overlay else { panic!("no editor") };
        editor.at = editor.rows.iter().position(|r| r.key == "password").expect("password");
    }
    typed(&mut app, "x");
    std::fs::write(out.join("editor-password.html"), html(&mut app, 150, 40)).expect("write");
    press(&mut app, KeyCode::Esc);
    std::fs::write(out.join("editor-discard.html"), html(&mut app, 150, 40)).expect("write");
    press(&mut app, KeyCode::Char('y'));
    press(&mut app, KeyCode::Char(':'));
    std::fs::write(out.join("palette.html"), html(&mut app, 150, 40)).expect("write");
    press(&mut app, KeyCode::Esc);
    std::fs::write(out.join("narrow.html"), html(&mut app, 70, 30)).expect("write");
    app.theme.g.nerd = true;
    std::fs::write(out.join("nerd.html"), html(&mut app, 150, 40)).expect("write");
    app.theme.g.nerd = false;
    ctrl(&mut app, 'l');
    std::fs::write(out.join("door.html"), html(&mut app, 150, 40)).expect("write");
}

fn click(app: &mut App, x: u16, y: u16) {
    use ratatui::crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    app.mouse_for_test(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: x, row: y, modifiers: KeyModifiers::NONE });
}

/// Where a piece of text was drawn.
fn find(shown: &str, text: &str) -> (u16, u16) {
    for (y, line) in shown.lines().enumerate() {
        if let Some(at) = line.find(text) {
            return (line[..at].chars().count() as u16, y as u16);
        }
    }
    panic!("{text} is not on screen:\n{shown}");
}

#[test]
fn the_join_code_draws_in_solid_cells_that_scan() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    let code = "wmpass-pair:1:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA:1800000000000:MTkyLjE2OC4xLjQ6NTEyMzQ".to_owned();
    app.overlay = Some(Overlay::Link(Box::new(LinkUi::at_stage(
        Role::Receive,
        Stage::Waiting { code: Some(code.clone()), address: Some("192.168.1.4:51234".into()) },
    ))));
    let mut terminal = Terminal::new(TestBackend::new(200, 60)).expect("terminal");
    terminal.draw(|frame| crate::draw::draw(frame, &mut app)).expect("draw");
    let buffer = terminal.backend().buffer();
    let (black, white) = (ratatui::style::Color::Indexed(16), ratatui::style::Color::Indexed(231));
    let mut painted = 0;
    for cell in buffer.content() {
        if cell.bg == black || cell.bg == white {
            painted += 1;
            assert_eq!(cell.symbol(), " ", "a big code paints whole cells, with no half blocks to leave seams");
        }
    }
    let qr = crate::join::Qr::new(&code).expect("qr");
    let side = qr.width + 2 * crate::join::QUIET as usize;
    assert_eq!(painted, side * side * 2);
    let shown = screen(&mut app, 200, 60);
    assert!(shown.contains("Find it on this network"), "the network way is offered too");
    assert!(shown.contains("Paste its code"));
    // Small terminals get the half-block code instead, which still fits.
    let shown = screen(&mut app, 100, 40);
    assert!(shown.contains("▀"));
}

#[test]
fn digits_are_answered_with_a_click() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    app.overlay = Some(Overlay::Link(Box::new(LinkUi::at_stage(
        Role::Send,
        Stage::Digits { code: "123456".into(), peer: "Pixel".into() },
    ))));
    let shown = screen(&mut app, 120, 40);
    assert!(shown.contains("Pixel"));
    let (x, y) = find(&shown, "They differ");
    // With nothing on the network behind it the answer goes nowhere, but the screen moves on.
    click(&mut app, x, y);
    let Some(Overlay::Link(link)) = &app.overlay else { panic!("the screen closed") };
    assert_eq!(link.stage, Stage::Digits { code: "123456".into(), peer: "Pixel".into() });
    // Esc in the hint bar closes it.
    let shown = screen(&mut app, 120, 40);
    let (x, y) = find(&shown, "esc  stop");
    click(&mut app, x, y);
    assert!(app.overlay.is_none());
}

#[test]
fn the_mouse_picks_tabs_rows_and_palette_commands() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    let shown = screen(&mut app, 140, 40);
    let (x, y) = find(&shown, "Wi-Fi at home");
    click(&mut app, x, y);
    let Screen::Vault(ui) = &app.screen else { panic!() };
    assert_eq!(ui.current().map(|r| r.title.as_str()), Some("Wi-Fi at home"));
    let (x, y) = find(&shown, "Generator");
    click(&mut app, x, y);
    let Screen::Vault(ui) = &app.screen else { panic!() };
    assert_eq!(ui.tab, crate::vault::Tab::Generator);
    // The hint bar's keys are buttons.
    press(&mut app, KeyCode::Char(':'));
    typed(&mut app, "go to");
    let shown = screen(&mut app, 140, 40);
    let (x, y) = find(&shown, "Go to Health");
    click(&mut app, x, y);
    assert!(app.overlay.is_none());
    let Screen::Vault(ui) = &app.screen else { panic!() };
    assert_eq!(ui.tab, crate::vault::Tab::Health);
    // A click outside the palette closes it.
    press(&mut app, KeyCode::Char(':'));
    screen(&mut app, 140, 40);
    click(&mut app, 1, 39);
    assert!(app.overlay.is_none());
}

#[test]
#[ignore = "prints a screen to look at"]
fn print_join_screens() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    let code = "wmpass-pair:1:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA:1800000000000:MTkyLjE2OC4xLjQ6NTEyMzQ".to_owned();
    app.overlay = Some(Overlay::Link(Box::new(LinkUi::at_stage(Role::Receive, Stage::Waiting { code: Some(code), address: Some("192.168.1.4:51234".into()) }))));
    println!("{}", screen(&mut app, 150, 45));
    let mut link = LinkUi::at_stage(Role::Send, Stage::Searching);
    link.found = vec!["192.168.1.20:5123".parse().unwrap()];
    app.overlay = Some(Overlay::Link(Box::new(link)));
    println!("{}", screen(&mut app, 110, 30));
    app.overlay = Some(Overlay::Link(Box::new(LinkUi::at_stage(Role::Send, Stage::Digits { code: "482913".into(), peer: "Pixel 9".into() }))));
    println!("{}", screen(&mut app, 110, 30));
    let other = tempfile::tempdir().expect("dir");
    let mut offered = App::over(vault(other.path()));
    offered.command(crate::app::Command::ReceiveItem);
    println!("{}\n{}", screen(&mut offered, 130, 40), screen(&mut offered, 80, 24));
    let offer = handed(&offered);
    app.overlay = None;
    app.command(crate::app::Command::SendItem);
    println!("{}", screen(&mut app, 100, 30));
    typed(&mut app, &offer);
    press(&mut app, KeyCode::Enter);
    println!("{}\n{}", screen(&mut app, 100, 30), screen(&mut app, 200, 65));
}

#[test]
fn health_groups_reused_passwords_ignores_per_check_and_leaves_out_local_logins() {
    let dir = tempfile::tempdir().expect("dir");
    let mut engine = vault(dir.path());
    let mut weak = |title: &str, site: &str| {
        let id = engine.create("login", title, &serde_json::Map::new(), &[json!({"Url": site})]).expect("login");
        engine.set_secret(&id, "password", b"password1").expect("password");
        id
    };
    let mail = weak("Mail", "https://mail.example.com");
    weak("Shop", "https://shop.example.org");
    weak("Router", "http://192.168.1.1");
    let mut app = App::over(engine);
    press(&mut app, KeyCode::Char('4'));

    // Local addresses are left out by default; the reused ones come as one group per password.
    let Screen::Vault(ui) = &mut app.screen else { panic!("locked") };
    assert_eq!(ui.health_ids(0).len(), 2, "the router's login is left out");
    assert!(matches!(&ui.health_lines(1)[0], crate::vault::HealthLine::Heading(text) if text == "2 items share one password"));
    assert_eq!(ui.health_groups(), crate::vault::IGNORED_GROUP, "no Ignored group until something is");
    ui.health_group = 1;
    let reused = screen(&mut app, 140, 30);
    assert!(reused.contains("2 items share one password"), "{reused}");

    // Ignoring one leaves it out of that check only, and lists it under Ignored.
    let Screen::Vault(ui) = &mut app.screen else { panic!("locked") };
    ui.health_group = 0;
    ui.health_at = ui.health_ids(0).iter().position(|id| *id == mail).expect("mail is weak");
    press(&mut app, KeyCode::Char('i'));
    assert_eq!(app.prefs.health_ignored, vec![format!("weak:{mail}")]);
    let Screen::Vault(ui) = &mut app.screen else { panic!("locked") };
    assert!(!ui.health_ids(0).contains(&mail));
    assert!(ui.health_ids(1).contains(&mail), "still reused");
    assert_eq!(ui.health_groups(), crate::vault::HEALTH_GROUPS.len());
    ui.health_group = crate::vault::IGNORED_GROUP;
    ui.health_at = 0;
    let ignored = screen(&mut app, 140, 30);
    assert!(ignored.contains("Mail") && ignored.contains("Weak passwords"), "{ignored}");

    // And it counts again from there.
    press(&mut app, KeyCode::Char('i'));
    assert!(app.prefs.health_ignored.is_empty());
    let Screen::Vault(ui) = &app.screen else { panic!("locked") };
    assert!(ui.health_ids(0).contains(&mail));
    assert!(ui.health_group < crate::vault::IGNORED_GROUP, "the empty Ignored group goes");

    app.command(crate::app::Command::SkipLocal);
    let Screen::Vault(ui) = &app.screen else { panic!("locked") };
    assert_eq!(ui.health_ids(0).len(), 3, "the router's login counts again");
}

#[test]
fn a_login_shows_where_to_change_its_password_only_for_a_listed_site() {
    let dir = tempfile::tempdir().expect("dir");
    let mut engine = vault(dir.path());
    engine.create("login", "23andMe", &serde_json::Map::new(), &[json!({"Domain": "23andme.com"})]).expect("login");
    let mut app = App::over(engine);
    let change = |app: &App| {
        let Screen::Vault(ui) = &app.screen else { panic!("locked") };
        ui.lines.iter().find_map(|line| match line {
            crate::vault::Line::Value { label, text, .. } if label == "Change password" => text.clone(),
            _ => None,
        })
    };
    // GitHub is not on the list, and the terminal asks no site, so no guessed address.
    pick(&mut app, "GitHub");
    let shown = screen(&mut app, 160, 40);
    assert_eq!(change(&app), None, "{shown}");
    pick(&mut app, "23andMe");
    let shown = screen(&mut app, 160, 40);
    assert_eq!(change(&app).as_deref(), Some("https://you.23andme.com/user/edit/password/"), "{shown}");
    assert!(shown.contains("Change password"), "{shown}");
}

/// Picks the row with this title in the list.
fn pick(app: &mut App, title: &str) {
    let Screen::Vault(ui) = &mut app.screen else { panic!("locked") };
    let at = ui.rows.iter().position(|r| r.title == title).expect("row");
    ui.list.select(Some(at));
    ui.load_detail();
}

#[test]
fn apps_show_by_name_and_wifi_shows_its_code() {
    let dir = tempfile::tempdir().expect("dir");
    let mut engine = vault(dir.path());
    engine
        .create("login", "Chat", &serde_json::Map::new(), &[json!({"AndroidApp": {"package": "com.facebook.orca", "cert_sha256": null}})])
        .expect("login");
    let mut plain = serde_json::Map::new();
    plain.insert("ssid".into(), json!("Home"));
    plain.insert("security".into(), json!("wpa"));
    let wifi = engine.create("wifi", "Home network", &plain, &[]).expect("wifi");
    engine.set_secret(&wifi, "password", b"hunter22").expect("password");
    let mut app = App::over(engine);

    pick(&mut app, "Chat");
    let shown = screen(&mut app, 140, 40);
    assert!(shown.contains("Messenger (com.facebook.orca)"), "{shown}");
    press(&mut app, KeyCode::Char('w'));
    assert!(app.overlay.is_none(), "only a Wi-Fi network has a code");

    pick(&mut app, "Home network");
    press(&mut app, KeyCode::Char('w'));
    let Some(Overlay::WifiCode { ssid, qr }) = &app.overlay else { panic!("no code") };
    assert_eq!(ssid, "Home");
    assert_eq!(qr.width, qrcode::QrCode::new(b"WIFI:T:WPA;S:Home;P:hunter22;;").expect("qr").width());
    let shown = screen(&mut app, 160, 60);
    assert!(shown.contains("join the network"), "{shown}");
    assert!(!shown.contains("hunter22"), "the password is only in the code");
    press(&mut app, KeyCode::Esc);
    assert!(app.overlay.is_none());
}

#[test]
fn a_tag_is_renamed_and_deleted_from_the_sidebar() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    let pick_tag = |app: &mut App, tag: &str| {
        let Screen::Vault(ui) = &mut app.screen else { panic!("locked") };
        ui.pane = crate::vault::Pane::Sidebar;
        ui.section = ui.sections.iter().position(|s| s.label == tag && !s.heading).expect("tag in the sidebar");
    };
    pick_tag(&mut app, "dev");
    press(&mut app, KeyCode::Char('R'));
    assert!(matches!(app.overlay, Some(Overlay::Prompt { .. })), "R asks for the new name");
    for _ in 0..3 {
        press(&mut app, KeyCode::Backspace);
    }
    typed(&mut app, "code");
    press(&mut app, KeyCode::Enter);
    let Screen::Vault(ui) = &mut app.screen else { panic!("locked") };
    let row = ui.engine.list("", "title").expect("list").into_iter().find(|r| r.title == "GitHub").expect("row");
    assert_eq!(row.tags, vec!["code".to_owned()]);
    assert!(ui.picked_tag().as_deref() == Some("code"), "the sidebar follows the new name");

    press(&mut app, KeyCode::Char('D'));
    assert!(matches!(app.overlay, Some(Overlay::Confirm { .. })), "D asks first");
    press(&mut app, KeyCode::Char('y'));
    let Screen::Vault(ui) = &mut app.screen else { panic!("locked") };
    let row = ui.engine.list("", "title").expect("list").into_iter().find(|r| r.title == "GitHub").expect("row");
    assert!(row.tags.is_empty(), "the tag came off, the item stayed");
}

#[test]
fn marked_items_are_acted_on_together() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    press(&mut app, KeyCode::Char(' '));
    press(&mut app, KeyCode::Char(' '));
    assert!(screen(&mut app, 140, 40).contains("2 marked"));

    let run = |app: &mut App, words: &str| {
        press(app, KeyCode::Char(':'));
        typed(app, words);
        press(app, KeyCode::Enter);
    };
    run(&mut app, "add a tag");
    typed(&mut app, "work");
    press(&mut app, KeyCode::Enter);
    run(&mut app, "favorite or");
    let Screen::Vault(ui) = &app.screen else { panic!("locked") };
    assert!(ui.rows.iter().all(|r| r.tags.contains(&"work".to_owned())), "tagged both");
    assert!(ui.rows.iter().all(|r| r.favourite), "one was a favorite, so both became one");
    assert_eq!(ui.marked.len(), 2, "still marked");

    run(&mut app, "color");
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Enter);
    let Screen::Vault(ui) = &app.screen else { panic!("locked") };
    assert!(ui.rows.iter().all(|r| r.color.as_deref() == Some("25")), "both red");
    assert!(ui.marked.is_empty(), "a color clears the marks, as on the phone");

    press(&mut app, KeyCode::Char('g'));
    press(&mut app, KeyCode::Char(' '));
    press(&mut app, KeyCode::Char(' '));
    run(&mut app, "link the marked");
    let Screen::Vault(ui) = &mut app.screen else { panic!("locked") };
    let ids: Vec<String> = ui.rows.iter().map(|r| r.id.clone()).collect();
    for (n, id) in ids.iter().enumerate() {
        let other = &ids[1 - n];
        assert_eq!(ui.engine.detail(id).expect("detail").links, vec![other.clone()]);
    }

    press(&mut app, KeyCode::Char(' '));
    press(&mut app, KeyCode::Esc);
    let Screen::Vault(ui) = &app.screen else { panic!("locked") };
    assert!(ui.marked.is_empty(), "Esc unmarks");
    press(&mut app, KeyCode::Char('g'));
    press(&mut app, KeyCode::Char(' '));
    press(&mut app, KeyCode::Char(' '));
    press(&mut app, KeyCode::Char('d'));
    press(&mut app, KeyCode::Char('y'));
    let Screen::Vault(ui) = &app.screen else { panic!("locked") };
    assert!(ui.rows.is_empty() && ui.marked.is_empty(), "both in the trash");
}

/// Moves the editor's cursor to the first row that `wanted` picks.
fn editor_to(app: &mut App, wanted: impl Fn(&crate::editor::Row) -> bool) {
    let Some(Overlay::Editor(editor)) = &mut app.overlay else { panic!("no editor") };
    editor.at = editor.rows.iter().position(wanted).expect("row");
    editor.on_name = false;
}

fn current_detail(app: &mut App) -> engine::Detail {
    let Screen::Vault(ui) = &mut app.screen else { panic!("locked") };
    let id = ui.current_id().expect("picked");
    ui.engine.detail(&id).expect("detail")
}

#[test]
fn custom_fields_apps_and_questions_are_edited_in_place() {
    use crate::editor::Slot;
    let dir = tempfile::tempdir().expect("dir");
    let mut engine = vault(dir.path());
    let site = json!({"AndroidApp": {"package": "com.facebook.orca", "cert_sha256": "ab:cd"}});
    let id = engine.create("login", "Chat", &serde_json::Map::new(), &[json!({"Domain": "messenger.com"}), site]).expect("login");
    engine.set_custom(&id, None, "Account number", "text", b"12345").expect("custom");
    engine.set_custom(&id, None, "Recovery PIN", "hidden", b"9999").expect("hidden");
    engine.set_custom(&id, None, "Old", "url", b"https://old.example").expect("third");
    engine.set_question(&id, None, "First pet?", b"Rex").expect("question");
    let mut app = App::over(engine);
    pick(&mut app, "Chat");
    press(&mut app, KeyCode::Char('e'));

    let shown = screen(&mut app, 140, 50);
    assert!(shown.contains("Account number") && shown.contains("12345"), "a custom field shows its value\n{shown}");
    assert!(shown.contains("Messenger (com.facebook.orca)"), "an app shows by name\n{shown}");
    assert!(shown.contains("More fields") && shown.contains("Security questions") && shown.contains("First pet?"), "{shown}");
    assert!(!shown.contains("9999") && !shown.contains("Rex"), "hidden values stay hidden until edited");

    // A plain custom field takes typing like any other.
    editor_to(&mut app, |r| r.slot == Slot::Custom && r.name.text() == "Account number");
    typed(&mut app, "-6");
    // A hidden one is loaded by the first key, then edited.
    editor_to(&mut app, |r| r.slot == Slot::Custom && r.name.text() == "Recovery PIN");
    press(&mut app, KeyCode::Backspace);
    typed(&mut app, "8");
    // Renaming the third keeps its kind; it is then taken away.
    editor_to(&mut app, |r| r.slot == Slot::Custom && r.name.text() == "Old");
    ctrl(&mut app, 'x');
    // A new field: the cursor starts in its name, Tab goes to its value.
    ctrl(&mut app, 'n');
    typed(&mut app, "Member since");
    press(&mut app, KeyCode::Tab);
    typed(&mut app, "2019");
    // The question's answer is changed; the apps lose one and gain one.
    editor_to(&mut app, |r| r.slot == Slot::Question);
    ctrl(&mut app, 'u');
    typed(&mut app, "Max");
    editor_to(&mut app, |r| r.slot == Slot::Apps);
    ctrl(&mut app, 'e');
    typed(&mut app, ", org.example.chat");
    ctrl(&mut app, 's');
    assert!(app.overlay.is_none(), "saved");

    let detail = current_detail(&mut app);
    let customs: Vec<(String, String, Option<String>)> =
        detail.custom_fields.iter().map(|c| (c.name.clone(), c.kind.clone(), c.value.clone())).collect();
    assert_eq!(
        customs,
        vec![
            ("Account number".into(), "text".into(), Some("12345-6".into())),
            ("Recovery PIN".into(), "hidden".into(), None),
            ("Member since".into(), "text".into(), Some("2019".into())),
        ]
    );
    let Screen::Vault(ui) = &mut app.screen else { panic!("locked") };
    assert_eq!(ui.engine.reveal(&engine::Secret::Custom(1), &id).expect("pin").as_str(), "9998");
    assert_eq!(ui.engine.reveal(&engine::Secret::Question(0), &id).expect("answer").as_str(), "Max");
    let apps: Vec<&serde_json::Value> = detail.sites.iter().filter(|s| s.get("AndroidApp").is_some()).collect();
    assert_eq!(apps.len(), 2);
    assert_eq!(apps[0]["AndroidApp"]["cert_sha256"], "ab:cd", "a kept app keeps its certificate");
    assert_eq!(apps[1]["AndroidApp"]["package"], "org.example.chat");
    assert!(detail.sites.iter().any(|s| s["Domain"] == "messenger.com"));
}

#[test]
fn a_saved_password_is_edited_not_replaced_and_a_note_opens_with_its_text() {
    let dir = tempfile::tempdir().expect("dir");
    let mut engine = vault(dir.path());
    let note = engine.list("", "title").expect("list").into_iter().find(|r| r.kind == "note").expect("note").id;
    engine.set_secret(&note, "body", b"router: admin / sticker on the back").expect("body");
    let mut app = App::over(engine);
    press(&mut app, KeyCode::Char('e'));
    editor_to(&mut app, |r| r.key == "password");
    let shown = screen(&mut app, 140, 40);
    assert!(shown.contains("saved") && !shown.contains(PASSWORD), "{shown}");
    typed(&mut app, "!");
    ctrl(&mut app, 's');
    let Screen::Vault(ui) = &mut app.screen else { panic!("locked") };
    let id = ui.current_id().expect("picked");
    let password = ui.engine.reveal(&engine::Secret::Field("password".into()), &id).expect("reveal");
    assert_eq!(password.as_str(), format!("{PASSWORD}!"), "typing adds to what was there");

    pick(&mut app, "Wi-Fi at home");
    press(&mut app, KeyCode::Char('e'));
    let Some(Overlay::Editor(editor)) = &app.overlay else { panic!("no editor") };
    let body = editor.rows.iter().find(|r| r.key == "body").expect("body");
    assert_eq!(body.value.text(), "router: admin / sticker on the back");
    assert!(!editor.dirty(), "loading is not a change");
}

#[test]
fn leaving_the_editor_with_changes_asks_first() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    press(&mut app, KeyCode::Char('e'));
    press(&mut app, KeyCode::Esc);
    assert!(app.overlay.is_none(), "nothing changed, nothing to ask");
    press(&mut app, KeyCode::Char('e'));
    typed(&mut app, "!");
    press(&mut app, KeyCode::Esc);
    assert!(screen(&mut app, 140, 40).contains("Discard your changes?"));
    press(&mut app, KeyCode::Char('n'));
    assert!(matches!(app.overlay, Some(Overlay::Editor(_))), "any other key goes back to editing");
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Char('y'));
    assert!(app.overlay.is_none());
    let Screen::Vault(ui) = &app.screen else { panic!("locked") };
    assert_eq!(ui.current().expect("row").title, "GitHub");
}

#[test]
fn settings_has_a_tab_of_its_own() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    press(&mut app, KeyCode::Char('5'));
    let shown = screen(&mut app, 140, 40);
    for words in ["Settings", "Theme", "Lock after", "Clear the clipboard after", "Vault name", "Empty the trash after", "Import from another app", "THIS VAULT"] {
        assert!(shown.contains(words), "{words}\n{shown}");
    }
    assert!(screen(&mut app, 80, 30).contains("Lock after"), "narrow too");

    let to = |app: &mut App, label: &str| {
        let Screen::Vault(ui) = &mut app.screen else { panic!("locked") };
        ui.settings_at = crate::settings::all().iter().position(|s| s.label() == label).expect("setting");
    };
    to(&mut app, "Lock after");
    assert_eq!(app.prefs.lock_minutes, 5);
    press(&mut app, KeyCode::Right);
    assert_eq!(app.prefs.lock_minutes, 10);
    press(&mut app, KeyCode::Left);
    press(&mut app, KeyCode::Left);
    assert_eq!(app.prefs.lock_minutes, 2);

    to(&mut app, "Empty the trash after");
    press(&mut app, KeyCode::Enter);
    ctrl(&mut app, 'u');
    typed(&mut app, "45");
    press(&mut app, KeyCode::Enter);
    let Screen::Vault(ui) = &mut app.screen else { panic!("locked") };
    assert_eq!(ui.engine.info().expect("info").trash_days, 45);

    to(&mut app, "Vault name");
    press(&mut app, KeyCode::Enter);
    ctrl(&mut app, 'u');
    typed(&mut app, "Family");
    press(&mut app, KeyCode::Enter);
    assert!(screen(&mut app, 140, 40).contains("Family"));

    to(&mut app, "Settings follow the vault");
    let before = app.prefs.sync_settings;
    press(&mut app, KeyCode::Enter);
    assert_ne!(app.prefs.sync_settings, before);
}

#[test]
fn the_vault_password_is_changed_from_settings() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    press(&mut app, KeyCode::Char('5'));
    {
        let Screen::Vault(ui) = &mut app.screen else { panic!("locked") };
        ui.settings_at = crate::settings::all().iter().position(|s| *s == crate::settings::Setting::Password).expect("setting");
    }
    press(&mut app, KeyCode::Enter);
    typed(&mut app, "not-it");
    press(&mut app, KeyCode::Enter);
    assert!(app.overlay.is_none(), "a wrong password ends it");
    press(&mut app, KeyCode::Enter);
    typed(&mut app, "master-pw");
    press(&mut app, KeyCode::Enter);
    typed(&mut app, "a brand new pass");
    press(&mut app, KeyCode::Enter);
    typed(&mut app, "a brand new pass");
    press(&mut app, KeyCode::Enter);
    let Screen::Vault(ui) = &mut app.screen else { panic!("locked") };
    let check = |ui: &mut crate::vault::VaultUi, password: &str| ui.engine.prove(&engine::Proof::new(password, None)).expect("tries");
    assert_eq!(check(ui, "a brand new pass"), engine::Check::Yes);
    assert_eq!(check(ui, "master-pw"), engine::Check::No);
    let path = ui.engine.path().to_owned();
    ctrl(&mut app, 'l');
    assert!(matches!(engine::unlock(&path, b"a brand new pass", None, 3), Ok(engine::Unlock::Opened(..))));
}

#[test]
fn the_editor_files_colors_and_favors_an_item() {
    use crate::editor::Slot;
    let dir = tempfile::tempdir().expect("dir");
    let mut engine = vault(dir.path());
    let work = engine.add_folder("Work").expect("folder");
    let mut app = App::over(engine);
    pick(&mut app, "Wi-Fi at home");
    press(&mut app, KeyCode::Char('e'));
    editor_to(&mut app, |r| r.slot == Slot::Folder);
    press(&mut app, KeyCode::Right);
    editor_to(&mut app, |r| r.slot == Slot::Color);
    press(&mut app, KeyCode::Right);
    editor_to(&mut app, |r| r.slot == Slot::Favourite);
    press(&mut app, KeyCode::Char(' '));
    ctrl(&mut app, 's');
    let detail = current_detail(&mut app);
    assert_eq!(detail.row.folder.as_deref(), Some(work.as_str()));
    assert_eq!(detail.row.color.as_deref(), Some(crate::app::HUES[0].0));
    assert!(detail.row.favourite);

    // Opened again, it shows what it was saved with, and nothing counts as changed.
    press(&mut app, KeyCode::Char('e'));
    let Some(Overlay::Editor(editor)) = &app.overlay else { panic!("no editor") };
    assert_eq!(editor.rows.iter().find(|r| r.slot == Slot::Folder).expect("folder").value.text(), "Work");
    assert!(!editor.dirty());
}

#[test]
fn a_database_engine_is_offered_as_it_is_typed() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    press(&mut app, KeyCode::Char('n'));
    let Some(Overlay::Pick { items, at, .. }) = &mut app.overlay else { panic!("no pick") };
    *at = items.iter().position(|i| i.0 == "database").expect("database");
    press(&mut app, KeyCode::Enter);
    typed(&mut app, "Main db");
    press(&mut app, KeyCode::Tab);
    typed(&mut app, "Postg");
    assert!(screen(&mut app, 140, 40).contains("reSQL"), "the rest is offered");
    press(&mut app, KeyCode::Right);
    let Some(Overlay::Editor(editor)) = &app.overlay else { panic!("no editor") };
    assert_eq!(editor.rows[1].value.text(), "PostgreSQL");
}

#[test]
fn linked_items_show_and_open() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    let note = {
        let Screen::Vault(ui) = &mut app.screen else { panic!("locked") };
        let github = ui.current_id().expect("picked");
        let note = ui.rows.iter().find(|r| r.kind == "note").expect("note").id.clone();
        ui.engine.set_common(&github, json!({"links": [note]})).expect("link");
        ui.reload();
        ui.load_detail();
        note
    };
    let shown = screen(&mut app, 140, 40);
    assert!(shown.contains("LINKED"), "{shown}");
    let Screen::Vault(ui) = &mut app.screen else { panic!("locked") };
    ui.pane = crate::vault::Pane::Detail;
    ui.line = ui.lines.iter().position(|l| matches!(l, crate::vault::Line::Link(_))).expect("link line");
    press(&mut app, KeyCode::Enter);
    let Screen::Vault(ui) = &app.screen else { panic!("locked") };
    assert_eq!(ui.current_id().as_deref(), Some(note.as_str()));
}

/// Waits for the restore screen's thread, as the app's loop does between frames.
fn settle(app: &mut App) {
    for _ in 0..400 {
        let busy = matches!(&app.overlay, Some(Overlay::Restore(ui)) if ui.busy());
        app.tick();
        if !busy {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the restore never finished");
}

#[test]
fn a_vault_comes_back_from_a_backup_location_and_opens() {
    use wmpass_sinks::backups::{BundleFile, bundle};
    let dir = tempfile::tempdir().expect("dir");
    let made = vault(dir.path());
    let file = std::fs::read(made.path()).expect("vault file");
    let (older, newer) = (dir.path().join("wmpass-backup-20260101-000000.wmbackup"), dir.path().join("wmpass-backup-20261104-093000.wmbackup"));
    let copy = bundle(&[
        BundleFile { name: "vaults/0a0a".into(), bytes: file },
        BundleFile { name: "vaults/0b0b".into(), bytes: vec![7; 64] },
    ]);
    std::fs::write(&newer, &copy).expect("newer");
    std::fs::write(&older, b"not even a zip").expect("older");

    let mut app = App::over(made);
    ctrl(&mut app, 'l');
    ctrl(&mut app, 'b');
    assert!(matches!(app.overlay, Some(Overlay::Restore(_))));
    let form = screen(&mut app, 100, 30);
    assert!(form.contains("Restore from a backup location") && form.contains("WebDAV") && form.contains("SFTP"), "{form}");

    // Folder is the last kind, one step to the left of the first.
    press(&mut app, KeyCode::Left);
    press(&mut app, KeyCode::Tab);
    typed(&mut app, &dir.path().to_string_lossy());
    press(&mut app, KeyCode::Tab);
    let root = dir.path().join("restored");
    typed(&mut app, &root.to_string_lossy());
    press(&mut app, KeyCode::Enter);
    settle(&mut app);
    let listed = screen(&mut app, 100, 30);
    assert!(listed.contains("2 copies") && listed.contains("2026-11-04 09:30 UTC"), "{listed}");
    let newest = listed.find("2026-11-04").expect("newest");
    assert!(newest < listed.find("2026-01-01").expect("older"), "newest first");

    // The older one is not a backup at all; the list stays to pick another.
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Enter);
    settle(&mut app);
    let refused = screen(&mut app, 100, 30);
    assert!(refused.contains("not a WM Pass backup") && refused.contains("2 copies"), "{refused}");
    assert!(!root.join("vaults").exists());

    press(&mut app, KeyCode::Enter);
    settle(&mut app);
    assert!(app.overlay.is_none(), "{:?}", app.overlay);
    let Screen::Door(door) = &app.screen else { panic!("back at the door") };
    assert_eq!(door.mode, crate::door::Mode::Unlock);
    assert_eq!(door.path.text(), root.to_string_lossy());
    assert_eq!(door.focus, crate::door::Field::Password);
    assert!(screen(&mut app, 100, 30).contains("Restored"));
    assert!(matches!(engine::unlock(&root, b"master-pw", None, 9), Ok(engine::Unlock::Opened(..))), "the master password opens it");

    // A second restore into the same folder is refused, and says so.
    ctrl(&mut app, 'b');
    press(&mut app, KeyCode::Left);
    press(&mut app, KeyCode::Tab);
    typed(&mut app, &dir.path().to_string_lossy());
    press(&mut app, KeyCode::Tab);
    typed(&mut app, &root.to_string_lossy());
    press(&mut app, KeyCode::Enter);
    settle(&mut app);
    press(&mut app, KeyCode::Enter);
    settle(&mut app);
    assert!(screen(&mut app, 100, 30).contains("already a vault"));
}

/// Types over what a prompt or a box holds.
fn retype(app: &mut App, text: &str) {
    ctrl(app, 'u');
    typed(app, text);
}

fn vault_ui(app: &mut App) -> &mut crate::vault::VaultUi {
    let Screen::Vault(ui) = &mut app.screen else { panic!("locked") };
    ui
}

/// Goes to a setting in the Settings tab.
fn setting(app: &mut App, wanted: crate::settings::Setting) {
    press(app, KeyCode::Char('5'));
    vault_ui(app).settings_at = crate::settings::all().iter().position(|s| *s == wanted).expect("setting");
}

fn said(app: &App) -> &str {
    app.toast.as_ref().map_or("", |t| t.text.as_str())
}

#[test]
fn a_shown_secret_can_stay_until_the_item_is_left() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    app.command(crate::app::Command::RevealSeconds);
    retype(&mut app, "0");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.prefs.reveal_seconds, 0);
    let held = vault_ui(&mut app).engine.synced_settings().expect("held");
    assert_eq!(held["reveal_seconds"], 0, "it follows the vault as the apps write it");
    setting(&mut app, crate::settings::Setting::RevealSeconds);
    assert!(screen(&mut app, 140, 40).contains("until you leave"));
    press(&mut app, KeyCode::Char('1'));

    let show = |app: &mut App| {
        pick(app, "GitHub");
        press(app, KeyCode::Char('r'));
        assert!(screen(app, 140, 40).contains(PASSWORD));
    };
    show(&mut app);
    // A minute on the item and it is still there, where a time limit takes it away.
    let minute = std::time::Instant::now().checked_sub(std::time::Duration::from_secs(60)).expect("a minute ago");
    for shown in vault_ui(&mut app).revealed.values_mut() {
        shown.1 = minute;
    }
    app.tick();
    assert!(screen(&mut app, 140, 40).contains(PASSWORD));
    app.prefs.reveal_seconds = 45;
    app.tick();
    assert!(!screen(&mut app, 140, 40).contains(PASSWORD));
    app.prefs.reveal_seconds = 0;

    // Another item, and another tab, both end it.
    show(&mut app);
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Up);
    assert!(!screen(&mut app, 140, 40).contains(PASSWORD));
    show(&mut app);
    press(&mut app, KeyCode::Char('2'));
    press(&mut app, KeyCode::Char('1'));
    assert!(!screen(&mut app, 140, 40).contains(PASSWORD));

    app.command(crate::app::Command::RevealSeconds);
    retype(&mut app, "2");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.prefs.reveal_seconds, 5, "any other time is one that can be read in");
}

#[test]
fn an_old_reveal_time_stays_here_and_out_of_the_vault() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    let held = |app: &mut App| vault_ui(app).engine.synced_settings().expect("held").get("reveal_seconds").cloned();
    app.prefs.reveal_seconds = crate::store::REVEAL_OLD;
    app.pull_for_test();
    assert_eq!((app.prefs.reveal_seconds, held(&mut app)), (20, None), "kept here, and not passed on as if chosen");

    // One the vault holds wins, and is not written over.
    let from_phone = serde_json::Map::from_iter([("reveal_seconds".to_owned(), serde_json::json!(10))]);
    vault_ui(&mut app).engine.sync_settings(from_phone).expect("sync");
    app.pull_for_test();
    assert_eq!((app.prefs.reveal_seconds, held(&mut app)), (10, Some(serde_json::json!(10))));

    // Chosen here, it travels like any other.
    app.command(crate::app::Command::RevealSeconds);
    retype(&mut app, "20");
    press(&mut app, KeyCode::Enter);
    assert_eq!(held(&mut app), Some(serde_json::json!(20)));
}

/// Types a password at the door and unlocks.
fn unlock_at_door(app: &mut App, password: &str) {
    typed(app, password);
    press(app, KeyCode::Enter);
    app.finish_for_test();
}

#[test]
fn the_apps_folder_keeps_its_timers_and_can_refuse_every_password() {
    use crate::app_folder;
    let dir = tempfile::tempdir().expect("dir");
    let root = dir.path().join("app");
    std::fs::create_dir_all(&root).expect("root");
    drop(engine::create(&root, "Personal", b"master-pw", 3).expect("create"));
    let prefs = root.join("settings/prefs.json");
    let mut app = App::over(vault(dir.path()));
    ctrl(&mut app, 'l');
    let minutes = |app: &mut App, text: &str| {
        app_folder::write(&prefs, text.as_bytes()).expect("prefs");
        let Screen::Door(door) = &mut app.screen else { panic!("not at the door") };
        door.path.set(&root.to_string_lossy());
        door.focus = crate::door::Field::Password;
        unlock_at_door(app, "master-pw");
        assert!(matches!(app.screen, Screen::Vault(_)));
        let minutes = app.prefs.lock_minutes;
        ctrl(app, 'l');
        minutes
    };
    assert_eq!(minutes(&mut app, r#"{"lock_after": 600}"#), 10);
    assert_eq!(minutes(&mut app, "{}"), 10, "nothing set there changes nothing here");
    assert_eq!(minutes(&mut app, r#"{"lock_after": -1}"#), 0, "never stays never");
    assert_eq!(minutes(&mut app, r#"{"lock_after": 0}"#), 1);
    assert_eq!(minutes(&mut app, r#"{"lock_after": 61}"#), 2);

    // Lock and refuse: the right password is refused too, and a way to say no comes first.
    unlock_at_door(&mut app, "master-pw");
    app.command(crate::app::Command::Panic);
    press(&mut app, KeyCode::Char('n'));
    assert!(matches!(app.screen, Screen::Vault(_)));
    app.command(crate::app::Command::Panic);
    press(&mut app, KeyCode::Char('y'));
    assert!(matches!(app.screen, Screen::Door(_)));
    assert!(screen(&mut app, 120, 40).contains("Every password is refused for an hour"));
    let waiting = app_folder::DoorState::load(&root).waiting(engine::now_ms()).expect("a wait") - engine::now_ms();
    assert!((3_500_000..=3_600_000).contains(&waiting), "{waiting}");
    unlock_at_door(&mut app, "master-pw");
    assert!(matches!(app.screen, Screen::Door(_)), "the right password waits too");
    let mut door = app_folder::DoorState::load(&root);
    door.retry_at = 0;
    door.save(&root);
    unlock_at_door(&mut app, "master-pw");
    assert!(matches!(app.screen, Screen::Vault(_)), "and nothing was lost");
}

#[test]
fn only_the_apps_vault_can_refuse_passwords() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    app.command(crate::app::Command::Panic);
    assert!(app.overlay.is_none());
    assert!(said(&app).contains("Only the WM Pass app's vault"));
}

#[test]
fn a_new_vault_needs_a_password_that_is_hard_to_guess() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    ctrl(&mut app, 'l');
    ctrl(&mut app, 'n');
    let path = dir.path().join("new.wmvault");
    let make = |app: &mut App, password: &str| {
        let Screen::Door(door) = &mut app.screen else { panic!("not at the door") };
        assert_eq!(door.mode, crate::door::Mode::Create);
        door.path.set(&path.to_string_lossy());
        door.password.set(password);
        door.confirm.set(password);
        door.focus = crate::door::Field::Confirm;
        press(app, KeyCode::Enter);
        app.finish_for_test();
    };
    for weak in ["short", "password123", "qwertyuiop"] {
        make(&mut app, weak);
        assert!(!path.exists(), "{weak}");
        let Screen::Door(door) = &app.screen else { panic!("made with {weak}") };
        assert!(door.error.as_ref().is_some_and(|e| e.contains("words work well")), "{:?}", door.error);
    }

    // A made one is on screen to write down, and typed again under it.
    ctrl(&mut app, 'p');
    let Screen::Door(door) = &app.screen else { panic!("not at the door") };
    let made = door.password.text().to_owned();
    assert_eq!(made.split('-').count(), 5, "{made}");
    assert!(door.confirm.is_empty() && door.focus == crate::door::Field::Confirm);
    assert!(screen(&mut app, 120, 45).contains(&made));
    make(&mut app, &made);
    assert!(path.exists() && matches!(app.screen, Screen::Vault(_)));

    // Changing it holds to the same.
    app.command(crate::app::Command::ChangePassword);
    typed(&mut app, &made);
    press(&mut app, KeyCode::Enter);
    typed(&mut app, "password123");
    press(&mut app, KeyCode::Enter);
    assert!(said(&app).contains("words work well"), "{}", said(&app));
    assert!(matches!(&app.overlay, Some(Overlay::Prompt { then: crate::app::PromptFor::Access(crate::app::access::Step::New { .. }), .. })), "asked again");
}

#[test]
fn an_export_asks_for_its_password_twice() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    let path = dir.path().join("out.kdbx");
    let to_password = |app: &mut App| {
        app.command(crate::app::Command::Export);
        press(app, KeyCode::Enter);
        retype(app, &path.to_string_lossy());
        press(app, KeyCode::Enter);
    };
    to_password(&mut app);
    typed(&mut app, "short");
    press(&mut app, KeyCode::Enter);
    assert!(said(&app).contains("at least 8") && app.overlay.is_some());
    typed(&mut app, "long enough");
    press(&mut app, KeyCode::Enter);
    typed(&mut app, "long enuogh");
    press(&mut app, KeyCode::Enter);
    assert!(!path.exists() && said(&app).contains("do not match"), "{}", said(&app));
    to_password(&mut app);
    for _ in 0..2 {
        typed(&mut app, "long enough");
        press(&mut app, KeyCode::Enter);
    }
    assert!(path.exists(), "{}", said(&app));
}

#[test]
fn marked_items_merge_into_the_one_picked() {
    let dir = tempfile::tempdir().expect("dir");
    let mut engine = vault(dir.path());
    let plain = serde_json::Map::from_iter([("username".to_owned(), json!("octo-two"))]);
    engine.create("login", "GitHub again", &plain, &[]).expect("login");
    let mut app = App::over(engine);
    app.command(crate::app::Command::Merge);
    assert!(app.overlay.is_none() && said(&app).contains("Mark two or more"));
    // All three: a login and a note do not go together.
    app.command(crate::app::Command::MarkAll);
    app.command(crate::app::Command::Merge);
    assert!(app.overlay.is_none() && said(&app).contains("one kind"), "{}", said(&app));
    let note = vault_ui(&mut app).rows.iter().find(|r| r.kind == "note").expect("note").id.clone();
    vault_ui(&mut app).marked.retain(|id| *id != note);

    app.command(crate::app::Command::Merge);
    let Some(Overlay::Pick { items, at, .. }) = &mut app.overlay else { panic!("no pick") };
    assert_eq!(items.len(), 2);
    *at = items.iter().position(|(_, text)| text.starts_with("GitHub again")).expect("second");
    press(&mut app, KeyCode::Enter);
    let asked = screen(&mut app, 120, 40);
    assert!(asked.contains("Merge 2 items into one?") && asked.contains("to the trash"), "{asked}");
    press(&mut app, KeyCode::Char('y'));
    let ui = vault_ui(&mut app);
    assert!(ui.marked.is_empty());
    assert_eq!(ui.current().map(|r| r.title.as_str()), Some("GitHub again"));
    let row = ui.current().expect("row");
    assert!(row.has_password && row.has_otp, "what only the other had came along");
    let trashed = ui.engine.list("trashed", "").expect("trash");
    assert_eq!(trashed.iter().map(|r| r.title.as_str()).collect::<Vec<_>>(), ["GitHub"]);
}

#[test]
fn a_new_item_gets_the_tag_its_site_is_known_for() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    let make = |app: &mut App, title: &str, site: &str, tags: &str| {
        press(app, KeyCode::Char('n'));
        press(app, KeyCode::Enter);
        typed(app, title);
        editor_to(app, |r| r.slot == crate::editor::Slot::Sites);
        typed(app, site);
        editor_to(app, |r| r.slot == crate::editor::Slot::Tags);
        typed(app, tags);
        ctrl(app, 's');
        assert!(app.overlay.is_none());
        current_detail(app).row.tags
    };
    let tags = make(&mut app, "Bank", "chase.com", "");
    assert_eq!(tags.len(), 1, "{tags:?}");
    assert!(said(&app).contains(&format!("tagged #{}", tags[0])), "{}", said(&app));
    assert_eq!(make(&mut app, "Bank two", "chase.com", "mine"), ["mine"], "a typed tag is left alone");
    assert!(make(&mut app, "Nowhere", "no-such-site-here.example", "").is_empty());
    setting(&mut app, crate::settings::Setting::AutoTag);
    press(&mut app, KeyCode::Enter);
    assert!(!app.prefs.auto_tag);
    press(&mut app, KeyCode::Char('1'));
    assert!(make(&mut app, "Bank three", "chase.com", "").is_empty());
}

#[test]
fn a_file_goes_and_a_link_comes_off() {
    use crate::vault::{Line, Pane};
    let dir = tempfile::tempdir().expect("dir");
    let mut engine = vault(dir.path());
    let ids: Vec<String> = engine.list("", "title").expect("list").into_iter().map(|r| r.id).collect();
    engine.set_common(&ids[0], json!({"links": [ids[1]]})).expect("link");
    engine.set_common(&ids[1], json!({"links": [ids[0]]})).expect("link");
    let file = dir.path().join("codes.txt");
    std::fs::write(&file, b"recovery").expect("file");
    engine.add_attachment(&ids[0], &file).expect("attach");
    let blobs = crate::store::blob_dir(engine.path());
    let mut app = App::over(engine);
    pick(&mut app, "GitHub");
    let to = |app: &mut App, wanted: fn(&Line) -> bool| {
        let ui = vault_ui(app);
        ui.pane = Pane::Detail;
        ui.line = ui.lines.iter().position(wanted).expect("line");
    };
    to(&mut app, |l| matches!(l, Line::File(_)));
    press(&mut app, KeyCode::Char('x'));
    press(&mut app, KeyCode::Char('n'));
    assert_eq!(std::fs::read_dir(&blobs).expect("blobs").count(), 1, "no means no");
    press(&mut app, KeyCode::Char('x'));
    press(&mut app, KeyCode::Char('y'));
    assert_eq!(std::fs::read_dir(&blobs).expect("blobs").count(), 0);
    assert!(current_detail(&mut app).attachment_list.is_empty());

    to(&mut app, |l| matches!(l, Line::Link(_)));
    press(&mut app, KeyCode::Char('x'));
    assert!(current_detail(&mut app).links.is_empty());
    let other = vault_ui(&mut app).engine.detail(&ids[1]).expect("other");
    assert_eq!(other.links, [ids[0].clone()], "the other item's own list is its own");
    // On any other line it does nothing but say so.
    to(&mut app, |l| matches!(l, Line::Value { .. }));
    press(&mut app, KeyCode::Char('x'));
    assert!(app.overlay.is_none() && said(&app).contains("Pick a file or a link"));
}

#[test]
fn a_folder_is_renamed_and_removed_from_the_sidebar() {
    let dir = tempfile::tempdir().expect("dir");
    let mut engine = vault(dir.path());
    let work = engine.add_folder("Work").expect("folder");
    let github = engine.list("github", "").expect("list")[0].id.clone();
    engine.bulk(std::slice::from_ref(&github), "folder", json!({"folder": work})).expect("move");
    let mut app = App::over(engine);
    let ui = vault_ui(&mut app);
    ui.pane = crate::vault::Pane::Sidebar;
    ui.section = ui.sections.iter().position(|s| s.label == "Work").expect("folder in the sidebar");
    press(&mut app, KeyCode::Char('R'));
    retype(&mut app, "  ");
    press(&mut app, KeyCode::Enter);
    assert_eq!(vault_ui(&mut app).folders[0].name, "Work", "a folder keeps a name");
    press(&mut app, KeyCode::Char('R'));
    retype(&mut app, "Office");
    press(&mut app, KeyCode::Enter);
    let picked = vault_ui(&mut app).picked_folder().expect("still picked");
    assert_eq!(picked, (work, "Office".to_owned()));
    press(&mut app, KeyCode::Char('D'));
    let asked = screen(&mut app, 120, 40);
    assert!(asked.contains("Nothing in it is deleted"), "{asked}");
    press(&mut app, KeyCode::Char('y'));
    let ui = vault_ui(&mut app);
    assert!(ui.folders.is_empty());
    assert!(ui.engine.detail(&github).expect("still here").row.folder.is_none());
}

#[test]
fn a_generated_password_fits_the_sites_rules() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    let generate = |app: &mut App, site: &str| {
        press(app, KeyCode::Char('n'));
        press(app, KeyCode::Enter);
        editor_to(app, |r| r.slot == crate::editor::Slot::Sites);
        typed(app, site);
        editor_to(app, |r| r.key == "password");
        ctrl(app, 'g');
        let fitted = screen(app, 140, 45).contains("Made to fit this site's rules");
        let Some(Overlay::Editor(editor)) = &app.overlay else { panic!("no editor") };
        let made = editor.rows[editor.at].value.text().to_owned();
        app.overlay = None;
        (made, fitted)
    };
    // airfrance.com takes 8 to 12 characters.
    let (made, fitted) = generate(&mut app, "airfrance.com");
    assert!(fitted && (8..=12).contains(&made.chars().count()), "{made}");
    let (made, fitted) = generate(&mut app, "no-such-site.example");
    assert!(!fitted && made.chars().count() == 20, "{made}");
    // Words were asked for, so words it is.
    vault_ui(&mut app).generator.mode = crate::generator::Mode::Passphrase;
    let (made, fitted) = generate(&mut app, "airfrance.com");
    assert!(!fitted && made.contains('-'), "{made}");
}

#[test]
fn health_lists_look_alikes_and_leaves_out_what_settings_say() {
    let dir = tempfile::tempdir().expect("dir");
    let mut engine = vault(dir.path());
    for (user, site) in [("ann.lee", "https://shop.example.org"), ("annlee", "https://shop.example.org")] {
        let plain = serde_json::Map::from_iter([("username".to_owned(), json!(user))]);
        let id = engine.create("login", "Shop", &plain, &[json!({"Url": site})]).expect("login");
        engine.set_secret(&id, "password", b"password1").expect("password");
    }
    let mut app = App::over(engine);
    press(&mut app, KeyCode::Char('4'));
    let shown = screen(&mut app, 140, 40);
    assert!(shown.contains("Maybe the same account") && shown.contains("/ 100"), "{shown}");
    let similar = crate::vault::HEALTH_GROUPS.iter().position(|g| g.2 == "similar").expect("group");
    assert_eq!(vault_ui(&mut app).health_ids(similar).len(), 2);
    vault_ui(&mut app).health_group = similar;
    assert!(screen(&mut app, 140, 40).contains("2 items look like one account"));

    // Two checks are turned off, one of them the first, and the arrows step over them.
    setting(&mut app, crate::settings::Setting::HealthChecks);
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Enter);
    assert!(app.overlay.is_some(), "it stays open for the next");
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.prefs.health_hidden, ["weak", "old"]);
    setting(&mut app, crate::settings::Setting::HealthScore);
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Char('4'));
    let shown = screen(&mut app, 140, 40);
    assert!(!shown.contains("/ 100") && !shown.contains("Weak passwords") && !shown.contains("Not changed in a year"), "{shown}");
    for _ in 0..10 {
        press(&mut app, KeyCode::Left);
    }
    assert_eq!(vault_ui(&mut app).health_group, 1, "the first listed");
    press(&mut app, KeyCode::Right);
    assert_eq!(vault_ui(&mut app).health_group, 3, "over the hidden one");
    let (x, y) = find(&screen(&mut app, 140, 40), "Reused passwords");
    click(&mut app, x, y);
    assert_eq!(vault_ui(&mut app).health_group, 1, "a click lands on the group it is on");

    // A check this terminal has no group for stays in the list for the apps.
    let held = serde_json::Map::from_iter([("health_hidden".to_owned(), json!("breached,weak"))]);
    vault_ui(&mut app).engine.sync_settings(held).expect("sync");
    app.pull_for_test();
    assert_eq!(app.prefs.health_hidden, ["breached", "weak"]);
}

#[test]
fn hidden_codes_show_when_asked_and_settings_shape_them() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    press(&mut app, KeyCode::Char('2'));
    app.theme = crate::theme::PLAIN.ready(true);
    let code = |app: &mut App| vault_ui(app).codes[0].code.as_ref().expect("code").as_str().to_owned();
    let grouped = |code: &str| format!("{} {}", &code[..3], &code[3..]);
    let now = code(&mut app);
    assert!(screen(&mut app, 120, 30).contains(&grouped(&now)));
    setting(&mut app, crate::settings::Setting::CodeGroups);
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Char('2'));
    let now = code(&mut app);
    assert!(screen(&mut app, 120, 30).contains(&now));

    setting(&mut app, crate::settings::Setting::CodeHidden);
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Char('2'));
    let now = code(&mut app);
    let shown = screen(&mut app, 120, 30);
    assert!(!shown.contains(&now) && shown.contains("••••••"), "{shown}");
    press(&mut app, KeyCode::Enter);
    let now = code(&mut app);
    assert!(screen(&mut app, 120, 30).contains(&now), "asked for");
    let later = std::time::Instant::now().checked_sub(std::time::Duration::from_secs(16)).expect("then");
    for at in vault_ui(&mut app).code_shown.values_mut() {
        *at = later;
    }
    app.tick();
    let now = code(&mut app);
    assert!(!screen(&mut app, 120, 30).contains(&now), "and hidden again");
}

#[test]
fn a_counted_code_on_screen_is_the_one_copied() {
    let dir = tempfile::tempdir().expect("dir");
    let mut engine = vault(dir.path());
    let id = engine.create("login", "Counted", &serde_json::Map::new(), &[]).expect("login");
    engine.set_otp(&id, Some(b"otpauth://hotp/Counted?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&counter=0"), None).expect("otp");
    let mut app = App::over(engine);
    pick(&mut app, "Counted");
    assert!(screen(&mut app, 140, 40).contains("press Enter for the next code"), "looking uses nothing up");
    press(&mut app, KeyCode::Char('t'));
    let taken = vault_ui(&mut app).code.as_ref().and_then(|c| c.code.clone()).expect("on screen");
    press(&mut app, KeyCode::Char('t'));
    press(&mut app, KeyCode::Char('2'));
    let codes = &vault_ui(&mut app).codes;
    let shown = codes.iter().find(|c| c.id == id).expect("listed").code.clone();
    assert_eq!(shown.as_ref().map(engine::Wiped::as_str), Some(taken.as_str()));
    // RFC 4226's own codes for this seed, in order: only one was used up by all of that.
    let codes = ["755224", "287082", "359152", "969429"];
    let at = codes.iter().position(|c| *c == taken.as_str()).expect("one of them");
    assert_eq!(vault_ui(&mut app).engine.hotp_next(&id).expect("next").as_str(), codes[at + 1]);
}

#[test]
fn a_taken_code_goes_when_the_items_code_is_replaced() {
    const OLD: &[u8] = b"otpauth://hotp/Counted?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&counter=0";
    const NEW: &[u8] = b"otpauth://hotp/Counted?secret=JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP&counter=0";
    let dir = tempfile::tempdir().expect("dir");
    let mut engine = vault(dir.path());
    let id = engine.create("login", "Counted", &serde_json::Map::new(), &[]).expect("login");
    engine.set_otp(&id, Some(NEW), None).expect("otp");
    let new = engine.hotp_next(&id).expect("code");
    engine.set_otp(&id, Some(OLD), None).expect("otp");
    let path = engine.path().to_owned();
    let mut app = App::over(engine);
    pick(&mut app, "Counted");
    let ui = vault_ui(&mut app);
    let old = ui.take_code(&id, true).expect("code");
    // Another change to the item leaves it on screen.
    ui.engine.set_common(&id, json!({"favourite": true})).expect("changed");
    ui.reload();
    assert_eq!(ui.take_code(&id, true).expect("code"), old);

    ui.engine.set_otp(&id, Some(NEW), None).expect("otp");
    ui.reload();
    assert!(ui.code.as_ref().is_some_and(|c| c.code.is_none()), "nothing is shown until one is taken");
    let taken = ui.take_code(&id, true).expect("code");
    assert_eq!(taken, new);

    // The same when it is replaced elsewhere, by a code that comes from the time.
    let engine::Unlock::Opened(mut other, _) = engine::unlock(&path, b"master-pw", None, 8).expect("opens") else { panic!("did not open") };
    other.set_otp(&id, Some(b"JBSWY3DPEHPK3PXP"), None).expect("otp");
    app.pull_for_test();
    let ui = vault_ui(&mut app);
    ui.engine.pull().expect("pull");
    ui.reload();
    let shown = ui.code.as_ref().and_then(|c| c.code.clone()).expect("a live code");
    assert_ne!(shown.as_str(), taken.as_str());
}

#[test]
fn the_generator_starts_as_the_vault_says() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    let held = serde_json::Map::from_iter([
        ("gen_length".to_owned(), json!(32)),
        ("gen_symbols".to_owned(), json!(false)),
        ("gen_show_bits".to_owned(), json!(false)),
        ("gen_mode".to_owned(), json!("lock")),
    ]);
    vault_ui(&mut app).engine.sync_settings(held).expect("sync");
    app.pull_for_test();
    press(&mut app, KeyCode::Char('3'));
    let value = vault_ui(&mut app).generator.value.clone();
    assert_eq!(value.chars().count(), 32);
    assert!(value.chars().all(|c| c.is_ascii_alphanumeric()), "{}", value.as_str());
    assert!(!screen(&mut app, 120, 30).contains(" bits"));
    // What was changed on the tab is not put back under someone's hands, and a type the
    // terminal does not have stays as the app left it.
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Right);
    let held = serde_json::Map::from_iter([("gen_words".to_owned(), json!(6))]);
    vault_ui(&mut app).engine.sync_settings(held).expect("sync");
    app.pull_for_test();
    assert_eq!(vault_ui(&mut app).generator.password.length, 33);
    assert_eq!(app.prefs.gen_mode, "lock");
    assert_eq!(vault_ui(&mut app).engine.synced_settings().expect("held")["gen_mode"], "lock");
}

#[test]
fn a_saved_question_is_reworded_without_its_answer_and_can_go() {
    use crate::editor::Slot;
    let dir = tempfile::tempdir().expect("dir");
    let mut engine = vault(dir.path());
    let id = engine.list("github", "").expect("list")[0].id.clone();
    for (question, answer) in [("First pet?", "Rex"), ("First car?", "Beetle"), ("First school?", "Hill")] {
        engine.set_question(&id, None, question, answer.as_bytes()).expect("question");
    }
    let mut app = App::over(engine);
    pick(&mut app, "GitHub");
    press(&mut app, KeyCode::Char('e'));
    // One is reworded, and its answer never read into the editor; the one before it goes.
    editor_to(&mut app, |r| r.slot == Slot::Question && r.name.text() == "First car?");
    let Some(Overlay::Editor(editor)) = &mut app.overlay else { panic!("no editor") };
    editor.on_name = true;
    ctrl(&mut app, 'u');
    typed(&mut app, "Model of the first car?");
    editor_to(&mut app, |r| r.slot == Slot::Question && r.name.text() == "First pet?");
    ctrl(&mut app, 'x');
    let Some(Overlay::Editor(editor)) = &app.overlay else { panic!("no editor") };
    assert!(editor.dirty());
    assert!(editor.rows.iter().filter(|r| r.slot == Slot::Question).all(|r| r.value.is_empty() && !r.loaded));
    ctrl(&mut app, 's');
    assert!(app.overlay.is_none());
    assert_eq!(current_detail(&mut app).questions, ["Model of the first car?", "First school?"]);
    let ui = vault_ui(&mut app);
    for (n, answer) in ["Beetle", "Hill"].into_iter().enumerate() {
        assert_eq!(ui.engine.reveal(&engine::Secret::Question(n), &id).expect("answer").as_str(), answer);
    }
}

#[test]
fn the_search_takes_either_spelling_of_a_licence() {
    let dir = tempfile::tempdir().expect("dir");
    let mut engine = vault(dir.path());
    engine.create("licence", "Editor key", &serde_json::Map::new(), &[]).expect("licence");
    let mut app = App::over(engine);
    press(&mut app, KeyCode::Char('/'));
    typed(&mut app, "kind:license");
    assert_eq!(vault_ui(&mut app).rows.len(), 1);
}

/// Picks the line of the open list that says `label`.
fn choose(app: &mut App, label: &str) {
    let Some(Overlay::Pick { items, at, .. }) = &mut app.overlay else { panic!("no list: {:?}", app.overlay) };
    *at = items.iter().position(|(_, text)| text.contains(label)).unwrap_or_else(|| panic!("no {label} in {items:?}"));
    press(app, KeyCode::Enter);
}

/// Types an answer into the open prompt.
fn answer(app: &mut App, text: &str) {
    assert!(matches!(app.overlay, Some(Overlay::Prompt { .. })), "nothing asked: {:?}, {}", app.overlay, said(app));
    retype(app, text);
    press(app, KeyCode::Enter);
}

/// Whether the vault file opens with a password alone.
fn opens(path: &std::path::Path, password: &str) -> bool {
    matches!(engine::unlock(path, password.as_bytes(), None, 9), Ok(engine::Unlock::Opened(..)))
}

const STRONG: &str = "violet anchor pebble tundra";

#[test]
fn an_item_reminds_and_deletes_itself_as_set() {
    use crate::app::Command;
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    pick(&mut app, "GitHub");
    let id = vault_ui(&mut app).current_id().expect("id");
    vault_ui(&mut app)
        .engine
        .set_common(&id, json!({"reminders": {"change_every_days": null, "expires_ms": 4_102_444_800_000_u64, "warn_days": 9}}))
        .expect("set");
    vault_ui(&mut app).reload();
    app.command(Command::Remind);
    choose(&mut app, "Every 90 days");
    let reminders = current_detail(&mut app).reminders;
    assert_eq!((reminders.change_every_days, reminders.warn_days), (Some(90), 9));
    assert_eq!(reminders.expires_ms, Some(4_102_444_800_000), "what the apps set stays");

    app.command(Command::Destroy);
    assert!(!screen(&mut app, 140, 40).contains("Keep it after all"), "nothing to keep it from yet");
    choose(&mut app, "In a week");
    assert!(current_detail(&mut app).row.destroy_at_ms.is_none(), "asked first");
    let words = screen(&mut app, 140, 40);
    assert!(words.contains("every device that syncs") && words.contains("still holds them."), "{words}");
    press(&mut app, KeyCode::Char('y'));
    let at = current_detail(&mut app).row.destroy_at_ms.expect("set");
    assert!(at.abs_diff(engine::now_ms() + 7 * 86_400_000) < 60_000);

    // It is in the file, and on screen after it is opened again.
    let path = vault_ui(&mut app).engine.path().to_owned();
    let Ok(engine::Unlock::Opened(again, _)) = engine::unlock(&path, b"master-pw", None, 9) else { panic!("did not open") };
    let mut app = App::over(again);
    pick(&mut app, "GitHub");
    let shown = screen(&mut app, 140, 50);
    assert!(shown.contains("Every 90 days") && shown.contains("Deletes itself") && shown.contains("2100"), "{shown}");
    app.command(Command::Destroy);
    choose(&mut app, "Keep it after all");
    assert!(current_detail(&mut app).row.destroy_at_ms.is_none());
    app.command(Command::Remind);
    choose(&mut app, "Never");
    assert!(current_detail(&mut app).reminders.change_every_days.is_none());
}

#[test]
fn a_set_of_duplicates_becomes_the_one_that_was_picked() {
    let dir = tempfile::tempdir().expect("dir");
    let mut engine = vault(dir.path());
    let mut ids = Vec::new();
    for (title, password) in [("Old copy", "older-password-1"), ("New copy", "older-password-1")] {
        let mut plain = serde_json::Map::new();
        plain.insert("username".into(), json!("sam"));
        let id = engine.create("login", title, &plain, &[json!({"Domain": "shop.example"})]).expect("login");
        engine.set_secret(&id, "password", password.as_bytes()).expect("password");
        ids.push(id);
    }
    let mut app = App::over(engine);
    press(&mut app, KeyCode::Char('4'));
    press(&mut app, KeyCode::Char('m'));
    if vault_ui(&mut app).health_group != crate::vault::DUPLICATES_GROUP {
        assert!(app.overlay.is_none() && said(&app).contains("Only duplicates"), "{}", said(&app));
    }
    vault_ui(&mut app).health_group = crate::vault::DUPLICATES_GROUP;
    let shown = screen(&mut app, 140, 40);
    assert!(shown.contains("2 items hold the same login"), "{shown}");
    let set = vault_ui(&mut app).duplicate_set().expect("a set");
    assert_eq!(set.len(), 2);
    // One of them is changed since, and the other is the one to keep.
    vault_ui(&mut app).engine.set_secret(&ids[1], "password", b"newer-password-2").expect("password");
    press(&mut app, KeyCode::Char('m'));
    choose(&mut app, "Old copy");
    let asked = screen(&mut app, 140, 40);
    assert!(asked.contains("Old copy keeps its own values"), "{asked}");
    press(&mut app, KeyCode::Char('y'));
    let ui = vault_ui(&mut app);
    assert!(ui.duplicate_set().is_none(), "the report is worked out again");
    let left = ui.engine.list("copy", "").expect("list");
    assert_eq!(left.len(), 1);
    assert_eq!((left[0].id.as_str(), left[0].title.as_str()), (ids[0].as_str(), "Old copy"));
    assert_eq!(ui.engine.reveal(&engine::Secret::Field("password".into()), &ids[0]).expect("password").as_str(), "older-password-1");
    let history = ui.engine.detail(&ids[0]).expect("detail").history;
    assert!(!history.is_empty(), "the other password is kept as an earlier one");
}

#[test]
fn a_password_made_of_the_title_counts_as_weak() {
    let dir = tempfile::tempdir().expect("dir");
    let mut engine = vault(dir.path());
    let password = "Kestrelworks2024";
    let alone = engine.strength(password, &[]).expect("rates").score;
    let named = engine.strength(password, &["Kestrelworks"]).expect("rates").score;
    assert!(named < alone, "{named} against {alone}");
    let mut app = App::over(engine);
    press(&mut app, KeyCode::Char('n'));
    press(&mut app, KeyCode::Enter);
    typed(&mut app, "Kestrelworks");
    editor_to(&mut app, |r| r.input == "password");
    typed(&mut app, password);
    let Some(Overlay::Editor(editor)) = &app.overlay else { panic!("no editor") };
    assert_eq!(editor.strength, Some(named), "the editor counts the title in");
}

#[test]
fn an_ssh_key_is_made_in_the_editor() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    press(&mut app, KeyCode::Char('n'));
    choose(&mut app, "SSH");
    typed(&mut app, "Build server");
    editor_to(&mut app, |r| r.key == "private_key");
    assert!(screen(&mut app, 140, 40).contains("make a new key"));
    ctrl(&mut app, 'g');
    let key = |app: &App| {
        let Some(Overlay::Editor(editor)) = &app.overlay else { panic!("no editor") };
        editor.rows.iter().find(|r| r.key == "private_key").expect("row").value.text().to_owned()
    };
    let first = key(&app);
    assert!(first.contains("PRIVATE KEY"));
    // Another one asks before it takes the place of this one.
    ctrl(&mut app, 'g');
    assert!(screen(&mut app, 140, 40).contains("Replace the key"));
    press(&mut app, KeyCode::Char('n'));
    assert_eq!(key(&app), first);
    ctrl(&mut app, 'g');
    press(&mut app, KeyCode::Char('y'));
    let second = key(&app);
    assert_ne!(second, first);
    ctrl(&mut app, 's');
    assert!(app.overlay.is_none());
    let id = vault_ui(&mut app).current_id().expect("id");
    let detail = current_detail(&mut app);
    let value = |key: &str| detail.fields.iter().find(|f| f.key == key).and_then(|f| f.value.as_ref()?.as_str().map(str::to_owned)).unwrap_or_default();
    assert!(value("public_key").starts_with("ssh-ed25519 ") && value("public_key").contains("Build server"), "{}", value("public_key"));
    assert!(value("fingerprint").starts_with("SHA256:"));
    assert_eq!(vault_ui(&mut app).engine.reveal(&engine::Secret::Field("private_key".into()), &id).expect("key").trim(), second.trim());

    // A saved one is not on screen, and is asked about all the same.
    press(&mut app, KeyCode::Char('e'));
    editor_to(&mut app, |r| r.key == "private_key");
    ctrl(&mut app, 'g');
    let Some(Overlay::Editor(editor)) = &app.overlay else { panic!("no editor") };
    assert!(editor.confirm_key);
}

#[test]
fn a_code_becomes_a_login_that_still_shows_it() {
    use crate::app::Command;
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    pick(&mut app, "GitHub");
    app.command(Command::MakeLogin);
    assert!(said(&app).contains("Only an authenticator code"), "{}", said(&app));
    press(&mut app, KeyCode::Char('n'));
    choose(&mut app, "uthenticator");
    typed(&mut app, "Chat");
    editor_to(&mut app, |r| r.slot == crate::editor::Slot::Otp);
    typed(&mut app, "JBSWY3DPEHPK3PXP");
    ctrl(&mut app, 's');
    assert!(app.overlay.is_none(), "{:?}", app.overlay);
    let id = vault_ui(&mut app).current_id().expect("id");
    let code = |app: &mut App| vault_ui(app).engine.codes(Some(std::slice::from_ref(&id))).expect("codes").remove(0);
    assert_eq!(code(&mut app).otp.issuer, "Chat", "a code is for what its title says");
    app.command(Command::MakeLogin);
    assert!(matches!(app.overlay, Some(Overlay::Editor(_))), "ready for the rest of it");
    ctrl(&mut app, 's');
    let detail = current_detail(&mut app);
    assert_eq!((detail.row.id.as_str(), detail.row.kind.as_str()), (id.as_str(), "login"));
    assert_eq!(code(&mut app).code.expect("shown").as_str().len(), 6);
}

#[test]
fn the_generator_takes_a_pattern_and_presets_and_saves_a_login() {
    use crate::generator::Mode;
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    press(&mut app, KeyCode::Char('3'));
    {
        let ui = vault_ui(&mut app);
        ui.generator.mode = Mode::Pattern;
        ui.generator.at = 1;
    }
    press(&mut app, KeyCode::Char('g'));
    let value = |app: &mut App| vault_ui(app).generator.value.as_str().to_owned();
    let made = value(&mut app);
    assert!(made.len() == 9 && made.as_bytes()[4] == b'-' && made[5..].bytes().all(|b| b.is_ascii_digit()), "{made}");
    press(&mut app, KeyCode::Enter);
    answer(&mut app, "99-aa");
    let made = value(&mut app);
    assert!(made.len() == 5 && made.as_bytes()[2] == b'-', "{made}");
    // Refused ones say so, and leave what was made before.
    press(&mut app, KeyCode::Enter);
    answer(&mut app, "");
    assert!(said(&app).contains("at least one"), "{}", said(&app));
    assert_eq!(value(&mut app), made);
    press(&mut app, KeyCode::Enter);
    answer(&mut app, &"a".repeat(5000));
    assert!(!value(&mut app).is_empty());
    assert!(screen(&mut app, 100, 30).contains("Pattern"));

    press(&mut app, KeyCode::Char('p'));
    choose(&mut app, "PIN");
    assert_eq!(vault_ui(&mut app).generator.mode, Mode::Pin);
    let pin = value(&mut app);
    assert!(pin.len() == 6 && pin.bytes().all(|b| b.is_ascii_digit()), "{pin}");

    press(&mut app, KeyCode::Char('s'));
    typed(&mut app, "Front door");
    ctrl(&mut app, 's');
    assert!(app.overlay.is_none());
    let ui = vault_ui(&mut app);
    let id = ui.engine.list("Front door", "").expect("list")[0].id.clone();
    assert_eq!(ui.engine.reveal(&engine::Secret::Field("password".into()), &id).expect("password").as_str(), pin);
}

#[test]
fn an_item_without_a_title_takes_its_sites_name() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    press(&mut app, KeyCode::Char('n'));
    press(&mut app, KeyCode::Enter);
    editor_to(&mut app, |r| r.slot == crate::editor::Slot::Sites);
    typed(&mut app, "https://www.mastodon.social/login");
    ctrl(&mut app, 's');
    assert!(app.overlay.is_none(), "{:?}", app.overlay);
    assert_eq!(current_detail(&mut app).row.title, "Mastodon");
    press(&mut app, KeyCode::Char('n'));
    press(&mut app, KeyCode::Enter);
    ctrl(&mut app, 's');
    assert_eq!(current_detail(&mut app).row.title, "Untitled");
}

#[test]
fn two_passwords_are_compared_and_never_shown() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    app.command(crate::app::Command::Compare);
    typed(&mut app, "sunshine1");
    assert!(!screen(&mut app, 120, 30).contains("sunshine1"));
    press(&mut app, KeyCode::Enter);
    typed(&mut app, STRONG);
    assert!(!screen(&mut app, 120, 30).contains(STRONG));
    press(&mut app, KeyCode::Enter);
    let shown = screen(&mut app, 120, 30);
    assert!(shown.contains("The second is about") && shown.contains("times harder to guess"), "{shown}");
    assert!(!shown.contains("sunshine1") && !shown.contains(STRONG));
    press(&mut app, KeyCode::Esc);
    assert!(app.overlay.is_none());
}

#[test]
fn unlock_methods_are_added_and_removed_after_the_password() {
    use crate::settings::Setting;
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    let path = vault_ui(&mut app).engine.path().to_owned();
    setting(&mut app, Setting::Unlocks);
    press(&mut app, KeyCode::Enter);
    answer(&mut app, "not-it");
    assert!(app.overlay.is_none() && said(&app).contains("not the vault's password"));
    press(&mut app, KeyCode::Enter);
    answer(&mut app, "master-pw");
    choose(&mut app, "Remove Master password");
    assert!(app.overlay.is_none() && said(&app).contains("only way in"), "{}", said(&app));

    press(&mut app, KeyCode::Enter);
    answer(&mut app, "master-pw");
    choose(&mut app, "Add a password");
    answer(&mut app, "Second");
    answer(&mut app, "password123");
    assert!(said(&app).contains("words work well"), "{}", said(&app));
    answer(&mut app, STRONG);
    answer(&mut app, "something else");
    assert!(said(&app).contains("do not match") && !opens(&path, STRONG));

    press(&mut app, KeyCode::Enter);
    answer(&mut app, "master-pw");
    choose(&mut app, "Add a password");
    answer(&mut app, "Second");
    answer(&mut app, STRONG);
    answer(&mut app, STRONG);
    assert!(said(&app).starts_with("Added"), "{}", said(&app));
    assert!(opens(&path, STRONG) && opens(&path, "master-pw"));

    // A key file goes with a password of its own.
    let key = dir.path().join("key");
    std::fs::write(&key, b"key bytes").expect("key");
    let strong = "marble lantern orbit fennel";
    press(&mut app, KeyCode::Enter);
    answer(&mut app, STRONG);
    choose(&mut app, "with a key file");
    answer(&mut app, &key.to_string_lossy());
    answer(&mut app, "Stick");
    answer(&mut app, strong);
    answer(&mut app, strong);
    assert!(said(&app).contains("without the file"), "{}", said(&app));
    assert!(matches!(engine::unlock(&path, strong.as_bytes(), None, 9), Ok(engine::Unlock::NeedsKeyFile)));

    // The one that was typed stays; the other goes. The key file is asked for with its password.
    press(&mut app, KeyCode::Enter);
    answer(&mut app, STRONG);
    choose(&mut app, "Remove Second");
    press(&mut app, KeyCode::Char('y'));
    assert!(said(&app).contains("one you just typed") && opens(&path, STRONG), "{}", said(&app));
    press(&mut app, KeyCode::Enter);
    answer(&mut app, strong);
    answer(&mut app, &key.to_string_lossy());
    choose(&mut app, "Remove Second");
    press(&mut app, KeyCode::Char('y'));
    assert!(said(&app).contains("no longer works") && !opens(&path, STRONG), "{}", said(&app));
    assert!(opens(&path, "master-pw"));
}

#[test]
fn a_rekey_says_what_it_ends_and_asks_twice() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    let path = vault_ui(&mut app).engine.path().to_owned();
    app.command(crate::app::Command::Rekey);
    answer(&mut app, "master-pw");
    let shown = screen(&mut app, 120, 40);
    assert!(shown.contains("The vault gets a new key") && shown.contains("afterwards."), "{shown}");
    press(&mut app, KeyCode::Char('n'));
    assert!(app.overlay.is_none() && opens(&path, "master-pw"));
    app.command(crate::app::Command::Rekey);
    answer(&mut app, "master-pw");
    press(&mut app, KeyCode::Char('y'));
    answer(&mut app, STRONG);
    answer(&mut app, STRONG);
    assert!(said(&app).starts_with("New password and key"), "{}", said(&app));
    assert!(opens(&path, STRONG) && !opens(&path, "master-pw"));
    assert_eq!(vault_ui(&mut app).engine.list("GitHub", "").expect("list").len(), 1, "still open");
}

#[test]
fn duress_passwords_and_a_decoy_are_set_up() {
    use crate::app::Command;
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    app.command(Command::Duress);
    answer(&mut app, "master-pw");
    assert!(!screen(&mut app, 120, 40).contains("decoy"), "a file has no door to hide one behind");
    choose(&mut app, "locks the vault");
    let shown = screen(&mut app, 120, 40);
    assert!(shown.contains("This vault is a file of its own") && shown.contains("nothing is locked or") && shown.contains("the same?"), "{shown}");
    press(&mut app, KeyCode::Esc);

    let root = dir.path().join("app");
    std::fs::create_dir_all(&root).expect("root");
    let mut app = App::over(Box::new(engine::create(&root, "Personal", b"master-pw", 3).expect("create")));
    app.command(Command::Duress);
    answer(&mut app, "master-pw");
    choose(&mut app, "locks the vault");
    assert!(screen(&mut app, 120, 40).contains("looks like a wrong password"));
    press(&mut app, KeyCode::Char('y'));
    answer(&mut app, "Work");
    answer(&mut app, "short");
    answer(&mut app, "short");
    assert_eq!(said(&app), "Lockout password added");

    app.command(Command::Duress);
    answer(&mut app, "master-pw");
    choose(&mut app, "decoy");
    let shown = screen(&mut app, 120, 40);
    assert!(shown.contains("It does not stand up to") && shown.contains("Enter for Personal:"), "{shown}");
    answer(&mut app, "");
    answer(&mut app, STRONG);
    answer(&mut app, STRONG);
    assert!(said(&app).starts_with("The decoy vault is ready"), "{}", said(&app));
    ctrl(&mut app, 'l');
    unlock_at_door(&mut app, STRONG);
    assert!(matches!(app.screen, Screen::Vault(_)));
    assert_eq!(vault_ui(&mut app).total, 0, "nothing in it yet");
    ctrl(&mut app, 'l');
    unlock_at_door(&mut app, "short");
    unlock_at_door(&mut app, "master-pw");
    let Screen::Door(door) = &app.screen else { panic!("opened in the wait") };
    assert!(door.error.as_ref().is_some_and(|e| e.contains("Try again")), "{:?}", door.error);
}

#[test]
fn an_emergency_kit_opens_the_vault_at_the_door() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    let path = vault_ui(&mut app).engine.path().to_owned();
    let kit = dir.path().join("kit.txt");
    app.command(crate::app::Command::Kit);
    answer(&mut app, "master-pw");
    choose(&mut app, "3 people");
    choose(&mut app, "Any 2 of the 3");
    answer(&mut app, &kit.to_string_lossy());
    assert!(!kit.exists(), "asked first");
    let shown = screen(&mut app, 120, 40);
    assert!(shown.contains("Any 2 of the 3 people") && shown.contains("software can enforce."), "{shown}");
    press(&mut app, KeyCode::Char('y'));
    let text = std::fs::read_to_string(&kit).expect("written");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&kit).expect("file").permissions().mode() & 0o777, 0o600);
    }
    let shares: Vec<&str> = text.lines().filter(|l| l.starts_with("WMPS1")).collect();
    assert_eq!(shares.len(), 3);
    assert!(!screen(&mut app, 120, 40).contains("WMPS1"), "the shares are in the file only");
    press(&mut app, KeyCode::Esc);

    ctrl(&mut app, 'l');
    ctrl(&mut app, 's');
    answer(&mut app, "WMPS1-AAAAA");
    assert!(said(&app).contains("typed correctly"), "{}", said(&app));
    answer(&mut app, shares[0]);
    assert!(screen(&mut app, 120, 40).contains("Share 2 of the 2"));
    answer(&mut app, &shares[0].to_lowercase());
    assert!(said(&app).contains("in already"), "{}", said(&app));
    answer(&mut app, shares[2]);
    assert!(opens(&path, "master-pw"), "nothing is changed yet");
    answer(&mut app, STRONG);
    answer(&mut app, STRONG);
    assert!(said(&app).starts_with("Open again"), "{}", said(&app));
    assert_eq!(vault_ui(&mut app).total, 2);
    assert!(opens(&path, STRONG) && !opens(&path, "master-pw"));
}

#[test]
fn a_kit_that_cannot_be_written_shows_its_shares() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    app.command(crate::app::Command::Kit);
    answer(&mut app, "master-pw");
    choose(&mut app, "2 people");
    choose(&mut app, "Any 2 of the 2");
    answer(&mut app, &dir.path().join("no/such/folder/kit.txt").to_string_lossy());
    press(&mut app, KeyCode::Char('y'));
    let mut seen = screen(&mut app, 120, 60);
    press(&mut app, KeyCode::Down);
    seen.push_str(&screen(&mut app, 120, 60));
    assert!(seen.contains("could not be written") && seen.contains("Share 2") && seen.contains("WMPS1"), "{seen}");
    ctrl(&mut app, 'c');
    app.lock("");
    assert!(app.overlay.is_none() && !screen(&mut app, 120, 60).contains("WMPS1"));
}

/// What a camera reads off the QR code on screen, each half of a cell being one square of it.
fn scanned(app: &mut App, width: u16, height: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("terminal");
    terminal.draw(|frame| crate::draw::draw(frame, app)).expect("draw");
    let buffer = terminal.backend().buffer();
    let black = ratatui::style::Color::Indexed(16);
    let scale = 4;
    let mut image = rqrr::PreparedImage::prepare_from_greyscale(usize::from(width) * scale, usize::from(height) * 2 * scale, |x, y| {
        let (col, half) = (x / scale, y / scale);
        let cell = &buffer[(col as u16, (half / 2) as u16)];
        let colour = if cell.symbol() == "▀" && half % 2 == 0 { cell.fg } else { cell.bg };
        if colour == black { 0 } else { 255 }
    });
    let grids = image.detect_grids();
    assert_eq!(grids.len(), 1, "one code on screen");
    grids[0].decode().expect("decode").1
}

/// The code a handover shows, as text.
fn handed(app: &App) -> String {
    let Some(Overlay::Handover(ui)) = &app.overlay else { panic!("no handover") };
    ui.code().expect("a code").to_owned()
}

fn run_named(app: &mut App, name: &str) {
    press(app, KeyCode::Char(':'));
    typed(app, name);
    press(app, KeyCode::Enter);
}

#[test]
fn one_item_goes_from_one_vault_to_another_by_two_codes() {
    let (here, there) = (tempfile::tempdir().expect("dir"), tempfile::tempdir().expect("dir"));
    let mut sender = App::over(vault(here.path()));
    let mut receiver = App::over(Box::new(engine::create(&there.path().join("o.wmvault"), "Other", b"pw", 4).expect("create")));

    run_named(&mut receiver, "receive an item");
    let offer = handed(&receiver);
    let shown = screen(&mut receiver, 150, 60);
    assert!(shown.contains("On the other device") && shown.contains("choose Send to a device") && shown.contains("2:00 left"), "{shown}");
    assert_eq!(scanned(&mut receiver, 150, 60), offer, "the drawn code reads as its text");
    let small = screen(&mut receiver, 80, 24);
    assert!(small.contains("Its answer"), "{small}");

    // GitHub is picked, and it is what goes.
    run_named(&mut sender, "send to a device");
    assert!(screen(&mut sender, 120, 30).contains("GitHub"));
    typed(&mut sender, "not a code");
    press(&mut sender, KeyCode::Enter);
    assert!(screen(&mut sender, 120, 30).contains("not a code from Receive an item"));
    // A terminal may break a long line where it wraps.
    let (first, rest) = offer.split_at(20);
    typed(&mut sender, &format!("{first}  {rest}"));
    press(&mut sender, KeyCode::Enter);
    let sealed = handed(&sender);
    assert!(sealed.starts_with("wmpass-share:1:"), "{sealed}");
    let shown = screen(&mut sender, 80, 24);
    assert!(shown.contains("too long for a QR code in this window") && !shown.contains(PASSWORD), "{shown}");
    assert_eq!(scanned(&mut sender, 240, 90), sealed);

    // The first code pasted back is no answer, and does not use this one up.
    typed(&mut receiver, &offer);
    press(&mut receiver, KeyCode::Enter);
    assert_eq!(handed(&receiver), offer);
    typed(&mut receiver, &sealed);
    press(&mut receiver, KeyCode::Enter);
    assert!(receiver.overlay.is_none(), "{:?}", receiver.overlay);
    let shown = screen(&mut receiver, 140, 40);
    assert!(shown.contains("GitHub is here") && shown.contains("octo"), "{shown}");
    let path = {
        let Screen::Vault(ui) = &receiver.screen else { panic!("locked") };
        ui.engine.path().to_owned()
    };
    let engine::Unlock::Opened(mut again, _) = engine::unlock(&path, b"pw", None, 5).expect("opens") else { panic!("did not open") };
    let rows = again.list("", "").expect("list");
    assert_eq!(rows.len(), 1);
    assert!(rows[0].tags.is_empty(), "tags stay behind");
    assert_eq!(again.reveal(&engine::Secret::Field("password".into()), &rows[0].id).expect("password").as_str(), PASSWORD);

    // The same answer opens nothing twice.
    run_named(&mut receiver, "receive an item");
    let second = handed(&receiver);
    typed(&mut receiver, &sealed);
    press(&mut receiver, KeyCode::Enter);
    assert_ne!(handed(&receiver), second, "a failed answer brings a new code");
    assert!(screen(&mut receiver, 150, 60).contains("Here is a new code"));
}

#[test]
fn a_handover_code_runs_out_and_some_vaults_take_none() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    run_named(&mut app, "receive an item");
    let first = handed(&app);
    app.tick();
    assert_eq!(handed(&app), first);
    if let Some(Overlay::Handover(ui)) = &mut app.overlay {
        ui.run_out();
    }
    app.tick();
    assert_ne!(handed(&app), first);
    assert!(screen(&mut app, 150, 60).contains("That code ran out"));
    press(&mut app, KeyCode::Esc);
    assert!(app.overlay.is_none());
    if let Screen::Vault(ui) = &mut app.screen {
        ui.engine.read_only = true;
    }
    run_named(&mut app, "receive an item");
    assert!(app.overlay.is_none());
    ctrl(&mut app, 'l');
}

/// A NAS that answers as DSM does, over plain HTTP, wanting a code at sign-in and holding one copy.
fn fake_nas(copy: Vec<u8>) -> String {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listen");
    let address = format!("http://{}", listener.local_addr().expect("address"));
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut asked = Vec::new();
            let mut part = [0u8; 4096];
            // The whole request: its head, and the body the head says follows.
            let asked = loop {
                let n = stream.read(&mut part).unwrap_or(0);
                asked.extend_from_slice(&part[..n]);
                let text = String::from_utf8_lossy(&asked).into_owned();
                let body = text.split_once("\r\n\r\n").map(|(head, body)| {
                    let length = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok()));
                    body.len() >= length.unwrap_or(0)
                });
                if n == 0 || body == Some(true) {
                    break text;
                }
            };
            let json = |body: &str| ("application/json", body.as_bytes().to_vec());
            let (kind, body) = if asked.contains("SYNO.API.Auth") {
                if asked.contains("482913") || asked.contains("device-1") {
                    json(r#"{"success":true,"data":{"sid":"s1","did":"device-1"}}"#)
                } else {
                    json(r#"{"success":false,"error":{"code":403}}"#)
                }
            } else if asked.contains("SYNO.FileStation.List") {
                json(r#"{"success":true,"data":{"total":1,"files":[{"name":"wmpass-backup-20261104-093000.wmbackup","isdir":false,"additional":{"size":9}}]}}"#)
            } else if asked.contains("SYNO.FileStation.Download") {
                ("application/octet-stream", copy.clone())
            } else {
                json(r#"{"success":false,"error":{"code":100}}"#)
            };
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = stream.write_all(&body);
        }
    });
    address
}

#[test]
fn a_vault_comes_back_from_a_nas_that_wants_a_code() {
    let dir = tempfile::tempdir().expect("dir");
    let made = vault(dir.path());
    let server = fake_nas(std::fs::read(made.path()).expect("vault file"));
    let mut app = App::over(made);
    ctrl(&mut app, 'l');
    ctrl(&mut app, 'b');
    for _ in 0..6 {
        press(&mut app, KeyCode::Right);
    }
    let form = screen(&mut app, 100, 30);
    for word in ["Synology", "Proton Drive", "nas.local or", "Certificate", "The NAS's own", "Restore into"] {
        assert!(form.contains(word), "{word}\n{form}");
    }
    let root = dir.path().join("restored");
    for line in [&server, "me", "nas-password", "/home/Drive/WM Pass"] {
        press(&mut app, KeyCode::Tab);
        typed(&mut app, line);
    }
    press(&mut app, KeyCode::Tab);
    press(&mut app, KeyCode::Tab);
    typed(&mut app, &root.to_string_lossy());
    let form = screen(&mut app, 100, 30);
    assert!(!form.contains("nas-password"), "{form}");
    press(&mut app, KeyCode::Enter);
    settle(&mut app);
    let asked = screen(&mut app, 100, 30);
    assert!(asked.contains("authenticator shows") && asked.contains("Code"), "{asked}");
    typed(&mut app, "482913");
    press(&mut app, KeyCode::Enter);
    settle(&mut app);
    let listed = screen(&mut app, 100, 30);
    assert!(listed.contains("1 copy there") && listed.contains("2026-11-04 09:30 UTC"), "{listed}");
    press(&mut app, KeyCode::Enter);
    settle(&mut app);
    assert!(app.overlay.is_none(), "{:?}", app.overlay);
    assert!(matches!(engine::unlock(&root, b"master-pw", None, 9), Ok(engine::Unlock::Opened(..))));
}

#[test]
#[ignore = "prints screens to look at"]
fn print_restore_screens() {
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    ctrl(&mut app, 'l');
    ctrl(&mut app, 'b');
    for _ in 0..crate::restore::Kind::ALL.len() {
        println!("{}", screen(&mut app, 84, 30));
        press(&mut app, KeyCode::Right);
    }
    println!("{}", screen(&mut app, 60, 16));
}

/// The app's folder with a vault in it, another nested in that, and an item in each.
/// Answers the nested one's file name.
fn nested_folder(root: &std::path::Path) -> (Box<engine::Engine>, String) {
    use wmpass_session::{Call, Service};
    let made = engine::create(root, "Personal", b"master-pw", 3).expect("create");
    let path = made.path().to_owned();
    made.lock();
    // The apps make nested vaults, through the same engine.
    let mut service = Service::new(4);
    let file = std::fs::read(&path).expect("file");
    let now = engine::now_ms();
    let opened = service.call("vault.open", Call { args: "{}", secret: b"master-pw", blobs: &[&file], now_ms: now, ..Call::default() }).expect("open");
    let handle = serde_json::from_str::<serde_json::Value>(&opened.json).expect("json")["handle"].as_u64().expect("handle");
    let args = json!({"name": "Work", "kdf": {"m_kib": 64 * 1024}}).to_string();
    let linked = service.call("linked.create", Call { handle, args: &args, secret: b"work-pw", now_ms: now, ..Call::default() }).expect("nested");
    let name = serde_json::from_str::<serde_json::Value>(&linked.json).expect("json")["file"].as_str().expect("name").to_owned();
    crate::app_folder::write(&crate::app_folder::linked_path(root, &name).expect("plain"), &linked.blobs[0]).expect("write");
    let saved = service.call("vault.save", Call { handle, args: "{}", now_ms: now, ..Call::default() }).expect("save");
    crate::app_folder::write(&path, &saved.blobs[0]).expect("write");
    let engine::Unlock::Opened(mut engine, _) = engine::unlock(root, b"master-pw", None, 3).expect("opens") else { panic!("did not open") };
    engine.create("note", "At home", &serde_json::Map::new(), &[]).expect("note");
    (engine, name)
}

/// Every file under a folder but door state, with what it holds.
fn contents(root: &std::path::Path) -> std::collections::BTreeMap<std::path::PathBuf, Vec<u8>> {
    let mut out = std::collections::BTreeMap::new();
    let mut left = vec![root.to_owned()];
    while let Some(dir) = left.pop() {
        for entry in std::fs::read_dir(&dir).expect("folder").flatten() {
            let path = entry.path();
            if path.is_dir() { left.push(path) } else { drop(out.insert(path.clone(), std::fs::read(&path).expect("file"))) }
        }
    }
    out
}

fn titles(app: &mut App) -> Vec<String> {
    let Screen::Vault(ui) = &mut app.screen else { panic!("locked") };
    ui.engine.list("", "").expect("list").into_iter().map(|r| r.title).collect()
}

#[test]
fn a_nested_vault_opens_saves_to_its_own_file_and_comes_back() {
    let dir = tempfile::tempdir().expect("dir");
    let root = dir.path();
    let (engine, file) = nested_folder(root);
    let parent = engine.path().to_owned();
    let mut app = App::over(engine);
    let before = contents(root);
    ctrl(&mut app, 'o');
    assert!(screen(&mut app, 100, 30).contains("Work"));
    press(&mut app, KeyCode::Enter);
    assert!(titles(&mut app).is_empty(), "nothing of the outer one shows");
    assert!(screen(&mut app, 120, 34).contains("Personal › Work"));
    assert_eq!(contents(root), before, "opening one writes nothing");

    let child = crate::app_folder::linked_path(root, &file).expect("plain");
    let attached = dir.path().join("plan.txt");
    std::fs::write(&attached, b"plans").expect("file");
    let Screen::Vault(ui) = &mut app.screen else { panic!("locked") };
    let id = ui.engine.create("note", "At work", &serde_json::Map::new(), &[]).expect("note");
    ui.engine.add_attachment(&id, &attached).expect("attached");
    let after = contents(root);
    let changed: Vec<_> = after.iter().filter(|(path, bytes)| before.get(*path) != Some(bytes) && **path != attached).map(|(path, _)| path.clone()).collect();
    assert_eq!(changed.len(), 2, "{changed:?}");
    assert!(changed.contains(&child) && changed.iter().any(|p| p.starts_with(root.join("blobs").join(&file))), "{changed:?}");
    let blob = ui.engine.detail(&id).expect("item").attachment_list[0].blob.clone();
    assert_eq!(ui.engine.open_attachment(&id, &blob).expect("opens").as_slice(), b"plans");

    // What belongs to the outer vault is not done to this one.
    for name in ["Change the vault password", "Rename the vault", "Add a new device", "Duress", "Emergency kit", "Open a vault nested"] {
        run_named(&mut app, name);
        assert!(app.overlay.is_none(), "{name}");
        assert!(app.toast.as_ref().is_some_and(|t| t.text.contains("Personal")), "{name}");
    }

    ctrl(&mut app, 'o');
    assert_eq!(titles(&mut app), ["At home"]);
    let Screen::Vault(ui) = &mut app.screen else { panic!("locked") };
    assert_eq!((ui.engine.path(), ui.engine.nested_in()), (parent.as_path(), None));
    ui.engine.create("note", "Back home", &serde_json::Map::new(), &[]).expect("note");
    assert_eq!(std::fs::read(&child).expect("file"), after[&child], "nor does the outer one write to it");
    app.command(crate::app::Command::LeaveNested);
    assert_eq!(titles(&mut app).len(), 2, "there is nothing further out");

    ctrl(&mut app, 'o');
    press(&mut app, KeyCode::Enter);
    assert_eq!(titles(&mut app), ["At work"]);
}

#[test]
fn locking_a_nested_vault_drops_both_and_asks_for_the_outer_one() {
    let dir = tempfile::tempdir().expect("dir");
    let (engine, _) = nested_folder(dir.path());
    let parent = engine.path().to_string_lossy().into_owned();
    let mut app = App::over(engine);
    ctrl(&mut app, 'o');
    press(&mut app, KeyCode::Enter);
    app.prefs.lock_minutes = 5;
    assert!(app.idle_for_test(std::time::Duration::from_secs(301)));
    app.tick();
    let Screen::Door(door) = &app.screen else { panic!("still open") };
    assert_eq!(door.path.text(), parent, "the box names the vault a password opens");
    typed(&mut app, "master-pw");
    press(&mut app, KeyCode::Enter);
    app.finish_for_test();
    assert_eq!(titles(&mut app), ["At home"]);
}

#[test]
fn a_nested_vault_takes_in_changes_and_never_comes_back_from_a_wipe() {
    let dir = tempfile::tempdir().expect("dir");
    let root = dir.path();
    let (mut here, file) = nested_folder(root);
    let engine::Unlock::Opened(mut there, _) = engine::unlock(root, b"master-pw", None, 8).expect("opens") else { panic!("did not open") };
    here.enter_nested(&file).expect("opens");
    assert!(here.enter_nested(&file).is_err(), "one at a time");
    there.enter_nested(&file).expect("opens");
    here.create("note", "From here", &serde_json::Map::new(), &[]).expect("note");
    there.create("note", "From there", &serde_json::Map::new(), &[]).expect("note");
    assert!(here.pull().expect("merges"));
    assert_eq!(here.list("", "").expect("list").len(), 2);

    // Settings live in the outer vault, whichever is on screen.
    let mut values = serde_json::Map::new();
    values.insert("tui_theme".into(), "paper".into());
    let child = crate::app_folder::linked_path(root, &file).expect("plain");
    let was = std::fs::read(&child).expect("file");
    here.sync_settings(values).expect("synced");
    assert_eq!(here.synced_settings().expect("settings")["tui_theme"], "paper");
    assert_eq!(std::fs::read(&child).expect("file"), was);
    assert_eq!(here.name, "Work");
    assert!(there.leave_nested());
    there.pull().expect("merges");
    assert_eq!(there.synced_settings().expect("settings")["tui_theme"], "paper");

    // Some other file in its place is left alone.
    std::fs::write(&child, b"something else").expect("file");
    assert!(here.create("note", "Lost", &serde_json::Map::new(), &[]).unwrap_err().contains("not saved"));
    assert_eq!(std::fs::read(&child).expect("file"), b"something else");

    crate::app_folder::wipe(root);
    assert!(here.create("note", "Late", &serde_json::Map::new(), &[]).unwrap_err().contains("no longer on this computer"));
    let attached = root.join("late.txt");
    std::fs::write(&attached, b"late").expect("file");
    assert!(here.add_attachment("any", &attached).is_err());
    assert!(!root.join("linked").exists() && !root.join("blobs").exists());
}

#[test]
fn a_nested_vaults_file_name_leads_nowhere_else() {
    let root = std::path::Path::new("/r");
    for name in ["", ".", "..", "../vaults/a", "a/b", "a\\b", "/etc/x", "a.part"] {
        assert_eq!(crate::app_folder::linked_path(root, name), None, "{name}");
    }
    assert_eq!(crate::app_folder::linked_path(root, "0a1b"), Some("/r/linked/0a1b".into()));
    // A folder that only happens to have the name is not the app's.
    assert_eq!(crate::store::blob_dir(std::path::Path::new("/r/linked/mine.wmvault")), std::path::Path::new("/r/linked/mine.blobs"));
}

#[test]
fn a_restore_shows_a_whole_fingerprint_before_it_goes_on() {
    use crate::restore::{Stage, Trust, certificate_text};
    let dir = tempfile::tempdir().expect("dir");
    let mut app = App::over(vault(dir.path()));
    ctrl(&mut app, 'l');
    ctrl(&mut app, 'b');
    // The SHA-256 of nothing at all, as a pin.
    let pin = "47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU=".to_owned();
    let shown = certificate_text(&pin);
    let Some(Overlay::Restore(ui)) = &mut app.overlay else { panic!("no form") };
    ui.stage = Stage::Trust { what: Trust::Certificate(pin), fingerprint: shown.clone() };
    for (width, height) in [(100, 30), (60, 20)] {
        let page = screen(&mut app, width, height);
        let words = page.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(words.contains("Your password has not been sent yet"), "{page}");
        assert!(shown.split(':').collect::<Vec<_>>().chunks(8).all(|part| page.contains(&part.join(":"))), "{page}");
    }
}

/// Puts a folder where a file is written on its way to `path`, so that no write to it works.
fn block(path: &std::path::Path) -> std::path::PathBuf {
    let through = |end: &str| path.with_file_name(format!("{}{end}", path.file_name().expect("name").to_string_lossy()));
    let through = if path.extension().is_some() { through(".tmp") } else { through(".part") };
    std::fs::create_dir(&through).expect("folder");
    through
}

fn type_password(app: &mut App) {
    typed(app, "master-pw");
    press(app, KeyCode::Enter);
    app.finish_for_test();
}

fn toast(app: &App) -> String {
    app.toast.as_ref().map(|t| t.text.clone()).unwrap_or_default()
}

fn add(app: &mut App, title: &str) -> Result<String, String> {
    let Screen::Vault(ui) = &mut app.screen else { panic!("locked") };
    ui.engine.create("note", title, &serde_json::Map::new(), &[])
}

fn held_in(folder: &std::path::Path) -> usize {
    std::fs::read_dir(folder.join("held")).map_or(0, Iterator::count)
}

#[test]
fn a_lock_and_a_panic_come_before_a_save_that_fails() {
    let dir = tempfile::tempdir().expect("dir");
    let root = dir.path();
    let engine = engine::create(root, "Personal", b"master-pw", 3).expect("create");
    let path = engine.path().to_owned();
    let mut app = App::over(Box::new(engine));
    for (n, panic) in [false, true].into_iter().enumerate() {
        let title = if panic { "Before the panic" } else { "Before the lock" };
        let blocked = block(&path);
        let was = std::fs::read(&path).expect("file");
        add(&mut app, title).unwrap_err();
        add(&mut app, "And another").unwrap_err();
        if panic {
            run_named(&mut app, "Lock and refuse");
            press(&mut app, KeyCode::Enter);
        } else {
            ctrl(&mut app, 'l');
        }
        assert!(matches!(app.screen, Screen::Door(_)), "it is locked");
        assert_eq!(held_in(root), 1, "one sealed copy, however many changes");
        for (file, bytes) in contents(&root.join("held")) {
            assert!(!bytes.windows(title.len()).any(|w| w == title.as_bytes()), "{} is sealed", file.display());
        }
        assert_eq!(std::fs::read(&path).expect("file"), was);
        if panic {
            assert!(crate::app_folder::DoorState::load(root).waiting(engine::now_ms()).is_some());
            let mut door = crate::app_folder::DoorState::load(root);
            door.opened();
            door.save(root);
        }

        // Still no room at the next unlock: the change shows, and its copy stays.
        type_password(&mut app);
        assert!(titles(&mut app).contains(&title.to_owned()));
        assert!(toast(&app).contains("The change is back in"), "{}", toast(&app));
        ctrl(&mut app, 'l');
        assert_eq!(held_in(root), 1);

        std::fs::remove_dir(&blocked).expect("clear");
        type_password(&mut app);
        assert!(toast(&app).contains("The change is back in"), "{}", toast(&app));
        assert_eq!(held_in(root), 0, "it goes once the vault is written");
        ctrl(&mut app, 'l');
        type_password(&mut app);
        assert!(!toast(&app).contains("The change"), "said once: {}", toast(&app));
        assert_eq!(titles(&mut app).len(), 2 * (n + 1), "nothing is there twice");
    }
}

#[test]
fn a_nested_vault_that_cannot_be_saved_locks_and_gets_its_change_back() {
    let dir = tempfile::tempdir().expect("dir");
    let root = dir.path();
    let (engine, file) = nested_folder(root);
    let child = crate::app_folder::linked_path(root, &file).expect("plain");
    let mut app = App::over(engine);
    app.prefs.lock_minutes = 5;
    let go_in = |app: &mut App| {
        ctrl(app, 'o');
        press(app, KeyCode::Enter);
    };

    // The lock after a quiet spell, and the next unlock writes the nested one without going in.
    go_in(&mut app);
    let blocked = block(&child);
    add(&mut app, "At work").unwrap_err();
    assert!(app.idle_for_test(std::time::Duration::from_secs(301)));
    app.tick();
    assert!(matches!(app.screen, Screen::Door(_)), "it is locked");
    type_password(&mut app);
    assert!(toast(&app).contains("Work could not be saved"), "{}", toast(&app));
    assert_eq!(held_in(root), 1);
    ctrl(&mut app, 'l');
    std::fs::remove_dir(&blocked).expect("clear");
    type_password(&mut app);
    assert!(toast(&app).contains("last change to Work was not saved"), "{}", toast(&app));
    assert_eq!(held_in(root), 0);
    go_in(&mut app);
    assert_eq!(titles(&mut app), ["At work"]);

    // Leaving it keeps the change too, and a new key for the vault around it takes the copy along.
    let blocked = block(&child);
    add(&mut app, "Late").unwrap_err();
    ctrl(&mut app, 'o');
    assert_eq!(titles(&mut app), ["At home"]);
    assert!(toast(&app).contains("Work could not be saved"), "{}", toast(&app));
    let Screen::Vault(ui) = &mut app.screen else { panic!("locked") };
    ui.engine.rekey("master-pw").expect("rekey");
    assert_eq!(held_in(root), 1);
    std::fs::remove_dir(&blocked).expect("clear");
    go_in(&mut app);
    assert_eq!(titles(&mut app).len(), 2);
    assert_eq!(held_in(root), 0);

    // A wipe takes what is held with it.
    block(&child);
    add(&mut app, "Gone").unwrap_err();
    assert_eq!(held_in(root), 1);
    crate::app_folder::wipe(root);
    assert_eq!(held_in(root), 0);
}

#[test]
fn a_vault_on_its_own_locks_with_no_room_for_a_copy_either() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("t.wmvault");
    let mut app = App::over(vault(dir.path()));
    let blocked = block(&path);
    add(&mut app, "Late").unwrap_err();
    ctrl(&mut app, 'l');
    assert!(matches!(app.screen, Screen::Door(_)), "it is locked");
    std::fs::remove_dir(&blocked).expect("clear");
    type_password(&mut app);
    assert!(titles(&mut app).contains(&"Late".to_owned()));

    // The app's folder, with a file where the copies go.
    let root = dir.path().join("app");
    std::fs::create_dir(&root).expect("folder");
    let engine = engine::create(&root, "Personal", b"master-pw", 3).expect("create");
    let path = engine.path().to_owned();
    let mut app = App::over(Box::new(engine));
    let blocked = block(&path);
    std::fs::write(root.join("held"), b"").expect("file");
    add(&mut app, "No room").unwrap_err();
    ctrl(&mut app, 'l');
    let Screen::Door(door) = &app.screen else { panic!("still open") };
    assert!(door.notice.as_deref().is_some_and(|n| n.contains("does not fit on the disk")), "{:?}", door.notice);
    std::fs::remove_file(root.join("held")).expect("clear");
    crate::held::retry();
    assert_eq!(held_in(&root), 1, "it is written once there is room");
    std::fs::remove_dir(&blocked).expect("clear");
    type_password(&mut app);
    assert_eq!(titles(&mut app), ["No room"]);
    assert_eq!(held_in(&root), 0);
}
