//! The frog. It waits, it blinks, it snatches whatever you type, it digests, it
//! spits out a summary.
//!
//! Every frame is fixed-width by construction: the body barrel is 27 columns and
//! the eyes are centred on columns 8 and 18, so nothing shifts between frames
//! except what is meant to move.

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

const BODY: Color = Color::Rgb(112, 191, 91);
const PUPIL: Color = Color::Rgb(250, 250, 240);
const TONGUE: Color = Color::Rgb(232, 106, 140);
const MORSEL: Color = Color::Rgb(240, 202, 92);

/// Inner width of the body, between the two walls.
const INNER: usize = 25;

pub const EAT_FRAMES: u8 = 12;
pub const SPIT_FRAMES: u8 = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mood {
    /// Sitting there, breathing, occasionally blinking.
    Idle,
    /// You are mid-sentence. It leans in.
    Listening,
    /// Mid-snatch. Carries the text being eaten so it can ride the tongue in.
    Eating { frame: u8, text: String },
    /// A summary is being generated. Eyes shut, chewing.
    Digesting,
    /// The summary just landed.
    Spitting { frame: u8 },
}

impl Mood {
    pub fn is_busy(&self) -> bool {
        matches!(self, Self::Eating { .. } | Self::Spitting { .. })
    }
}

fn body() -> Style {
    Style::new().fg(BODY)
}

/// How tall every frame is, so the layout can reserve space without flicker.
pub const HEIGHT: u16 = 9;

pub fn render(mood: &Mood, tick: u64) -> Vec<Line<'static>> {
    // A blink every four seconds, held for two ticks.
    let blinking = tick % 40 < 2;
    // Slow throat pulse, four steps over roughly three seconds.
    let breath = (tick / 8) % 4;

    match mood {
        Mood::Idle => {
            let pupil = if blinking { "-" } else { "o" };
            let mouth = if breath == 1 || breath == 3 {
                "\\_______/"
            } else {
                "\\_________/"
            };
            frame(pupil, MouthRow::Closed(mouth), breath == 2)
        }
        Mood::Listening => {
            let pupil = if blinking { "^" } else { "O" };
            frame(pupil, MouthRow::Closed("\\___vvv___/"), false)
        }
        Mood::Eating { frame: step, text } => eating(*step, text),
        Mood::Digesting => {
            let mouth = match (tick / 3) % 4 {
                0 => "\\___vvv___/",
                1 => "\\___^^^___/",
                2 => "\\___vvv___/",
                _ => "\\____o____/",
            };
            frame("_", MouthRow::Closed(mouth), (tick / 3) % 2 == 0)
        }
        Mood::Spitting { frame: step } => spitting(*step),
    }
}

enum MouthRow {
    Closed(&'static str),
    Tongue {
        extend: usize,
        gap: usize,
        text: String,
    },
}

/// The barrel is symmetric about the mouth and belly rows: the left wall steps in
/// 3, 2, 1, 1, 2, 3. Both middle rows must stay at column 1 or the mouth juts out.
fn frame(pupil: &str, mouth: MouthRow, rumble: bool) -> Vec<Line<'static>> {
    vec![
        Line::from(Span::styled("       .-.       .-.", body())),
        eye_row(pupil),
        Line::from(Span::styled("  .---------------------.", body())),
        Line::from(Span::styled(" /                       \\", body())),
        mouth_row(mouth),
        belly_row(rumble),
        Line::from(Span::styled(" \\                       /", body())),
        Line::from(Span::styled("  '---------------------'", body())),
        Line::from(Span::styled("    //               \\\\", body())),
    ]
}

fn belly_row(rumble: bool) -> Line<'static> {
    if !rumble {
        return Line::from(Span::styled("|                         |", body()));
    }
    // Something in there is being worked on.
    Line::from(vec![
        Span::styled("|         ", body()),
        Span::styled("≈ ≈ ≈", Style::new().fg(MORSEL)),
        Span::styled("           |", body()),
    ])
}

fn eye_row(pupil: &str) -> Line<'static> {
    let eye = Style::new().fg(PUPIL).add_modifier(Modifier::BOLD);
    Line::from(vec![
        Span::styled("      ( ", body()),
        Span::styled(pupil.to_string(), eye),
        Span::styled(" )     ( ", body()),
        Span::styled(pupil.to_string(), eye),
        Span::styled(" )", body()),
    ])
}

fn mouth_row(mouth: MouthRow) -> Line<'static> {
    match mouth {
        MouthRow::Closed(mouth) => {
            let width = mouth.chars().count();
            let pad = INNER.saturating_sub(width) / 2;
            let text = format!(
                "|{}{}{}|",
                " ".repeat(pad),
                mouth,
                " ".repeat(INNER.saturating_sub(pad + width))
            );
            Line::from(Span::styled(text, body()))
        }
        // The tongue breaks the right wall on its way out, so that wall is gone.
        MouthRow::Tongue { extend, gap, text } => {
            let mut spans = vec![Span::styled("|        \\__", body())];
            spans.push(Span::styled(
                format!("{}>", "=".repeat(extend)),
                Style::new().fg(TONGUE),
            ));
            if !text.is_empty() {
                spans.push(Span::raw(" ".repeat(gap)));
                spans.push(Span::styled(
                    text,
                    Style::new().fg(MORSEL).add_modifier(Modifier::ITALIC),
                ));
            }
            Line::from(spans)
        }
    }
}

fn eating(step: u8, text: &str) -> Vec<Line<'static>> {
    // While reaching, extend + gap stays constant so the morsel holds still and
    // the tongue closes the distance. While retracting, the gap is fixed and the
    // morsel rides the tip back in.
    let morsel = clip(text, 34);
    match step {
        0 => frame("O", MouthRow::Closed("\\___ ᴡ ___/"), false),
        1 => frame("O", tongue(4, 14, &morsel), false),
        2 => frame("O", tongue(9, 9, &morsel), false),
        3 => frame("O", tongue(14, 4, &morsel), false),
        4 => frame("O", tongue(16, 2, &morsel), false),
        5 => frame("o", tongue(11, 2, &morsel), false),
        6 => frame("o", tongue(6, 2, &morsel), false),
        7 => frame("o", tongue(1, 2, &morsel), false),
        8 => frame("_", MouthRow::Closed(">=========<"), true),
        9 => frame("_", MouthRow::Closed(">===<"), true),
        10 => frame("^", MouthRow::Closed("\\____o____/"), true),
        _ => frame("^", MouthRow::Closed("\\_________/"), false),
    }
}

fn tongue(extend: usize, gap: usize, text: &str) -> MouthRow {
    MouthRow::Tongue {
        extend,
        gap,
        text: text.to_string(),
    }
}

fn spitting(step: u8) -> Vec<Line<'static>> {
    match step {
        0 | 1 => frame("O", MouthRow::Closed("\\____o____/"), true),
        2 | 3 => frame("O", MouthRow::Closed("V~~~~~~~~~V"), true),
        4 | 5 => frame("^", MouthRow::Closed("V~~~~~~~~~V"), false),
        _ => frame("^", MouthRow::Closed("\\___ᵕᵕᵕ___/"), false),
    }
}

fn clip(text: &str, limit: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= limit {
        return flat;
    }
    format!("{}…", flat.chars().take(limit).collect::<String>().trim_end())
}

/// A belly gauge: how much you have fed it today.
pub fn belly(count: usize) -> String {
    const SLOTS: usize = 10;
    let filled = count.min(SLOTS);
    format!(
        "{}{}",
        "▓".repeat(filled),
        "░".repeat(SLOTS.saturating_sub(filled))
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn width(line: &Line<'_>) -> usize {
        line.spans.iter().map(|s| s.content.chars().count()).sum()
    }

    #[test]
    fn every_frame_is_the_same_height() {
        let moods = [
            Mood::Idle,
            Mood::Listening,
            Mood::Digesting,
            Mood::Eating {
                frame: 4,
                text: "something".into(),
            },
            Mood::Spitting { frame: 2 },
        ];
        for mood in moods {
            for tick in 0..48 {
                assert_eq!(
                    render(&mood, tick).len(),
                    HEIGHT as usize,
                    "{mood:?} at tick {tick}"
                );
            }
        }
    }

    #[test]
    fn closed_mouth_frames_keep_a_constant_body_width() {
        for tick in 0..48 {
            for line in render(&Mood::Idle, tick) {
                let w = width(&line);
                assert!(w <= 27, "line {w} wide: {line:?}");
            }
        }
    }

    fn mouth_text(step: u8) -> String {
        eating(step, "abc")[4]
            .spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect()
    }

    #[test]
    fn the_morsel_holds_still_while_the_tongue_reaches() {
        let positions: Vec<usize> = (1..=4)
            .map(|step| mouth_text(step).find("abc").expect("morsel"))
            .collect();
        assert!(
            positions.windows(2).all(|pair| pair[0] == pair[1]),
            "morsel drifted while being reached for: {positions:?}"
        );
    }

    #[test]
    fn the_morsel_rides_the_tongue_back_in() {
        let positions: Vec<usize> = (4..=7)
            .map(|step| mouth_text(step).find("abc").expect("morsel"))
            .collect();
        assert!(
            positions.windows(2).all(|pair| pair[0] > pair[1]),
            "morsel did not move mouthward: {positions:?}"
        );
    }

    #[test]
    fn belly_gauge_saturates() {
        assert_eq!(belly(0), "░░░░░░░░░░");
        assert_eq!(belly(3), "▓▓▓░░░░░░░");
        assert_eq!(belly(99), "▓▓▓▓▓▓▓▓▓▓");
    }
}

#[cfg(test)]
mod visual {
    use super::*;

    #[test]
    #[ignore = "visual check: cargo test -- --ignored --nocapture eats"]
    fn eats() {
        for step in 0..EAT_FRAMES {
            println!("--- frame {step} ---");
            for line in render(
                &Mood::Eating {
                    frame: step,
                    text: "fixed the consultant redirect".into(),
                },
                0,
            ) {
                let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
                println!("{text}");
            }
        }
    }
}
