//! Lexer for Prism-IR v1.0 profiles (byte literals, new atoms, spans).

use crate::diagnostics::Diagnostic;

#[path = "v10_lex_str.rs"]
mod lex_str;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TokKind {
    LParen,
    RParen,
    Str(String),
    Bytes(Vec<u8>),
    Atom(String),
}

#[derive(Clone, Debug)]
pub struct Tok {
    pub kind: TokKind,
    pub line: usize,
    pub col: usize,
}

pub struct LexOut {
    pub tokens: Vec<Tok>,
    pub errors: Vec<Diagnostic>,
}

pub(super) struct Cursor {
    chars: Vec<char>,
    idx: usize,
    line: usize,
    col: usize,
}

impl Cursor {
    pub(super) fn peek(&self) -> Option<char> {
        self.chars.get(self.idx).copied()
    }
    pub(super) fn peek_n(&self, n: usize) -> Option<char> {
        self.chars.get(self.idx + n).copied()
    }
    pub(super) fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.idx += 1;
        if c == '\n' {
            self.line += 1;
            self.col = 1;
        } else if c == '\r' {
            if self.peek() == Some('\n') {
                self.idx += 1;
            }
            self.line += 1;
            self.col = 1;
        } else {
            self.col += 1;
        }
        Some(c)
    }
}

fn atom_char(c: char) -> bool {
    c.is_ascii_alphanumeric()
        || matches!(
            c,
            '_' | '-' | '+' | '*' | '/' | '<' | '>' | '=' | '!' | '.' | '?'
        )
}

pub(super) fn err(
    code: &str,
    node: &str,
    line: usize,
    col: usize,
    msg: &str,
    hint: &str,
) -> Diagnostic {
    Diagnostic::new(code, node, line, col, msg, hint)
}

pub fn lex(src: &str) -> LexOut {
    let mut cur = Cursor {
        chars: src.chars().collect(),
        idx: 0,
        line: 1,
        col: 1,
    };
    let mut tokens = Vec::new();
    let mut errors = Vec::new();
    while let Some(c) = cur.peek() {
        if c.is_whitespace() {
            cur.bump();
            continue;
        }
        if c == ';' {
            while let Some(x) = cur.peek() {
                if x == '\n' || x == '\r' {
                    break;
                }
                cur.bump();
            }
            continue;
        }
        let (line, col) = (cur.line, cur.col);
        if c == '(' || c == ')' {
            cur.bump();
            tokens.push(Tok {
                kind: if c == '(' {
                    TokKind::LParen
                } else {
                    TokKind::RParen
                },
                line,
                col,
            });
            continue;
        }
        if c == '"' {
            if let Some(t) = lex_str::scan_string(&mut cur, &mut errors) {
                tokens.push(t);
            }
            continue;
        }
        if c == 'b' && cur.peek_n(1) == Some('"') {
            if let Some(t) = lex_str::scan_bytes(&mut cur, &mut errors) {
                tokens.push(t);
            }
            continue;
        }
        let mut raw = String::new();
        while let Some(ch) = cur.peek() {
            if ch.is_whitespace() || matches!(ch, '(' | ')' | ';' | '"') || !atom_char(ch) {
                break;
            }
            cur.bump();
            raw.push(ch);
        }
        if raw.is_empty() {
            let bad = cur.bump().unwrap_or(c);
            errors.push(err(
                "E_IDENT",
                &bad.to_string(),
                line,
                col,
                &format!("Invalid character '{}'", bad),
                "Use identifiers, numbers, strings, byte literals, or parentheses.",
            ));
            continue;
        }
        if cur.peek().is_some_and(|ch| {
            !ch.is_whitespace() && !matches!(ch, '(' | ')' | ';' | '"') && !atom_char(ch)
        }) {
            errors.push(err(
                "E_IDENT",
                &raw,
                line,
                col,
                &format!("Invalid atom '{}'", raw),
                "Identifiers must use ASCII letters, digits, and underscores.",
            ));
        }
        tokens.push(Tok {
            kind: TokKind::Atom(raw),
            line,
            col,
        });
    }
    LexOut { tokens, errors }
}
