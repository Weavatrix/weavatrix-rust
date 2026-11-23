//! Read access to one script's lite token stream.

use weavatrix_parse::{Token, TokenKind};

/// The lite tokens of one script source, with every bracket's partner.
pub(super) struct Cursor<'source> {
    pub(super) text: &'source str,
    pub(super) tokens: &'source [Token],
    partners: Vec<usize>,
}

impl<'source> Cursor<'source> {
    pub(super) fn new(text: &'source str, tokens: &'source [Token]) -> Self {
        let mut partners = vec![usize::MAX; tokens.len()];
        let mut open: Vec<(usize, u8)> = Vec::new();
        for (index, token) in tokens.iter().enumerate() {
            if token.kind != TokenKind::Punctuation {
                continue;
            }
            let mark = token.text(text).as_bytes().first().copied().unwrap_or(0);
            match mark {
                b'(' | b'[' | b'{' => open.push((index, mark)),
                b')' | b']' | b'}' => {
                    let wanted = match mark {
                        b')' => b'(',
                        b']' => b'[',
                        _ => b'{',
                    };
                    // A stray closer leaves the open groups alone, so one
                    // typo cannot pair every later bracket with a wrong one.
                    if open.last().is_some_and(|(_, opener)| *opener == wanted)
                        && let Some((opener, _)) = open.pop()
                    {
                        partners[opener] = index;
                        partners[index] = opener;
                    }
                }
                _ => {}
            }
        }
        Self {
            text,
            tokens,
            partners,
        }
    }

    pub(super) fn len(&self) -> usize {
        self.tokens.len()
    }

    pub(super) fn text_at(&self, index: usize) -> &'source str {
        self.tokens
            .get(index)
            .map_or("", |token| token.text(self.text))
    }

    pub(super) fn kind(&self, index: usize) -> Option<TokenKind> {
        self.tokens.get(index).map(|token| token.kind)
    }

    pub(super) fn identifier(&self, index: usize) -> bool {
        self.kind(index) == Some(TokenKind::Identifier)
    }

    pub(super) fn is(&self, index: usize, word: &str) -> bool {
        self.identifier(index) && self.text_at(index) == word
    }

    pub(super) fn punct(&self, index: usize, mark: &str) -> bool {
        self.kind(index) == Some(TokenKind::Punctuation) && self.text_at(index) == mark
    }

    /// Whether `mark` follows the token at `index` with nothing between them.
    pub(super) fn joined(&self, index: usize, mark: &str) -> bool {
        self.punct(index + 1, mark)
            && self.tokens.get(index).map(|token| token.end)
                == self.tokens.get(index + 1).map(|token| token.start)
    }

    /// Whether `index` is the `=` of an `=>`, which the tokenizer emits as two
    /// adjacent punctuation tokens.
    pub(super) fn arrow(&self, index: usize) -> bool {
        self.punct(index, "=") && self.joined(index, ">")
    }

    /// `+1` for an opening bracket, `-1` for a closing one.
    pub(super) fn bracket(&self, index: usize) -> i32 {
        if self.kind(index) != Some(TokenKind::Punctuation) {
            return 0;
        }
        match self.text_at(index) {
            "(" | "[" | "{" => 1,
            ")" | "]" | "}" => -1,
            _ => 0,
        }
    }

    /// The bracket that closes or opens the one at `index`.
    pub(super) fn partner(&self, index: usize) -> Option<usize> {
        self.partners
            .get(index)
            .copied()
            .filter(|partner| *partner != usize::MAX)
    }

    pub(super) fn line(&self, index: usize) -> u32 {
        self.tokens.get(index).map_or(0, |token| token.line)
    }

    /// The line the token at `index` ends on; templates span lines.
    pub(super) fn last_line(&self, index: usize) -> u32 {
        self.tokens.get(index).map_or(0, |token| {
            let breaks = token.text(self.text).matches('\n').count();
            token
                .line
                .saturating_add(u32::try_from(breaks).unwrap_or(u32::MAX))
        })
    }

    /// The token that holds byte `offset`: a reference relocated out of a
    /// template literal sits inside that template's single token.
    pub(super) fn holding(&self, offset: usize) -> Option<usize> {
        self.tokens
            .partition_point(|token| token.start <= offset)
            .checked_sub(1)
    }

    /// The `>` that closes the angle brackets opened at `open`, stepping over
    /// nested brackets and the `>` of an `=>`.
    pub(super) fn angle_end(&self, open: usize) -> Option<usize> {
        let limit = (open + 128).min(self.len());
        let mut angles = 0_i32;
        let mut cursor = open;
        while cursor < limit {
            if self.bracket(cursor) > 0 {
                cursor = self.partner(cursor)? + 1;
                continue;
            }
            if self.bracket(cursor) < 0 || self.punct(cursor, ";") {
                return None;
            }
            if self.punct(cursor, "<") {
                angles += 1;
            } else if self.punct(cursor, ">") && !self.arrow(cursor.wrapping_sub(1)) {
                angles -= 1;
                if angles == 0 {
                    return Some(cursor);
                }
            }
            cursor += 1;
        }
        None
    }
}
