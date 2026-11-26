//! Shared cursor used by each language's `strip_comments`.
//!
//! Comments can only be removed correctly while tracking strings (`'http://x'` is not a
//! comment, `// don't "quote"` is not a string), so each language walks its source with
//! a `Scanner` and decides what each token is. Line breaks are always preserved so
//! `^`-anchored regexes keep working.

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Escapes {
    Yes,
    No,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Lines {
    /// An unescaped newline ends the string, so an unterminated quote can't swallow the file.
    Single,
    Multi,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Contents {
    Keep,
    /// Drop everything between the delimiters except newlines.
    Blank,
}

/// Cursor over the source that writes the cleaned text to `out`.
pub struct Scanner {
    chars: Vec<char>,
    pos: usize,
    out: String,
}

impl Scanner {
    pub fn new(source: &str) -> Self {
        Self {
            chars: source.chars().collect(),
            pos: 0,
            out: String::with_capacity(source.len()),
        }
    }

    pub fn finish(self) -> String {
        self.out
    }

    pub fn peek(&self, offset: usize) -> Option<char> {
        self.chars.get(self.pos + offset).copied()
    }

    pub fn prev(&self, back: usize) -> Option<char> {
        self.pos.checked_sub(back).and_then(|i| self.chars.get(i).copied())
    }

    /// Copies up to `n` chars to the output unchanged.
    pub fn copy(&mut self, n: usize) {
        let end = (self.pos + n).min(self.chars.len());
        self.out.extend(&self.chars[self.pos..end]);
        self.pos = end;
    }

    /// Skips to the end of the line, keeping the newline.
    pub fn skip_line_comment(&mut self) {
        while self.peek(0).is_some_and(|c| c != '\n') {
            self.pos += 1;
        }
    }

    /// Skips a `/* */` comment, keeping its newlines.
    pub fn skip_block_comment(&mut self) {
        self.pos += 2;
        while let Some(c) = self.peek(0) {
            if c == '*' && self.peek(1) == Some('/') {
                self.pos += 2;
                break;
            }
            if c == '\n' {
                self.out.push('\n');
            }
            self.pos += 1;
        }
        self.out.push(' ');
    }

    /// Consumes a string literal whose opening delimiter is `open_len` chars long.
    /// Delimiters are always kept.
    pub fn string(
        &mut self,
        open_len: usize,
        close: &[char],
        escapes: Escapes,
        lines: Lines,
        contents: Contents,
    ) {
        self.copy(open_len);
        while let Some(c) = self.peek(0) {
            if self.chars[self.pos..].starts_with(close) {
                self.copy(close.len());
                return;
            }
            if lines == Lines::Single && c == '\n' {
                return;
            }
            let len = if escapes == Escapes::Yes && c == '\\' { 2 } else { 1 };
            let end = (self.pos + len).min(self.chars.len());
            for &ch in &self.chars[self.pos..end] {
                if contents == Contents::Keep || ch == '\n' {
                    self.out.push(ch);
                }
            }
            self.pos = end;
        }
    }
}
