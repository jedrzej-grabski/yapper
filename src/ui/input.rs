//! Editing primitives. Both hold `Vec<char>` rather than `String` so cursor
//! motion is plain indexing instead of byte arithmetic over UTF-8.

use unicode_width::UnicodeWidthChar;

#[derive(Debug, Default)]
pub struct TextInput {
    chars: Vec<char>,
    cursor: usize,
}

impl TextInput {
    pub fn is_empty(&self) -> bool {
        self.chars.is_empty()
    }

    pub fn text(&self) -> String {
        self.chars.iter().collect()
    }

    /// Returns the contents and empties the field.
    pub fn take(&mut self) -> String {
        let text = self.text();
        self.clear();
        text
    }

    pub fn insert(&mut self, ch: char) {
        self.chars.insert(self.cursor, ch);
        self.cursor += 1;
    }

    pub fn backspace(&mut self) {
        if self.cursor > 0 {
            self.cursor -= 1;
            self.chars.remove(self.cursor);
        }
    }

    pub fn delete(&mut self) {
        if self.cursor < self.chars.len() {
            self.chars.remove(self.cursor);
        }
    }

    pub fn left(&mut self) {
        self.cursor = self.cursor.saturating_sub(1);
    }

    pub fn right(&mut self) {
        self.cursor = (self.cursor + 1).min(self.chars.len());
    }

    pub fn home(&mut self) {
        self.cursor = 0;
    }

    pub fn end(&mut self) {
        self.cursor = self.chars.len();
    }

    pub fn delete_word_back(&mut self) {
        while self.cursor > 0 && self.chars[self.cursor - 1].is_whitespace() {
            self.backspace();
        }
        while self.cursor > 0 && !self.chars[self.cursor - 1].is_whitespace() {
            self.backspace();
        }
    }

    pub fn clear(&mut self) {
        self.chars.clear();
        self.cursor = 0;
    }

    /// Scrolls the field so the cursor stays visible, returning the slice to draw
    /// and the cursor's column within it.
    pub fn view(&self, width: usize) -> (String, usize) {
        if width == 0 {
            return (String::new(), 0);
        }
        let cursor_col = display_width(&self.chars[..self.cursor]);
        let total = display_width(&self.chars);
        // Keep one cell free so the cursor has somewhere to sit at the end.
        let usable = width.saturating_sub(1).max(1);
        if total <= usable {
            return (self.chars.iter().collect(), cursor_col);
        }
        let mut skip = 0;
        while display_width(&self.chars[skip..self.cursor]) > usable {
            skip += 1;
        }
        let visible: String = self.chars[skip..].iter().collect();
        (visible, display_width(&self.chars[skip..self.cursor]))
    }
}

fn display_width(chars: &[char]) -> usize {
    chars.iter().filter_map(|ch| ch.width()).sum()
}

/// A plain multi-line editor, used for the system prompt.
#[derive(Debug)]
pub struct TextArea {
    lines: Vec<Vec<char>>,
    row: usize,
    col: usize,
    pub scroll: usize,
    pub dirty: bool,
}

impl TextArea {
    pub fn new(body: &str) -> Self {
        let mut lines: Vec<Vec<char>> = body.lines().map(|line| line.chars().collect()).collect();
        if lines.is_empty() {
            lines.push(Vec::new());
        }
        Self {
            lines,
            row: 0,
            col: 0,
            scroll: 0,
            dirty: false,
        }
    }

    pub fn to_text(&self) -> String {
        let mut out = self
            .lines
            .iter()
            .map(|line| line.iter().collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        out.push('\n');
        out
    }

    pub fn lines(&self) -> Vec<String> {
        self.lines
            .iter()
            .map(|line| line.iter().collect())
            .collect()
    }

    pub fn cursor(&self) -> (usize, usize) {
        (self.row, display_width(&self.lines[self.row][..self.col]))
    }

    pub fn insert(&mut self, ch: char) {
        self.lines[self.row].insert(self.col, ch);
        self.col += 1;
        self.dirty = true;
    }

    pub fn newline(&mut self) {
        let tail = self.lines[self.row].split_off(self.col);
        self.lines.insert(self.row + 1, tail);
        self.row += 1;
        self.col = 0;
        self.dirty = true;
    }

    pub fn backspace(&mut self) {
        if self.col > 0 {
            self.col -= 1;
            self.lines[self.row].remove(self.col);
        } else if self.row > 0 {
            // Joining lines puts the cursor at the seam.
            let current = self.lines.remove(self.row);
            self.row -= 1;
            self.col = self.lines[self.row].len();
            self.lines[self.row].extend(current);
        } else {
            return;
        }
        self.dirty = true;
    }

    pub fn delete(&mut self) {
        if self.col < self.lines[self.row].len() {
            self.lines[self.row].remove(self.col);
        } else if self.row + 1 < self.lines.len() {
            let next = self.lines.remove(self.row + 1);
            self.lines[self.row].extend(next);
        } else {
            return;
        }
        self.dirty = true;
    }

    pub fn left(&mut self) {
        if self.col > 0 {
            self.col -= 1;
        } else if self.row > 0 {
            self.row -= 1;
            self.col = self.lines[self.row].len();
        }
    }

    pub fn right(&mut self) {
        if self.col < self.lines[self.row].len() {
            self.col += 1;
        } else if self.row + 1 < self.lines.len() {
            self.row += 1;
            self.col = 0;
        }
    }

    pub fn up(&mut self) {
        if self.row > 0 {
            self.row -= 1;
            self.col = self.col.min(self.lines[self.row].len());
        }
    }

    pub fn down(&mut self) {
        if self.row + 1 < self.lines.len() {
            self.row += 1;
            self.col = self.col.min(self.lines[self.row].len());
        }
    }

    pub fn home(&mut self) {
        self.col = 0;
    }

    pub fn end(&mut self) {
        self.col = self.lines[self.row].len();
    }

    pub fn page(&mut self, delta: isize) {
        let target = self.row as isize + delta;
        self.row = target.clamp(0, self.lines.len() as isize - 1) as usize;
        self.col = self.col.min(self.lines[self.row].len());
    }

    /// Keeps the cursor inside a viewport `height` rows tall.
    pub fn follow_cursor(&mut self, height: usize) {
        if height == 0 {
            return;
        }
        if self.row < self.scroll {
            self.scroll = self.row;
        } else if self.row >= self.scroll + height {
            self.scroll = self.row + 1 - height;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn take_empties_the_field() {
        let mut input = TextInput::default();
        for ch in "hello".chars() {
            input.insert(ch);
        }
        assert_eq!(input.take(), "hello");
        assert!(input.is_empty());
    }

    #[test]
    fn word_delete_eats_trailing_space_then_the_word() {
        let mut input = TextInput::default();
        for ch in "fixed the redirect ".chars() {
            input.insert(ch);
        }
        input.delete_word_back();
        assert_eq!(input.text(), "fixed the ");
    }

    #[test]
    fn cursor_motion_respects_multibyte_characters() {
        let mut input = TextInput::default();
        for ch in "héllo".chars() {
            input.insert(ch);
        }
        input.left();
        input.backspace();
        assert_eq!(input.text(), "hélo");
    }

    #[test]
    fn view_scrolls_to_keep_the_cursor_visible() {
        let mut input = TextInput::default();
        for ch in "0123456789".chars() {
            input.insert(ch);
        }
        let (visible, col) = input.view(5);
        assert!(col < 5, "cursor at {col} is off screen");
        assert!(visible.ends_with('9'), "{visible}");
    }

    #[test]
    fn view_shows_everything_when_it_fits() {
        let mut input = TextInput::default();
        for ch in "abc".chars() {
            input.insert(ch);
        }
        assert_eq!(input.view(20), ("abc".to_string(), 3));
    }

    #[test]
    fn newline_splits_at_the_cursor() {
        let mut area = TextArea::new("abcd");
        area.right();
        area.right();
        area.newline();
        assert_eq!(area.lines(), vec!["ab".to_string(), "cd".to_string()]);
    }

    #[test]
    fn backspace_joins_lines_at_the_seam() {
        let mut area = TextArea::new("ab\ncd");
        area.down();
        area.home();
        area.backspace();
        assert_eq!(area.lines(), vec!["abcd".to_string()]);
        assert_eq!(area.cursor(), (0, 2));
    }

    #[test]
    fn round_trips_through_text() {
        let area = TextArea::new("one\ntwo\nthree");
        assert_eq!(area.to_text(), "one\ntwo\nthree\n");
    }

    #[test]
    fn an_empty_body_still_has_one_line() {
        let area = TextArea::new("");
        assert_eq!(area.lines().len(), 1);
        assert_eq!(area.cursor(), (0, 0));
    }

    #[test]
    fn scroll_follows_the_cursor_down_and_back() {
        let mut area = TextArea::new(&"x\n".repeat(50));
        area.page(30);
        area.follow_cursor(10);
        assert!(area.scroll > 0);
        area.page(-30);
        area.follow_cursor(10);
        assert_eq!(area.scroll, 0);
    }
}
