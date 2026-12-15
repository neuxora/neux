//! Reusable single-line text buffer for the overlay's "input focus mode" (To-do now, Ask Xarr later).
//!
//! Pure editing logic only; the Win32 side (clearing `WS_EX_NOACTIVATE`, foreground, `WM_CHAR` /
//! `WM_KEYDOWN` routing) lives in `main.rs`.

pub const MAX_CHARS: usize = 200;

/// Editing keys the overlay forwards from `WM_KEYDOWN`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditKey {
    Backspace,
    Delete,
    Left,
    Right,
    Home,
    End,
}

/// Win32 virtual-key codes the overlay cares about while a field has focus.
pub mod vk {
    pub const BACK: u32 = 0x08;
    pub const RETURN: u32 = 0x0D;
    pub const ESCAPE: u32 = 0x1B;
    pub const END: u32 = 0x23;
    pub const HOME: u32 = 0x24;
    pub const LEFT: u32 = 0x25;
    pub const RIGHT: u32 = 0x27;
    pub const DELETE: u32 = 0x2E;
}

/// What a key press means for the field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAction {
    Edit(EditKey),
    Submit,
    Cancel,
    Ignore,
}

pub fn classify_key(vk_code: u32) -> KeyAction {
    match vk_code {
        vk::BACK => KeyAction::Edit(EditKey::Backspace),
        vk::DELETE => KeyAction::Edit(EditKey::Delete),
        vk::LEFT => KeyAction::Edit(EditKey::Left),
        vk::RIGHT => KeyAction::Edit(EditKey::Right),
        vk::HOME => KeyAction::Edit(EditKey::Home),
        vk::END => KeyAction::Edit(EditKey::End),
        vk::RETURN => KeyAction::Submit,
        vk::ESCAPE => KeyAction::Cancel,
        _ => KeyAction::Ignore,
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextBuffer {
    text: String,
    /// Caret position in chars (0..=len).
    caret: usize,
    /// Pending UTF-16 high surrogate from `WM_CHAR`.
    high: Option<u16>,
}

impl TextBuffer {
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn caret(&self) -> usize {
        self.caret
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    fn len(&self) -> usize {
        self.text.chars().count()
    }

    fn byte_at(&self, char_idx: usize) -> usize {
        self.text.char_indices().nth(char_idx).map_or(self.text.len(), |(b, _)| b)
    }

    /// Text before the caret (for measuring the caret x position).
    pub fn before_caret(&self) -> &str {
        &self.text[..self.byte_at(self.caret)]
    }

    /// Insert a printable char at the caret. Returns false if rejected (control char / full).
    pub fn insert(&mut self, c: char) -> bool {
        if c.is_control() || self.len() >= MAX_CHARS {
            return false;
        }
        let b = self.byte_at(self.caret);
        self.text.insert(b, c);
        self.caret += 1;
        true
    }

    /// Feed one UTF-16 unit from `WM_CHAR`, combining surrogate pairs.
    pub fn push_utf16(&mut self, unit: u16) -> bool {
        match (self.high.take(), unit) {
            (Some(hi), lo @ 0xDC00..=0xDFFF) => char::decode_utf16([hi, lo])
                .next()
                .and_then(|r| r.ok())
                .is_some_and(|c| self.insert(c)),
            (_, hi @ 0xD800..=0xDBFF) => {
                self.high = Some(hi);
                false
            }
            (_, u) => char::from_u32(u as u32).is_some_and(|c| self.insert(c)),
        }
    }

    /// Apply an editing key. Returns true if the text or caret changed.
    pub fn edit(&mut self, key: EditKey) -> bool {
        let before = (self.caret, self.text.len());
        match key {
            EditKey::Backspace if self.caret > 0 => {
                let b = self.byte_at(self.caret - 1);
                self.text.remove(b);
                self.caret -= 1;
            }
            EditKey::Delete if self.caret < self.len() => {
                let b = self.byte_at(self.caret);
                self.text.remove(b);
            }
            EditKey::Left => self.caret = self.caret.saturating_sub(1),
            EditKey::Right => self.caret = (self.caret + 1).min(self.len()),
            EditKey::Home => self.caret = 0,
            EditKey::End => self.caret = self.len(),
            _ => {}
        }
        before != (self.caret, self.text.len())
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Take the trimmed text out and reset the buffer.
    pub fn take(&mut self) -> String {
        let out = self.text.trim().to_string();
        self.clear();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(s: &str) -> TextBuffer {
        let mut b = TextBuffer::default();
        for c in s.chars() {
            b.insert(c);
        }
        b
    }

    #[test]
    fn insert_and_backspace_at_caret() {
        let mut b = typed("helo");
        b.edit(EditKey::Left);
        b.insert('l');
        assert_eq!((b.text(), b.caret()), ("hello", 4));
        assert_eq!(b.before_caret(), "hell");
        assert!(b.edit(EditKey::Backspace));
        assert_eq!(b.text(), "helo");
        b.edit(EditKey::Home);
        assert!(!b.edit(EditKey::Backspace)); // nothing before caret
        assert!(b.edit(EditKey::Delete));
        assert_eq!(b.text(), "elo");
        b.edit(EditKey::End);
        assert!(!b.edit(EditKey::Delete) && !b.edit(EditKey::Right));
        assert_eq!(b.caret(), 3);
    }

    #[test]
    fn multibyte_and_surrogates() {
        let mut b = typed("a\u{e9}b");
        b.edit(EditKey::Left);
        b.edit(EditKey::Backspace); // removes the 2-byte e-acute
        assert_eq!(b.text(), "ab");
        // U+1F600 as a surrogate pair.
        assert!(!b.push_utf16(0xD83D));
        assert!(b.push_utf16(0xDE00));
        assert_eq!(b.text(), "a\u{1F600}b");
        assert_eq!(b.caret(), 2);
        assert!(b.edit(EditKey::Backspace));
        assert_eq!(b.text(), "ab");
    }

    #[test]
    fn rejects_control_chars_and_overflow() {
        let mut b = TextBuffer::default();
        assert!(!b.insert('\n') && !b.insert('\u{8}') && !b.push_utf16(13));
        for _ in 0..MAX_CHARS + 10 {
            b.insert('x');
        }
        assert_eq!(b.text().chars().count(), MAX_CHARS);
    }

    #[test]
    fn take_trims_and_resets_and_keys_classify() {
        let mut b = typed("  buy milk ");
        assert_eq!(b.take(), "buy milk");
        assert!(b.is_empty() && b.caret() == 0);
        assert_eq!(classify_key(vk::RETURN), KeyAction::Submit);
        assert_eq!(classify_key(vk::ESCAPE), KeyAction::Cancel);
        assert_eq!(classify_key(vk::LEFT), KeyAction::Edit(EditKey::Left));
        assert_eq!(classify_key(0x41), KeyAction::Ignore);
    }
}
