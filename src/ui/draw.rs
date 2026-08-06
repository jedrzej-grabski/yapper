use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, Clear, Paragraph, Wrap};
use unicode_width::UnicodeWidthStr;

use super::app::{App, Screen, Stage, ToastKind};
use super::frog;
use crate::config::Backend;

const ACCENT: Color = Color::Rgb(112, 191, 91);
const DIM: Color = Color::Rgb(128, 132, 128);
const MORSEL: Color = Color::Rgb(240, 202, 92);
const BAD: Color = Color::Rgb(231, 106, 106);

/// Below this height the frog is dropped so the feed stays usable.
const FROG_MIN_HEIGHT: u16 = 22;

pub fn draw(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    match app.screen {
        Screen::PromptEditor => draw_editor(frame, app, area),
        _ => draw_main(frame, app, area),
    }
    match app.screen {
        Screen::Help => draw_help(frame, area),
        Screen::ConfirmPost => draw_confirm(frame, app, area),
        Screen::ConfirmClear => draw_confirm_clear(frame, app, area),
        _ => {}
    }
}

fn draw_main(frame: &mut Frame, app: &mut App, area: Rect) {
    let show_frog = area.height >= FROG_MIN_HEIGHT;
    let frog_height = if show_frog { frog::HEIGHT + 2 } else { 0 };

    let [head, body, prompt, status] = Layout::vertical([
        Constraint::Length(frog_height),
        Constraint::Min(3),
        Constraint::Length(3),
        Constraint::Length(1),
    ])
    .areas(area);

    if show_frog {
        draw_frog(frame, app, head);
    }
    if app.screen == Screen::Summary {
        draw_summary(frame, app, body);
    } else {
        draw_feed(frame, app, body);
    }
    draw_prompt(frame, app, prompt);
    draw_status(frame, app, status);
}

fn draw_frog(frame: &mut Frame, app: &App, area: Rect) {
    // The frog takes whatever is left over: the tongue and the note riding it run
    // out well past the 27-column barrel, so on a wide terminal that space is the
    // animation. Every fact line is kept under 32 so this stays narrow.
    let [pond, facts] =
        Layout::horizontal([Constraint::Min(28), Constraint::Length(34)]).areas(area);

    let art = frog::render(&app.mood, app.tick);
    frame.render_widget(Paragraph::new(art), inset(pond));

    let backend = match app.config.backend {
        Backend::ClaudeCli => "claude CLI",
        Backend::Anthropic => "Anthropic API",
    };
    let fed = app.entries.len();
    let lines = vec![
        fact(
            "belly",
            format!("{}  {}", frog::belly(fed), plural(fed, "yap")),
        ),
        fact("sessions", format!("{} today", app.sessions_today)),
        fact("engine", backend.to_string()),
        fact("model", app.config.model.clone()),
        Line::default(),
        Line::from(Span::styled(state_line(app), Style::new().fg(MORSEL))),
    ];
    frame.render_widget(Paragraph::new(lines), inset(facts));
}

fn fact(label: &'static str, value: String) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!("{label:<9}"), Style::new().fg(DIM)),
        Span::raw(value),
    ])
}

fn plural(count: usize, word: &str) -> String {
    if count == 1 {
        format!("{count} {word}")
    } else {
        format!("{count} {word}s")
    }
}

fn state_line(app: &App) -> String {
    match app.stage {
        Stage::Working => {
            const FRAMES: [&str; 8] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧"];
            let spin = FRAMES[(app.tick / 2) as usize % FRAMES.len()];
            format!("{spin} digesting your day…")
        }
        Stage::Ready => "ready — Tab to read it".into(),
        Stage::Failed => "it choked — Tab for details".into(),
        Stage::Idle => {
            if app.entries.is_empty() {
                "hungry. what are you doing?".into()
            } else {
                "waiting for more.".into()
            }
        }
    }
}

fn draw_feed(frame: &mut Frame, app: &mut App, area: Rect) {
    let block = titled(format!("swallowed today · {}", app.date.format("%a %-d %b")));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    if app.entries.is_empty() {
        let hint = Paragraph::new(Text::from(vec![
            Line::default(),
            Line::from(Span::styled(
                "  Nothing yet. Type a sentence and hit Enter — the frog will take it.",
                Style::new().fg(DIM),
            )),
            Line::from(Span::styled(
                "  Short and specific beats tidy. It reads your Claude Code sessions too.",
                Style::new().fg(DIM),
            )),
        ]));
        frame.render_widget(hint, inner);
        return;
    }

    let lines: Vec<Line> = app
        .entries
        .iter()
        .map(|entry| {
            Line::from(vec![
                Span::styled(format!("{}  ", entry.clock()), Style::new().fg(DIM)),
                Span::raw(entry.text.clone()),
            ])
        })
        .collect();

    let plain = app
        .entries
        .iter()
        .map(|entry| format!("{}  {}", entry.clock(), entry.text))
        .collect::<Vec<_>>()
        .join("\n");

    let paragraph = Paragraph::new(lines).wrap(Wrap { trim: false });
    let total = wrapped_height(&plain, inner.width);
    let max_scroll = total.saturating_sub(inner.height);
    app.feed_scroll = app.feed_scroll.min(max_scroll);
    frame.render_widget(paragraph.scroll((app.feed_scroll, 0)), inner);
}

fn draw_summary(frame: &mut Frame, app: &mut App, area: Rect) {
    let title = match app.stage {
        Stage::Working => "spitting it out…".to_string(),
        Stage::Failed => "it choked".to_string(),
        _ => "your day, Slack-ready".to_string(),
    };
    let block = titled(title);
    let inner = block.inner(area);
    frame.render_widget(block, area);

    if let Some(error) = &app.error {
        let body = Paragraph::new(Text::from(vec![
            Line::default(),
            Line::from(Span::styled(error.clone(), Style::new().fg(BAD))),
            Line::default(),
            Line::from(Span::styled(
                "^R to try again · ^P to edit the prompt · Tab to go back",
                Style::new().fg(DIM),
            )),
        ]))
        .wrap(Wrap { trim: false });
        frame.render_widget(body, inner);
        return;
    }

    let paragraph = Paragraph::new(app.summary.clone()).wrap(Wrap { trim: false });
    let total = wrapped_height(&app.summary, inner.width);
    let max_scroll = total.saturating_sub(inner.height);
    app.summary_scroll = app.summary_scroll.min(max_scroll);
    frame.render_widget(paragraph.scroll((app.summary_scroll, 0)), inner);
}

fn draw_prompt(frame: &mut Frame, app: &App, area: Rect) {
    let block = Block::bordered().border_style(Style::new().fg(if app.screen == Screen::Yapping {
        ACCENT
    } else {
        DIM
    }));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let marker = "❯ ";
    let width = inner.width.saturating_sub(marker.chars().count() as u16) as usize;
    let (visible, cursor) = app.input.view(width);

    let line = if visible.is_empty() && app.screen != Screen::Yapping {
        Line::from(vec![
            Span::styled(marker, Style::new().fg(DIM)),
            Span::styled("Tab to come back and keep yapping", Style::new().fg(DIM)),
        ])
    } else {
        Line::from(vec![
            Span::styled(marker, Style::new().fg(ACCENT)),
            Span::raw(visible),
        ])
    };
    frame.render_widget(Paragraph::new(line), inner);

    if app.screen == Screen::Yapping {
        let x = inner.x + marker.chars().count() as u16 + cursor as u16;
        frame.set_cursor_position((x.min(inner.right().saturating_sub(1)), inner.y));
    }
}

fn draw_status(frame: &mut Frame, app: &App, area: Rect) {
    if let Some(toast) = &app.toast {
        let colour = if toast.kind == ToastKind::Bad { BAD } else { ACCENT };
        let line = Line::from(Span::styled(
            format!(" {}", toast.text),
            Style::new().fg(colour).add_modifier(Modifier::BOLD),
        ));
        frame.render_widget(Paragraph::new(line), area);
        return;
    }

    let keys = match app.screen {
        Screen::Summary => " ^Y copy · ^K post to Slack · ^S save · ^R redo · ^P prompt · Tab back",
        _ => " Enter feed it · ^S summarise · ^X throw up · ^P prompt · ? help · ^C quit",
    };
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(keys, Style::new().fg(DIM)))),
        area,
    );
}

fn draw_editor(frame: &mut Frame, app: &mut App, area: Rect) {
    let [body, status] =
        Layout::vertical([Constraint::Min(3), Constraint::Length(1)]).areas(area);

    let block = titled("system prompt — how the frog writes your summary".to_string());
    let inner = block.inner(body);
    frame.render_widget(block, body);

    app.editor.follow_cursor(inner.height as usize);
    let scroll = app.editor.scroll;
    let lines: Vec<Line> = app
        .editor
        .lines()
        .into_iter()
        .skip(scroll)
        .take(inner.height as usize)
        .map(Line::from)
        .collect();
    frame.render_widget(Paragraph::new(lines), inner);

    let (row, col) = app.editor.cursor();
    let y = inner.y + (row.saturating_sub(scroll)) as u16;
    let x = inner.x + col as u16;
    if y < inner.bottom() {
        frame.set_cursor_position((x.min(inner.right().saturating_sub(1)), y));
    }

    let hint = if app.editor.dirty {
        " ^S save · ^R reset to default · Esc discard   (unsaved)"
    } else {
        " ^S save · ^R reset to default · Esc back"
    };
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(hint, Style::new().fg(DIM)))),
        status,
    );
}

fn draw_help(frame: &mut Frame, area: Rect) {
    let lines = vec![
        Line::from(Span::styled(
            "  yapper  ",
            Style::new().fg(ACCENT).add_modifier(Modifier::BOLD),
        )),
        Line::default(),
        Line::from("  Leave this open. Whenever you do something, type a sentence"),
        Line::from("  and press Enter. The frog eats it. At the end of the day it"),
        Line::from("  reads your notes plus the Claude Code sessions you ran and"),
        Line::from("  spits out a Slack-ready summary."),
        Line::default(),
        help_key("Enter", "feed the frog"),
        help_key("^S", "summarise the day"),
        help_key("^P", "edit the system prompt"),
        help_key("^Y", "copy the summary"),
        help_key("^K", "post it to Slack"),
        help_key("^X", "throw it all up — clears today's yaps"),
        help_key("^W / ^U", "delete a word / the line"),
        help_key("↑ ↓", "scroll"),
        help_key("Tab", "switch between notes and summary"),
        help_key("^C", "quit"),
        Line::default(),
        Line::from(Span::styled(
            "  any key to go back",
            Style::new().fg(DIM),
        )),
    ];
    let height = lines.len() as u16 + 2;
    let panel = centred(area, 64, height.min(area.height));
    frame.render_widget(Clear, panel);
    frame.render_widget(
        Paragraph::new(lines).block(Block::bordered().border_style(Style::new().fg(ACCENT))),
        panel,
    );
}

fn help_key(key: &'static str, what: &'static str) -> Line<'static> {
    Line::from(vec![
        Span::raw("  "),
        Span::styled(format!("{key:<10}"), Style::new().fg(ACCENT)),
        Span::styled(what, Style::new().fg(DIM)),
    ])
}

fn draw_confirm(frame: &mut Frame, app: &App, area: Rect) {
    let preview: String = app.summary.lines().take(2).collect::<Vec<_>>().join(" ");
    let lines = vec![
        Line::default(),
        Line::from(Span::styled(
            "  Post this to Slack?",
            Style::new().fg(MORSEL).add_modifier(Modifier::BOLD),
        )),
        Line::default(),
        Line::from(Span::styled(
            format!("  {}…", truncate(&preview, 56)),
            Style::new().fg(DIM),
        )),
        Line::default(),
        Line::from(Span::styled(
            "  This cannot be unsent.",
            Style::new().fg(DIM),
        )),
        Line::default(),
        Line::from(vec![
            Span::raw("  "),
            Span::styled("y", Style::new().fg(ACCENT).add_modifier(Modifier::BOLD)),
            Span::raw(" post it   "),
            Span::styled("any other key", Style::new().fg(DIM)),
            Span::raw(" cancel"),
        ]),
        Line::default(),
    ];
    let panel = centred(area, 64, lines.len() as u16 + 2);
    frame.render_widget(Clear, panel);
    frame.render_widget(
        Paragraph::new(lines).block(Block::bordered().border_style(Style::new().fg(MORSEL))),
        panel,
    );
}

fn draw_confirm_clear(frame: &mut Frame, app: &App, area: Rect) {
    let count = app.entries.len();
    let lines = vec![
        Line::default(),
        Line::from(Span::styled(
            "  Throw it all up?",
            Style::new().fg(BAD).add_modifier(Modifier::BOLD),
        )),
        Line::default(),
        Line::from(Span::styled(
            format!(
                "  The frog empties its belly: {} from today, gone for good.",
                plural(count, "yap")
            ),
            Style::new().fg(DIM),
        )),
        Line::default(),
        Line::from(vec![
            Span::raw("  "),
            Span::styled("y", Style::new().fg(BAD).add_modifier(Modifier::BOLD)),
            Span::raw(" throw up   "),
            Span::styled("any other key", Style::new().fg(DIM)),
            Span::raw(" cancel"),
        ]),
        Line::default(),
    ];
    let panel = centred(area, 64, lines.len() as u16 + 2);
    frame.render_widget(Clear, panel);
    frame.render_widget(
        Paragraph::new(lines).block(Block::bordered().border_style(Style::new().fg(BAD))),
        panel,
    );
}

/// How many rows `text` occupies once wrapped to `width`.
///
/// ratatui can report this itself, but only behind an unstable feature, so this
/// mirrors its greedy word wrap instead. It is used purely to clamp scrolling, so
/// being a row out on a pathological line is harmless.
fn wrapped_height(text: &str, width: u16) -> u16 {
    if width == 0 {
        return 0;
    }
    let width = width as usize;
    let mut rows: usize = 0;
    for line in text.split('\n') {
        if line.trim().is_empty() {
            rows += 1;
            continue;
        }
        let mut used = 0usize;
        let mut started = false;
        for word in line.split(' ').filter(|word| !word.is_empty()) {
            let word_width = UnicodeWidthStr::width(word);
            if !started {
                rows += 1;
                used = word_width;
                started = true;
            } else if used + 1 + word_width <= width {
                used += 1 + word_width;
            } else {
                rows += 1;
                used = word_width;
            }
            // A word wider than the viewport spills onto further rows.
            if word_width > width {
                rows += (word_width - 1) / width;
                used = word_width % width;
            }
        }
        if !started {
            rows += 1;
        }
    }
    rows.max(1).min(u16::MAX as usize) as u16
}

fn truncate(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_string();
    }
    text.chars().take(limit).collect()
}

fn titled(title: String) -> Block<'static> {
    Block::bordered()
        .title(Line::from(Span::styled(
            format!(" {title} "),
            Style::new().fg(ACCENT),
        )))
        .border_style(Style::new().fg(DIM))
}

fn inset(area: Rect) -> Rect {
    Rect {
        x: area.x + 1,
        y: area.y + 1,
        width: area.width.saturating_sub(2),
        height: area.height.saturating_sub(1),
    }
}

fn centred(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    Rect {
        x: area.x + (area.width.saturating_sub(width)) / 2,
        y: area.y + (area.height.saturating_sub(height)) / 2,
        width,
        height,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::store::Entry;
    use chrono::{Local, TimeZone};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    fn at(hour: u32, minute: u32) -> chrono::DateTime<Local> {
        Local
            .with_ymd_and_hms(2026, 8, 3, hour, minute, 0)
            .single()
            .expect("a real local time")
    }

    fn app_with_entries() -> App {
        let mut app = App::for_test(Config::default());
        app.sessions_today = 4;
        app.entries = vec![
            Entry {
                at: at(9, 12),
                text: "started on the parser integration tests".into(),
            },
            Entry {
                at: at(11, 40),
                text: "standup — agreed to punt the migration to next sprint".into(),
            },
        ];
        app
    }

    fn render(app: &mut App, width: u16, height: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("a test terminal");
        terminal
            .draw(|frame| draw(frame, app))
            .expect("a clean draw");
        let buffer = terminal.backend().buffer().clone();
        (0..buffer.area.height)
            .map(|y| {
                (0..buffer.area.width)
                    .map(|x| buffer[(x, y)].symbol().to_string())
                    .collect::<String>()
                    .trim_end()
                    .to_string()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    #[ignore = "visual check: cargo test -- --ignored --nocapture snatch"]
    fn snatch() {
        for width in [80u16, 110] {
            let mut app = app_with_entries();
            app.mood = super::frog::Mood::Eating {
                frame: 4,
                text: "reviewed the access-review PR".into(),
            };
            println!("--- terminal {width} cols, tongue at full reach ---");
            println!("{}\n", render(&mut app, width, 24));
        }
    }

    #[test]
    #[ignore = "visual check: cargo test -- --ignored --nocapture readme"]
    fn readme() {
        let mut app = App::for_test(Config::default());
        app.sessions_today = 4;
        app.entries = vec![
            Entry {
                at: at(9, 12),
                text: "started on the parser integration tests".into(),
            },
            Entry {
                at: at(11, 40),
                text: "standup — punting the migration to next sprint".into(),
            },
        ];
        for ch in "fixed the timezone bug in the export job".chars() {
            app.input.insert(ch);
        }
        app.tick = 5; // past the blink window
        println!("{}", render(&mut app, 76, 22));
    }

    #[test]
    fn renders_the_main_screen() {
        let mut app = app_with_entries();
        let out = render(&mut app, 84, 28);
        println!("\n{out}\n");
        assert!(out.contains("belly"), "{out}");
        assert!(out.contains("started on the parser integration tests"), "{out}");
        assert!(out.contains("summarise"), "{out}");
    }

    #[test]
    fn renders_the_summary_screen() {
        let mut app = app_with_entries();
        app.screen = Screen::Summary;
        app.stage = Stage::Ready;
        app.summary = "*Platform*\n• Fixed the timezone bug in the export job\n• Landed retries for webhook delivery".into();
        let out = render(&mut app, 84, 28);
        println!("\n{out}\n");
        assert!(out.contains("Slack-ready"), "{out}");
        assert!(out.contains("timezone bug in the export job"), "{out}");
    }

    #[test]
    fn renders_the_clear_confirmation() {
        let mut app = app_with_entries();
        app.screen = Screen::ConfirmClear;
        let out = render(&mut app, 84, 28);
        println!("\n{out}\n");
        assert!(out.contains("Throw it all up?"), "{out}");
        assert!(out.contains("2 yaps"), "{out}");
    }

    #[test]
    fn renders_the_prompt_editor() {
        let mut app = app_with_entries();
        app.screen = Screen::PromptEditor;
        let out = render(&mut app, 84, 20);
        println!("\n{out}\n");
        assert!(out.contains("system prompt"), "{out}");
    }

    #[test]
    fn drops_the_frog_on_a_short_terminal_without_panicking() {
        let mut app = app_with_entries();
        let out = render(&mut app, 84, 10);
        assert!(!out.contains("belly"), "frog should be hidden:\n{out}");
        assert!(out.contains("started on the parser"), "{out}");
    }

    #[test]
    fn survives_absurdly_small_terminals() {
        let mut app = app_with_entries();
        for (w, h) in [(1, 1), (4, 3), (10, 5), (20, 24)] {
            render(&mut app, w, h);
        }
    }

    #[test]
    fn wrapped_height_counts_word_wrap() {
        assert_eq!(wrapped_height("", 10), 1);
        assert_eq!(wrapped_height("short", 10), 1);
        assert_eq!(wrapped_height("aaa bbb ccc", 7), 2);
        assert_eq!(wrapped_height("one\ntwo", 10), 2);
        assert_eq!(wrapped_height("supercalifragilistic", 10), 2);
    }
}
