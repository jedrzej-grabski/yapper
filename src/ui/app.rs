use std::time::Instant;

use anyhow::Result;
use chrono::NaiveDate;
use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use tokio::sync::mpsc::UnboundedSender;

use crate::config::{self, Config};
use crate::day;
use crate::harvest::Digest;
use crate::store::{self, Entry};
use crate::summary::Chunk;
use crate::{clip, paths, slack};

use super::frog::{self, Mood};
use super::input::{TextArea, TextInput};

/// Roughly how long a toast stays up, in 100ms ticks.
const TOAST_TICKS: u64 = 32;

#[derive(Debug, PartialEq, Eq)]
pub enum Screen {
    Yapping,
    Summary,
    PromptEditor,
    Help,
    ConfirmPost,
    ConfirmClear,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Stage {
    Idle,
    Working,
    Ready,
    Failed,
}

pub enum Command {
    Summarize,
    Post(String),
}

pub struct App {
    pub config: Config,
    pub date: NaiveDate,
    pub entries: Vec<Entry>,
    pub input: TextInput,
    pub screen: Screen,
    pub feed_scroll: u16,
    pub summary: String,
    pub stage: Stage,
    pub error: Option<String>,
    pub summary_scroll: u16,
    pub editor: TextArea,
    pub toast: Option<Toast>,
    pub mood: Mood,
    pub tick: u64,
    pub sessions_today: usize,
    pub last_typed: Option<Instant>,
    pub should_quit: bool,
    commands: UnboundedSender<Command>,
}

pub struct Toast {
    pub text: String,
    pub kind: ToastKind,
    pub until: u64,
}

#[derive(PartialEq, Eq)]
pub enum ToastKind {
    Good,
    Bad,
}

impl App {
    pub fn new(config: Config, commands: UnboundedSender<Command>) -> Result<Self> {
        // The session claims the workday it opens on and keeps it: a yap typed at
        // 00:12 stays with the evening's notes, and a session opened at 00:30
        // picks that evening back up rather than starting tomorrow early.
        let date = day::today();
        let entries = store::load(date)?;
        let prompt = config::load_system_prompt()?;
        Ok(Self {
            config,
            date,
            entries,
            input: TextInput::default(),
            screen: Screen::Yapping,
            feed_scroll: 0,
            summary: String::new(),
            stage: Stage::Idle,
            error: None,
            summary_scroll: 0,
            editor: TextArea::new(&prompt),
            toast: None,
            mood: Mood::Idle,
            tick: 0,
            sessions_today: 0,
            last_typed: None,
            should_quit: false,
            commands,
        })
    }

    pub fn tick(&mut self) {
        self.tick += 1;

        // Advance whichever animation is playing.
        match &mut self.mood {
            Mood::Eating { frame, .. } => {
                // Two ticks per frame keeps the snatch readable rather than a blur.
                if self.tick % 2 == 0 {
                    *frame += 1;
                    if *frame >= frog::EAT_FRAMES {
                        self.mood = Mood::Idle;
                    }
                }
            }
            Mood::Spitting { frame } => {
                if self.tick % 2 == 0 {
                    *frame += 1;
                    if *frame >= frog::SPIT_FRAMES {
                        self.mood = Mood::Idle;
                    }
                }
            }
            Mood::Vomiting { frame } => {
                if self.tick % 2 == 0 {
                    *frame += 1;
                    if *frame >= frog::VOMIT_FRAMES {
                        self.mood = Mood::Idle;
                    }
                }
            }
            Mood::Listening => {
                // Settle back once you stop typing.
                let stale = self
                    .last_typed
                    .is_none_or(|at| at.elapsed().as_millis() > 1500);
                if stale && self.input.is_empty() {
                    self.mood = Mood::Idle;
                }
            }
            _ => {}
        }

        if let Some(toast) = &self.toast {
            if self.tick >= toast.until {
                self.toast = None;
            }
        }
    }

    fn notify(&mut self, text: impl Into<String>, kind: ToastKind) {
        self.toast = Some(Toast {
            text: text.into(),
            kind,
            until: self.tick + TOAST_TICKS,
        });
    }

    fn good(&mut self, text: impl Into<String>) {
        self.notify(text, ToastKind::Good);
    }

    fn bad(&mut self, text: impl Into<String>) {
        self.notify(text, ToastKind::Bad);
    }

    pub fn on_event(&mut self, event: Event) {
        let Event::Key(key) = event else { return };
        // Windows terminals emit both press and release; only act on press.
        if key.kind != KeyEventKind::Press {
            return;
        }
        match self.screen {
            Screen::Yapping => self.on_yapping_key(key),
            Screen::Summary => self.on_summary_key(key),
            Screen::PromptEditor => self.on_editor_key(key),
            Screen::Help => self.on_overlay_key(key),
            Screen::ConfirmPost => self.on_confirm_key(key),
            Screen::ConfirmClear => self.on_confirm_clear_key(key),
        }
    }

    fn ctrl(key: &KeyEvent) -> bool {
        key.modifiers.contains(KeyModifiers::CONTROL)
    }

    fn on_yapping_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Char('c') if Self::ctrl(&key) => self.should_quit = true,
            KeyCode::Char('d') if Self::ctrl(&key) && self.input.is_empty() => {
                self.should_quit = true;
            }
            KeyCode::Char('s') if Self::ctrl(&key) => self.start_summary(),
            KeyCode::Char('p') if Self::ctrl(&key) => self.open_editor(),
            KeyCode::Char('x') if Self::ctrl(&key) => self.confirm_clear(),
            KeyCode::Char('w') if Self::ctrl(&key) => self.input.delete_word_back(),
            KeyCode::Char('u') if Self::ctrl(&key) => self.input.clear(),
            KeyCode::Char('a') if Self::ctrl(&key) => self.input.home(),
            KeyCode::Char('e') if Self::ctrl(&key) => self.input.end(),
            KeyCode::Char('?') if self.input.is_empty() => self.screen = Screen::Help,
            KeyCode::Enter => self.submit(),
            KeyCode::Backspace => self.input.backspace(),
            KeyCode::Delete => self.input.delete(),
            KeyCode::Left => self.input.left(),
            KeyCode::Right => self.input.right(),
            KeyCode::Home => self.input.home(),
            KeyCode::End => self.input.end(),
            KeyCode::Up => self.feed_scroll = self.feed_scroll.saturating_sub(1),
            KeyCode::Down => self.feed_scroll = self.feed_scroll.saturating_add(1),
            KeyCode::Esc => {
                if self.stage == Stage::Ready {
                    self.screen = Screen::Summary;
                }
            }
            KeyCode::Tab if self.stage == Stage::Ready => self.screen = Screen::Summary,
            KeyCode::Char(ch) => {
                self.input.insert(ch);
                self.last_typed = Some(Instant::now());
                if !self.mood.is_busy() {
                    self.mood = Mood::Listening;
                }
            }
            _ => {}
        }
    }

    fn submit(&mut self) {
        let text = self.input.take().trim().to_string();
        if text.is_empty() {
            return;
        }
        let entry = Entry::now(&text);
        if let Err(err) = store::append(&entry, self.date) {
            self.bad(format!("could not save that: {err:#}"));
            return;
        }
        self.entries.push(entry);
        self.mood = Mood::Eating {
            frame: 0,
            text: text.clone(),
        };
        self.feed_scroll = u16::MAX; // pinned to the bottom, clamped at draw time
    }

    fn start_summary(&mut self) {
        if self.stage == Stage::Working {
            self.bad("already chewing");
            return;
        }
        if let Err(err) = self.config.check_ready() {
            self.bad(format!("{err:#}"));
            return;
        }
        self.summary.clear();
        self.error = None;
        self.summary_scroll = 0;
        self.stage = Stage::Working;
        self.mood = Mood::Digesting;
        self.screen = Screen::Summary;
        if self.commands.send(Command::Summarize).is_err() {
            self.stage = Stage::Failed;
            self.error = Some("the summariser is not running".into());
        }
    }

    pub fn on_chunk(&mut self, chunk: Chunk) {
        match chunk {
            Chunk::Text(text) => {
                self.summary.push_str(&text);
                // Stay pinned to the newest output while it streams.
                self.summary_scroll = u16::MAX;
            }
            Chunk::Done => {
                self.summary = self.summary.trim().to_string();
                self.stage = Stage::Ready;
                self.mood = Mood::Spitting { frame: 0 };
                self.summary_scroll = 0;
                if self.config.save_summaries {
                    match store::save_summary(self.date, &self.summary) {
                        Ok(path) => {
                            self.good(format!("saved to {}", paths::abbreviate(&path)));
                        }
                        Err(err) => self.bad(format!("could not save the summary: {err:#}")),
                    }
                }
            }
            Chunk::Failed(err) => {
                self.stage = Stage::Failed;
                self.mood = Mood::Idle;
                self.error = Some(err);
            }
        }
    }

    pub fn set_sessions(&mut self, digest: &Digest) {
        self.sessions_today = digest.sessions.len();
    }

    fn on_summary_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Char('c') if Self::ctrl(&key) => self.should_quit = true,
            KeyCode::Esc | KeyCode::Tab => self.screen = Screen::Yapping,
            KeyCode::Char('y') if Self::ctrl(&key) => self.copy(),
            KeyCode::Char('k') if Self::ctrl(&key) => self.confirm_post(),
            KeyCode::Char('r') if Self::ctrl(&key) => self.start_summary(),
            KeyCode::Char('s') if Self::ctrl(&key) => self.save(),
            KeyCode::Char('p') if Self::ctrl(&key) => self.open_editor(),
            KeyCode::Char('?') => self.screen = Screen::Help,
            KeyCode::Up => self.summary_scroll = self.summary_scroll.saturating_sub(1),
            KeyCode::Down => self.summary_scroll = self.summary_scroll.saturating_add(1),
            KeyCode::PageUp => self.summary_scroll = self.summary_scroll.saturating_sub(10),
            KeyCode::PageDown => self.summary_scroll = self.summary_scroll.saturating_add(10),
            _ => {}
        }
    }

    fn copy(&mut self) {
        if self.summary.trim().is_empty() {
            self.bad("nothing to copy yet");
            return;
        }
        match clip::copy(&self.summary) {
            Ok(()) => self.good("copied — paste it into Slack"),
            Err(err) => self.bad(format!("{err:#}")),
        }
    }

    fn save(&mut self) {
        if self.summary.trim().is_empty() {
            self.bad("nothing to save yet");
            return;
        }
        match store::save_summary(self.date, &self.summary) {
            Ok(path) => self.good(format!("saved to {}", paths::abbreviate(&path))),
            Err(err) => self.bad(format!("{err:#}")),
        }
    }

    fn confirm_post(&mut self) {
        if self.summary.trim().is_empty() {
            self.bad("nothing to post yet");
            return;
        }
        match &self.config.slack_webhook_url {
            Some(url) if slack::looks_like_webhook(url) => self.screen = Screen::ConfirmPost,
            Some(_) => self.bad("that webhook does not look like a Slack URL"),
            None => self.bad("no Slack webhook configured — run `yapper config`"),
        }
    }

    fn on_confirm_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Char('c') if Self::ctrl(&key) => self.should_quit = true,
            KeyCode::Char('y') | KeyCode::Char('Y') => {
                self.screen = Screen::Summary;
                if self.commands.send(Command::Post(self.summary.clone())).is_err() {
                    self.bad("could not reach the poster");
                } else {
                    self.good("posting to Slack…");
                }
            }
            _ => self.screen = Screen::Summary,
        }
    }

    fn confirm_clear(&mut self) {
        if self.entries.is_empty() {
            self.bad("the belly is already empty");
            return;
        }
        self.screen = Screen::ConfirmClear;
    }

    fn on_confirm_clear_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Char('c') if Self::ctrl(&key) => self.should_quit = true,
            KeyCode::Char('y') | KeyCode::Char('Y') => {
                self.screen = Screen::Yapping;
                self.throw_up();
            }
            _ => self.screen = Screen::Yapping,
        }
    }

    /// Deletes today's notes from disk and plays it out on the frog. Late-night
    /// yaps land in the next day's file, so this is how you start that day clean.
    fn throw_up(&mut self) {
        if let Err(err) = store::clear(self.date) {
            self.bad(format!("could not clear the day: {err:#}"));
            return;
        }
        self.entries.clear();
        self.feed_scroll = 0;
        self.mood = Mood::Vomiting { frame: 0 };
        self.good("all thrown up — the day is blank again");
    }

    fn open_editor(&mut self) {
        match config::load_system_prompt() {
            Ok(prompt) => {
                self.editor = TextArea::new(&prompt);
                self.screen = Screen::PromptEditor;
            }
            Err(err) => self.bad(format!("could not read the prompt: {err:#}")),
        }
    }

    fn on_editor_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Char('c') if Self::ctrl(&key) => self.should_quit = true,
            KeyCode::Char('s') if Self::ctrl(&key) => self.save_prompt(),
            KeyCode::Char('r') if Self::ctrl(&key) => {
                self.editor = TextArea::new(config::DEFAULT_SYSTEM_PROMPT);
                self.editor.dirty = true;
                self.good("reset to the built-in prompt — ^S to keep it");
            }
            KeyCode::Esc => {
                if self.editor.dirty {
                    self.bad("unsaved changes — ^S to save, Esc again to discard");
                    self.editor.dirty = false;
                } else {
                    self.screen = Screen::Yapping;
                }
            }
            KeyCode::Enter => self.editor.newline(),
            KeyCode::Backspace => self.editor.backspace(),
            KeyCode::Delete => self.editor.delete(),
            KeyCode::Left => self.editor.left(),
            KeyCode::Right => self.editor.right(),
            KeyCode::Up => self.editor.up(),
            KeyCode::Down => self.editor.down(),
            KeyCode::Home => self.editor.home(),
            KeyCode::End => self.editor.end(),
            KeyCode::PageUp => self.editor.page(-10),
            KeyCode::PageDown => self.editor.page(10),
            KeyCode::Tab => {
                for _ in 0..2 {
                    self.editor.insert(' ');
                }
            }
            KeyCode::Char(ch) => self.editor.insert(ch),
            _ => {}
        }
    }

    fn save_prompt(&mut self) {
        let body = self.editor.to_text();
        match config::save_system_prompt(&body) {
            Ok(()) => {
                self.editor.dirty = false;
                self.good("prompt saved");
                self.screen = Screen::Yapping;
            }
            Err(err) => self.bad(format!("{err:#}")),
        }
    }

    fn on_overlay_key(&mut self, key: KeyEvent) {
        if key.code == KeyCode::Char('c') && Self::ctrl(&key) {
            self.should_quit = true;
            return;
        }
        self.screen = if self.stage == Stage::Ready {
            Screen::Summary
        } else {
            Screen::Yapping
        };
    }

    /// Builds an app with no disk access, for render tests.
    #[cfg(test)]
    pub fn for_test(config: Config) -> Self {
        let (commands, _) = tokio::sync::mpsc::unbounded_channel();
        Self {
            config,
            date: NaiveDate::from_ymd_opt(2026, 8, 3).unwrap(),
            entries: Vec::new(),
            input: TextInput::default(),
            screen: Screen::Yapping,
            feed_scroll: 0,
            summary: String::new(),
            stage: Stage::Idle,
            error: None,
            summary_scroll: 0,
            editor: TextArea::new("a prompt"),
            toast: None,
            mood: Mood::Idle,
            tick: 0,
            sessions_today: 0,
            last_typed: None,
            should_quit: false,
            commands,
        }
    }

    pub fn report(&mut self, result: Result<()>, ok: &str) {
        match result {
            Ok(()) => self.good(ok.to_string()),
            Err(err) => self.bad(format!("{err:#}")),
        }
    }
}
