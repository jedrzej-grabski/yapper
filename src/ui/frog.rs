//! The frog. It waits, it blinks, it snatches whatever you type, it digests, it
//! spits out a summary.
//!
//! Every frame is fixed-width by construction: the body barrel is 27 columns and
//! the eyes are centred on columns 8 and 18, so nothing shifts between frames
//! except what is meant to move. The pond it is drawn into is 28 columns wide, so
//! only the tongue ever reaches past the barrel, and only while eating.

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

const BODY: Color = Color::Rgb(112, 191, 91);
const PUPIL: Color = Color::Rgb(250, 250, 240);
const TONGUE: Color = Color::Rgb(232, 106, 140);
const MORSEL: Color = Color::Rgb(240, 202, 92);
/// Whatever drifts around outside the frog: a passing fly, steam off a full belly.
const AMBIENT: Color = Color::Rgb(124, 132, 120);

/// Inner width of the body, between the two walls.
const INNER: usize = 25;

pub const EAT_FRAMES: u8 = 16;
pub const SPIT_FRAMES: u8 = 12;
pub const VOMIT_FRAMES: u8 = 16;

/// Socket interiors are three columns wide, so a pupil can sit left, centre or
/// right — and one eye can close on its own — without the head shifting.
const OPEN: &str = " o ";
const WIDE: &str = " O ";
const SHUT: &str = "---";
/// Half-lidded: settled and comfortable, not asleep.
const LIDDED: &str = " ᵕ ";
const STRAIN: &str = " ^ ";
const LOOK_LEFT: &str = "o  ";
const LOOK_RIGHT: &str = "  o";
const FIXED_RIGHT: &str = "  O";

const NOSE_REST: &str = ". .";
const NOSE_FLARE: &str = "° °";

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
    /// Everything is coming back up. The day's notes are being cleared.
    Vomiting { frame: u8 },
}

impl Mood {
    pub fn is_busy(&self) -> bool {
        matches!(
            self,
            Self::Eating { .. } | Self::Spitting { .. } | Self::Vomiting { .. }
        )
    }
}

fn body() -> Style {
    Style::new().fg(BODY)
}

/// How tall every frame is, so the layout can reserve space without flicker.
pub const HEIGHT: u16 = 9;

pub fn render(mood: &Mood, tick: u64) -> Vec<Line<'static>> {
    let pose = match mood {
        Mood::Idle => idle(tick),
        Mood::Listening => listening(tick),
        Mood::Eating { frame: step, text } => eating(*step, text),
        Mood::Digesting => digesting(tick),
        Mood::Spitting { frame: step } => spitting(*step),
        Mood::Vomiting { frame: step } => vomiting(*step),
    };
    pose.draw()
}

/// One drawn frame. `Pose::new` is the resting body, so each mood only has to
/// name the parts it actually moves.
struct Pose {
    eyes: (&'static str, &'static str),
    nose: &'static str,
    mouth: MouthRow,
    belly: Belly,
    specks: Vec<Speck>,
}

/// A single character floating outside the barrel. Only rows 0 to 3 have room to
/// the right of the body, so that is as low as one can go.
struct Speck {
    row: usize,
    col: usize,
    glyph: &'static str,
    color: Color,
}

enum MouthRow {
    Closed(&'static str),
    /// A closed mouth with a tongue-coloured middle, for licks and for the jet.
    Tinted(&'static str, &'static str, &'static str),
    Tongue {
        extend: usize,
        gap: usize,
        tip: &'static str,
        text: String,
    },
    /// The belly's contents leaving in a hurry: a morsel-coloured jet, because it
    /// is the notes coming back up, not the tongue going out.
    Spew {
        jet: usize,
        spray: &'static str,
    },
}

enum Belly {
    Calm,
    /// Something down there is being worked on.
    Churn(usize),
    /// A freshly swallowed lump on its way down.
    Lump,
    /// The note itself, legible for a beat before it dissolves into churn.
    Note(String),
}

impl Pose {
    fn new(eyes: (&'static str, &'static str), mouth: MouthRow) -> Self {
        Self {
            eyes,
            nose: NOSE_REST,
            mouth,
            belly: Belly::Calm,
            specks: Vec::new(),
        }
    }

    fn nose(mut self, nose: &'static str) -> Self {
        self.nose = nose;
        self
    }

    fn belly(mut self, belly: Belly) -> Self {
        self.belly = belly;
        self
    }

    fn speck(mut self, row: usize, col: usize, glyph: &'static str, color: Color) -> Self {
        self.specks.push(Speck {
            row,
            col,
            glyph,
            color,
        });
        self
    }

    /// The barrel is symmetric about the mouth and belly rows: the left wall steps
    /// in 3, 2, 1, 1, 2, 3. Both middle rows must stay at column 1 or the mouth
    /// juts out.
    fn draw(self) -> Vec<Line<'static>> {
        let mut rows = vec![
            Line::from(Span::styled("       .-.       .-.", body())),
            eye_row(self.eyes),
            Line::from(Span::styled("  .---------------------.", body())),
            nose_row(self.nose),
            mouth_row(self.mouth),
            belly_row(self.belly),
            Line::from(Span::styled(" \\                       /", body())),
            Line::from(Span::styled("  '---------------------'", body())),
            Line::from(Span::styled("    //               \\\\", body())),
        ];
        for speck in self.specks {
            if let Some(row) = rows.get_mut(speck.row) {
                append_speck(row, &speck);
            }
        }
        rows
    }
}

/// Specks only ever sit to the right of the barrel, so they can be appended:
/// nothing has to be overwritten. A column that would land on the body is
/// dropped rather than shifting the art.
fn append_speck(row: &mut Line<'static>, speck: &Speck) {
    let width = line_width(row);
    let Some(pad) = speck.col.checked_sub(width + 1) else {
        return;
    };
    row.spans.push(Span::raw(" ".repeat(pad)));
    row.spans
        .push(Span::styled(speck.glyph, Style::new().fg(speck.color)));
}

fn line_width(line: &Line<'_>) -> usize {
    line.spans.iter().map(|s| s.content.chars().count()).sum()
}

fn eye_row(eyes: (&'static str, &'static str)) -> Line<'static> {
    let eye = Style::new().fg(PUPIL).add_modifier(Modifier::BOLD);
    Line::from(vec![
        Span::styled("      (", body()),
        Span::styled(eyes.0, eye),
        Span::styled(")     (", body()),
        Span::styled(eyes.1, eye),
        Span::styled(")", body()),
    ])
}

fn nose_row(nose: &'static str) -> Line<'static> {
    /// Between the sloping walls of the row above the mouth.
    const SHOULDERS: usize = 23;
    let width = nose.chars().count();
    let pad = SHOULDERS.saturating_sub(width) / 2;
    let text = format!(
        " /{}{}{}\\",
        " ".repeat(pad),
        nose,
        " ".repeat(SHOULDERS.saturating_sub(pad + width))
    );
    Line::from(Span::styled(text, body()))
}

/// Centres coloured segments between the two walls, so every closed row is
/// exactly 27 columns however wide its contents are.
fn walled(parts: Vec<Span<'static>>) -> Line<'static> {
    let width: usize = parts.iter().map(|s| s.content.chars().count()).sum();
    let pad = INNER.saturating_sub(width) / 2;
    let mut spans = vec![Span::styled(format!("|{}", " ".repeat(pad)), body())];
    spans.extend(parts);
    spans.push(Span::styled(
        format!("{}|", " ".repeat(INNER.saturating_sub(pad + width))),
        body(),
    ));
    Line::from(spans)
}

fn mouth_row(mouth: MouthRow) -> Line<'static> {
    match mouth {
        MouthRow::Closed(mouth) => walled(vec![Span::styled(mouth, body())]),
        MouthRow::Tinted(left, middle, right) => walled(vec![
            Span::styled(left, body()),
            Span::styled(middle, Style::new().fg(TONGUE)),
            Span::styled(right, body()),
        ]),
        // The tongue breaks the right wall on its way out, so that wall is gone.
        MouthRow::Tongue {
            extend,
            gap,
            tip,
            text,
        } => {
            let mut spans = vec![
                Span::styled("|       \\__", body()),
                Span::styled(
                    format!("{}{tip}", "~".repeat(extend)),
                    Style::new().fg(TONGUE),
                ),
            ];
            if !text.is_empty() {
                spans.push(Span::raw(" ".repeat(gap)));
                spans.push(Span::styled(
                    text,
                    Style::new().fg(MORSEL).add_modifier(Modifier::ITALIC),
                ));
            }
            Line::from(spans)
        }
        // Breaks the right wall the same way the tongue does, headed out.
        MouthRow::Spew { jet, spray } => {
            let mut spans = vec![
                Span::styled("|       \\__", body()),
                Span::styled("≈".repeat(jet), Style::new().fg(MORSEL)),
            ];
            if !spray.is_empty() {
                spans.push(Span::raw(" "));
                spans.push(Span::styled(spray, Style::new().fg(MORSEL)));
            }
            Line::from(spans)
        }
    }
}

fn belly_row(belly: Belly) -> Line<'static> {
    let morsel = Style::new().fg(MORSEL);
    match belly {
        Belly::Calm => walled(Vec::new()),
        Belly::Churn(phase) => {
            /// A bubble drifting to and fro: work happening, no hurry about it.
            const CHURN: [&str; 4] = ["≈ ∘ ∘", "∘ ≈ ∘", "∘ ∘ ≈", "∘ ≈ ∘"];
            walled(vec![Span::styled(CHURN[phase % CHURN.len()], morsel)])
        }
        Belly::Lump => walled(vec![Span::styled("(o)", morsel)]),
        Belly::Note(text) => walled(vec![Span::styled(
            clip(&text, INNER - 4),
            morsel.add_modifier(Modifier::ITALIC),
        )]),
    }
}

fn both(eye: &'static str) -> (&'static str, &'static str) {
    (eye, eye)
}

fn closed(mouth: &'static str) -> MouthRow {
    MouthRow::Closed(mouth)
}

/// Reaching out: the tip is pointed and the morsel is still out of range.
fn reach(extend: usize, gap: usize, text: &str) -> MouthRow {
    MouthRow::Tongue {
        extend,
        gap,
        tip: ">",
        text: text.to_string(),
    }
}

/// Hauling it back: the tip is wrapped around the morsel, so there is no gap.
fn drag(extend: usize, text: &str) -> MouthRow {
    MouthRow::Tongue {
        extend,
        gap: 0,
        tip: "∘",
        text: text.to_string(),
    }
}

/// splitmix64's finaliser. Cheap, and enough to keep the idle beats from settling
/// into a pattern the eye can predict. Derived from `tick` alone: no clock, no
/// `rand`, so what the tests see is what the user sees.
fn scramble(n: u64) -> u64 {
    let mut x = n.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// One slow breath every 3.2 seconds. Two rows move — the throat narrows and the
/// nostrils flare — which reads as breathing without pulling the eye off the feed.
fn breath(tick: u64) -> (&'static str, &'static str) {
    const BREATH: [(&str, &str); 4] = [
        ("\\_________/", NOSE_REST),
        ("\\_______/", NOSE_FLARE),
        ("\\_____/", NOSE_FLARE),
        ("\\_______/", NOSE_REST),
    ];
    BREATH[(tick / 8) as usize % BREATH.len()]
}

/// Blinks run on their own four-second clock, jittered, so they never line up with
/// the idle beats below — that lining up is what would give the loop away.
fn blinking(tick: u64) -> bool {
    const SPAN: u64 = 40;
    let start = 6 + scramble((tick / SPAN) ^ 0x5D) % 30;
    matches!((tick % SPAN).checked_sub(start), Some(0 | 1))
}

/// How long the frog gets between idle events, in ticks.
const BEAT: u64 = 80;

/// Breathing all the time, and one small piece of business every eight seconds:
/// a wink, a look around, a doze, a fly going by. This is what the user stares at
/// all day, so it has to stay quiet — never so busy that it reads as the UI
/// working on something.
fn idle(tick: u64) -> Pose {
    /// How long each kind of business runs. The blink clock is held off for the
    /// duration and a moment after, because two blinks in a row read as a twitch.
    const RUNS: [u64; 6] = [0, 7, 4, 16, 30, 35];

    let (mouth, nose) = breath(tick);
    let pose = move |eyes| Pose::new(eyes, closed(mouth)).nose(nose);

    let seed = scramble(tick / BEAT);
    let kind = (seed % 6) as usize;
    let elapsed = (tick % BEAT).checked_sub(6 + (seed >> 8) % 30);
    let busy = elapsed.is_some_and(|at| at < RUNS[kind] + 4);
    let resting = if !busy && blinking(tick) { SHUT } else { OPEN };

    let Some(at) = elapsed else {
        return pose(both(resting));
    };

    match kind {
        // A beat with nothing in it, so the business never feels metronomic.
        0 => pose(both(resting)),
        // Two blinks in a row, the way something half-awake does it.
        1 => match at {
            0 | 1 | 4 | 5 => pose(both(SHUT)),
            2 | 3 | 6 => pose(both(OPEN)),
            _ => pose(both(resting)),
        },
        // One eye, held longer than a blink.
        2 => {
            let wink = if seed & 0x100 == 0 {
                (SHUT, OPEN)
            } else {
                (OPEN, SHUT)
            };
            match at {
                0..=3 => pose(wink),
                _ => pose(both(resting)),
            }
        }
        // A long look off to one side, blinking on the way back.
        3 => {
            let side = if seed & 0x200 == 0 {
                LOOK_LEFT
            } else {
                LOOK_RIGHT
            };
            match at {
                0..=13 => pose(both(side)),
                14 | 15 => pose(both(SHUT)),
                _ => pose(both(resting)),
            }
        }
        // Settles. Half-lidded for a few seconds, then rouses itself.
        4 => match at {
            0..=27 => pose(both(LIDDED)),
            28 | 29 => pose(both(SHUT)),
            _ => pose(both(resting)),
        },
        _ => fly_by(at, mouth, nose, resting),
    }
}

/// A fly drifts down the right-hand side, the frog watches it the whole way, and
/// once it has gone the frog licks its lips over what it did not get. Row 2 is as
/// low as the fly can get: below that the barrel leaves no room beside it.
fn fly_by(at: u64, mouth: &'static str, nose: &'static str, resting: &'static str) -> Pose {
    const PATH: [(usize, usize); 10] = [
        (0, 27),
        (0, 25),
        (1, 24),
        (1, 26),
        (2, 27),
        (1, 26),
        (1, 23),
        (0, 24),
        (0, 26),
        (0, 27),
    ];
    // Three ticks a hop: a lazy drift rather than a buzz.
    let hop = (at / 3) as usize;
    if let Some(&(row, col)) = PATH.get(hop) {
        let glyph = if hop % 2 == 0 { "·" } else { "˙" };
        let eyes = if row == 2 { FIXED_RIGHT } else { LOOK_RIGHT };
        return Pose::new(both(eyes), closed(mouth))
            .nose(nose)
            .speck(row, col, glyph, AMBIENT);
    }
    match at - (PATH.len() as u64 * 3) {
        0 => Pose::new(both(LOOK_RIGHT), lick(0)).nose(NOSE_FLARE),
        1 => Pose::new(both(OPEN), lick(1)).nose(NOSE_FLARE),
        2 => Pose::new(both(OPEN), lick(2)).nose(nose),
        3 | 4 => Pose::new(both(SHUT), closed(mouth)).nose(nose),
        _ => Pose::new(both(resting), closed(mouth)).nose(nose),
    }
}

/// The tongue tip sweeping across a closed mouth, left to right.
fn lick(step: usize) -> MouthRow {
    match step {
        0 => MouthRow::Tinted("\\", "~", "______/"),
        1 => MouthRow::Tinted("\\___", "~", "___/"),
        _ => MouthRow::Tinted("\\______", "~", "/"),
    }
}

/// Leaning in while you type: eyes up, nostrils flared, mouth working in
/// anticipation.
fn listening(tick: u64) -> Pose {
    // A faster breath than idle, and never in step with it: it is waiting for you
    // to hit Enter.
    let mouth = match (tick / 5) % 4 {
        0 | 2 => "\\___vvv___/",
        1 => "\\__vvv__/",
        _ => "\\_vvv_/",
    };
    let eyes = if tick % 34 < 2 { SHUT } else { WIDE };
    Pose::new(both(eyes), closed(mouth)).nose(NOSE_FLARE)
}

fn eating(step: u8, text: &str) -> Pose {
    // While reaching, extend + gap stays constant so the morsel holds still and
    // the tongue closes the distance. While dragging, the gap is gone and the
    // morsel rides the tip back in — which is also how it comes into view, since
    // at full reach it is out beyond the edge of the pond.
    let morsel = clip(text, 34);
    match step {
        0 => Pose::new(both(FIXED_RIGHT), closed("\\___o___/")).nose(NOSE_FLARE),
        1 => Pose::new(both(FIXED_RIGHT), reach(2, 15, &morsel)).nose(NOSE_FLARE),
        2 => Pose::new(both(FIXED_RIGHT), reach(7, 10, &morsel)).nose(NOSE_FLARE),
        3 => Pose::new(both(FIXED_RIGHT), reach(12, 5, &morsel)).nose(NOSE_FLARE),
        4 => Pose::new(both(FIXED_RIGHT), reach(16, 1, &morsel)).nose(NOSE_FLARE),
        5 => Pose::new(both(FIXED_RIGHT), drag(14, &morsel)).nose(NOSE_FLARE),
        6 => Pose::new(both(LOOK_RIGHT), drag(11, &morsel)),
        7 => Pose::new(both(LOOK_RIGHT), drag(8, &morsel)),
        8 => Pose::new(both(OPEN), drag(4, &morsel)),
        9 => Pose::new(both(OPEN), drag(1, &morsel)),
        10 => Pose::new(both(STRAIN), closed(">=======<")).belly(Belly::Note(text.to_string())),
        11 => Pose::new(both(STRAIN), closed(">===<"))
            .nose(NOSE_FLARE)
            .belly(Belly::Note(text.to_string())),
        12 => Pose::new(both(SHUT), closed(">=======<")).belly(Belly::Note(text.to_string())),
        13 => Pose::new(both(SHUT), closed("\\____o____/"))
            .nose(NOSE_FLARE)
            .belly(Belly::Lump),
        14 => Pose::new(both(LIDDED), closed("\\___ᵕᵕᵕ___/")).belly(Belly::Churn(0)),
        _ => Pose::new(both(OPEN), closed("\\_________/")).belly(Belly::Churn(1)),
    }
}

/// Sustained work. This runs for as long as the model takes, so the cycles are
/// deliberately slow and out of step with each other: chewing on fours, churning
/// on fives, steam every 1.6 seconds, and the odd strained squint.
fn digesting(tick: u64) -> Pose {
    const CHEW: [&str; 6] = [
        ">=======<",
        ">===<",
        ">=======<",
        ">===<",
        "\\____o____/",
        "\\_________/",
    ];
    // Three positions and a gap, so the steam comes off in puffs rather than as a
    // solid column. Row 2 is the highest the barrel reaches, so it starts there.
    const STEAM: [(usize, usize); 3] = [(2, 27), (1, 26), (0, 25)];

    let eyes = match (tick / 4) % 14 {
        4 | 9 => both(STRAIN),
        13 => both(LIDDED),
        _ => both(SHUT),
    };
    let nose = if (tick / 4) % 3 == 0 {
        NOSE_FLARE
    } else {
        NOSE_REST
    };
    let pose = Pose::new(eyes, closed(CHEW[(tick / 4) as usize % CHEW.len()]))
        .nose(nose)
        .belly(Belly::Churn((tick / 5) as usize));
    match STEAM.get((tick / 4) as usize % (STEAM.len() + 1)) {
        Some(&(row, col)) => pose.speck(row, col, "∘", AMBIENT),
        None => pose,
    }
}

/// The payoff: wind up, puff, burst, then a smug empty belly.
fn spitting(step: u8) -> Pose {
    match step {
        0 => Pose::new(both(WIDE), closed("\\____o____/")).belly(Belly::Churn(1)),
        1 => Pose::new(both(WIDE), closed("\\__(ooo)__/"))
            .nose(NOSE_FLARE)
            .belly(Belly::Lump),
        // The summary leaves as a puff going up and to the right, towards the pane
        // it is about to appear in. Row 2 is as close to the mouth as it can start:
        // lower than that the barrel already fills the width.
        2 => Pose::new(both(STRAIN), MouthRow::Tinted("V", "=========", "V"))
            .nose(NOSE_FLARE)
            .belly(Belly::Lump)
            .speck(2, 27, "·", MORSEL),
        3 => Pose::new(both(STRAIN), MouthRow::Tinted("V", "≈≈≈≈≈≈≈≈≈", "V"))
            .nose(NOSE_FLARE)
            .speck(2, 27, "∘", MORSEL)
            .speck(1, 25, "·", MORSEL),
        4 => Pose::new(both(STRAIN), MouthRow::Tinted("V", "~~~~~~~~~", "V"))
            .nose(NOSE_FLARE)
            .speck(1, 26, "∘", MORSEL)
            .speck(0, 24, "·", MORSEL),
        5 => Pose::new(both(STRAIN), MouthRow::Tinted("V", "~~~~~~~~~", "V"))
            .speck(0, 25, "∘", MORSEL)
            .speck(0, 27, "·", MORSEL),
        6 => {
            Pose::new(both(SHUT), MouthRow::Tinted(">", "~~~~~~~", "<")).speck(0, 26, "∘", AMBIENT)
        }
        7 => Pose::new(both(SHUT), MouthRow::Tinted("\\__", "~~~~~", "__/")),
        8 => Pose::new(both(LIDDED), MouthRow::Tinted("\\___", "~~~", "___/")),
        9 => Pose::new(both(LIDDED), closed("\\___ᵕᵕᵕ___/")),
        10 => Pose::new((LIDDED, OPEN), closed("\\___ᵕᵕᵕ___/")),
        _ => Pose::new(both(OPEN), closed("\\_________/")),
    }
}

fn spew(jet: usize, spray: &'static str) -> MouthRow {
    MouthRow::Spew { jet, spray }
}

/// The day comes back up: a queasy wobble, the heave, the burst, a wipe of the
/// mouth, and then the hollow relief of an empty belly.
fn vomiting(step: u8) -> Pose {
    match step {
        // Something down there disagrees.
        0 => Pose::new(both(STRAIN), closed("\\_________/")).belly(Belly::Churn(0)),
        1 => Pose::new(both(STRAIN), closed("\\___vvv___/"))
            .nose(NOSE_FLARE)
            .belly(Belly::Churn(2)),
        // The heave: it all gathers and climbs.
        2 => Pose::new(both(SHUT), closed(">=======<")).belly(Belly::Churn(1)),
        3 => Pose::new(both(SHUT), closed(">===<"))
            .nose(NOSE_FLARE)
            .belly(Belly::Lump),
        4 => Pose::new(both(WIDE), closed("\\__(ooo)__/"))
            .nose(NOSE_FLARE)
            .belly(Belly::Lump),
        // The burst, out where the tongue usually goes.
        5 => Pose::new(both(SHUT), spew(5, "∘"))
            .nose(NOSE_FLARE)
            .belly(Belly::Lump),
        6 => Pose::new(both(SHUT), spew(10, "∘ ·"))
            .nose(NOSE_FLARE)
            .belly(Belly::Churn(1)),
        7 => Pose::new(both(SHUT), spew(13, "∘ ∘ ·"))
            .nose(NOSE_FLARE)
            .belly(Belly::Churn(2)),
        8 => Pose::new(both(STRAIN), spew(11, "· ∘")).nose(NOSE_FLARE),
        9 => Pose::new(both(STRAIN), spew(6, "·")),
        10 => Pose::new(both(STRAIN), spew(2, "")),
        // Wiping its mouth, right to left, the way the mess went.
        11 => Pose::new(both(SHUT), lick(2)),
        12 => Pose::new(both(SHUT), lick(1)),
        13 => Pose::new(both(LIDDED), lick(0)),
        // Hollow, but better.
        14 => Pose::new(both(LIDDED), closed("\\___ᵕᵕᵕ___/")),
        _ => Pose::new(both(OPEN), closed("\\_________/")),
    }
}

fn clip(text: &str, limit: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= limit {
        return flat;
    }
    format!(
        "{}…",
        flat.chars().take(limit).collect::<String>().trim_end()
    )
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

    fn moods() -> Vec<Mood> {
        let mut moods = vec![Mood::Idle, Mood::Listening, Mood::Digesting];
        for step in 0..=EAT_FRAMES {
            moods.push(Mood::Eating {
                frame: step,
                text: "fixed the flaky upload test".into(),
            });
        }
        for step in 0..=SPIT_FRAMES {
            moods.push(Mood::Spitting { frame: step });
        }
        for step in 0..=VOMIT_FRAMES {
            moods.push(Mood::Vomiting { frame: step });
        }
        moods
    }

    /// Frames where the mouth row is allowed past the barrel: the tongue on its
    /// way out, or the spew on its way up.
    fn wall_broken(mood: &Mood) -> bool {
        matches!(mood, Mood::Eating { frame, .. } if (1..=9).contains(frame))
            || matches!(mood, Mood::Vomiting { frame } if (5..=10).contains(frame))
    }

    #[test]
    fn every_frame_is_the_same_height() {
        for mood in moods() {
            for tick in 0..400 {
                assert_eq!(
                    render(&mood, tick).len(),
                    HEIGHT as usize,
                    "{mood:?} at tick {tick}"
                );
            }
        }
    }

    #[test]
    fn out_of_range_frames_do_not_panic() {
        for step in [EAT_FRAMES + 9, 200, u8::MAX] {
            assert_eq!(eating(step, "x").draw().len(), HEIGHT as usize);
            assert_eq!(spitting(step).draw().len(), HEIGHT as usize);
            assert_eq!(vomiting(step).draw().len(), HEIGHT as usize);
        }
    }

    /// Only the tongue and the spew are allowed past the barrel, and only while
    /// they are out.
    #[test]
    fn closed_mouth_frames_keep_a_constant_body_width() {
        for mood in moods() {
            let broken = wall_broken(&mood);
            for tick in 0..400 {
                for (row, line) in render(&mood, tick).into_iter().enumerate() {
                    if row == 4 && broken {
                        continue;
                    }
                    let w = line_width(&line);
                    assert!(w <= 27, "{mood:?} row {row} is {w} wide: {line:?}");
                }
            }
        }
    }

    #[test]
    fn the_barrel_stays_symmetric() {
        for mood in moods() {
            let broken = wall_broken(&mood);
            for tick in [0, 7, 23, 61, 137] {
                let rows = render(&mood, tick);
                for row in [4, 5] {
                    let text: String = rows[row].spans.iter().map(|s| s.content.as_ref()).collect();
                    assert!(text.starts_with('|'), "{mood:?} row {row}: {text}");
                    if row == 5 || !broken {
                        assert!(text.ends_with('|'), "{mood:?} row {row}: {text}");
                        assert_eq!(text.chars().count(), 27, "{mood:?} row {row}: {text}");
                    }
                }
            }
        }
    }

    fn text_of(line: &Line<'static>) -> String {
        line.spans.iter().map(|s| s.content.as_ref()).collect()
    }

    /// Columns, not bytes: the tongue tip is multi-byte while it holds the morsel.
    fn morsel_column(step: u8) -> usize {
        let row = text_of(&eating(step, "abc").draw()[4]);
        let at = row.find("abc").expect("morsel");
        row[..at].chars().count()
    }

    #[test]
    fn the_morsel_holds_still_while_the_tongue_reaches() {
        let positions: Vec<usize> = (1..=4).map(morsel_column).collect();
        assert!(
            positions.windows(2).all(|pair| pair[0] == pair[1]),
            "morsel drifted while being reached for: {positions:?}"
        );
    }

    #[test]
    fn the_morsel_rides_the_tongue_back_in() {
        let positions: Vec<usize> = (4..=9).map(morsel_column).collect();
        assert!(
            positions.windows(2).all(|pair| pair[0] > pair[1]),
            "morsel did not move mouthward: {positions:?}"
        );
    }

    /// The point of throwing up: once the burst tapers, nothing is left down there.
    #[test]
    fn the_belly_is_empty_once_it_has_all_come_up() {
        for step in 8..=VOMIT_FRAMES {
            let belly = text_of(&vomiting(step).draw()[5]);
            assert_eq!(
                belly.trim_matches(|c| c == '|' || c == ' '),
                "",
                "step {step}: {belly}"
            );
        }
    }

    #[test]
    fn the_note_shows_up_in_the_belly_once_it_is_swallowed() {
        let belly = text_of(&eating(11, "shipped the parser").draw()[5]);
        assert!(belly.contains("shipped the parser"), "{belly}");
    }

    /// The whole point of the idle animation: it must not read as a short loop.
    #[test]
    fn idling_does_not_repeat_itself_quickly() {
        let mut seen = std::collections::HashSet::new();
        for tick in 0..(BEAT * 6) {
            seen.insert(
                render(&Mood::Idle, tick)
                    .iter()
                    .map(text_of)
                    .collect::<Vec<_>>(),
            );
        }
        assert!(seen.len() > 20, "only {} distinct idle frames", seen.len());
    }

    /// Calm is what makes it liveable: for most of the day it is breathing and
    /// blinking and nothing else.
    #[test]
    fn idling_is_mostly_at_rest() {
        let ticks = BEAT * 12;
        let eventful = (0..ticks)
            .filter(|&tick| {
                let rows = render(&Mood::Idle, tick);
                let eyes = text_of(&rows[1]);
                let quiet = eyes.contains(" o ") || eyes.contains("---");
                !quiet || text_of(&rows[4]).contains('~')
            })
            .count() as u64;
        assert!(
            eventful * 3 < ticks,
            "{eventful} of {ticks} ticks are eventful"
        );
    }

    #[test]
    fn digesting_never_sits_still() {
        let a = render(&Mood::Digesting, 0);
        let b = render(&Mood::Digesting, 12);
        assert_ne!(
            a.iter().map(text_of).collect::<Vec<_>>(),
            b.iter().map(text_of).collect::<Vec<_>>()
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

    /// The pond is 28 columns wide, so this is what actually reaches the user.
    const POND: usize = 28;

    fn rows(mood: &Mood, tick: u64) -> Vec<String> {
        render(mood, tick)
            .iter()
            .map(|line| line.spans.iter().map(|s| s.content.as_ref()).collect())
            .collect()
    }

    #[test]
    #[ignore = "visual check: cargo test -- --ignored --nocapture eats"]
    fn eats() {
        for step in 0..EAT_FRAMES {
            println!("--- eat {step} ---");
            show(rows(
                &Mood::Eating {
                    frame: step,
                    text: "fixed the flaky upload test".into(),
                },
                0,
            ));
        }
    }

    /// Long stretches are only reviewable as keyframes: print a frame when it
    /// changes, with how long the one before it was held.
    fn keyframes(mood: &Mood, ticks: u64) {
        let mut last: Option<(u64, Vec<String>)> = None;
        for tick in 0..=ticks {
            let frame = rows(mood, tick);
            match &last {
                Some((_, held)) if *held == frame => continue,
                Some((since, held)) => {
                    println!("--- tick {since}, held {} ---", tick - since);
                    show(held.clone());
                }
                None => {}
            }
            last = Some((tick, frame));
        }
    }

    fn show(rows: Vec<String>) {
        for text in rows {
            let shown: String = text.chars().take(POND).collect();
            let rest: String = text.chars().skip(POND).collect();
            if rest.is_empty() {
                println!("{shown}");
            } else {
                println!("{shown}\x1b[2m|{rest}\x1b[0m");
            }
        }
    }

    #[test]
    #[ignore = "visual check: cargo test -- --ignored --nocapture idles"]
    fn idles() {
        keyframes(&Mood::Idle, BEAT * 6);
    }

    #[test]
    #[ignore = "visual check: cargo test -- --ignored --nocapture digests"]
    fn digests() {
        keyframes(&Mood::Digesting, 80);
    }

    #[test]
    #[ignore = "visual check: cargo test -- --ignored --nocapture spits"]
    fn spits() {
        for step in 0..SPIT_FRAMES {
            println!("--- spit {step} ---");
            show(rows(&Mood::Spitting { frame: step }, 0));
        }
    }

    #[test]
    #[ignore = "visual check: cargo test -- --ignored --nocapture listens"]
    fn listens() {
        keyframes(&Mood::Listening, 40);
    }

    #[test]
    #[ignore = "visual check: cargo test -- --ignored --nocapture vomits"]
    fn vomits() {
        for step in 0..VOMIT_FRAMES {
            println!("--- vomit {step} ---");
            show(rows(&Mood::Vomiting { frame: step }, 0));
        }
    }
}
