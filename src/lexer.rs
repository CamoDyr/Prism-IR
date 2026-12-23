//! UTF-8 lexer for Prism-IR v0.1 with 1-based line/column tracking.

use crate::diagnostics::Diagnostic;
use crate::literals::truncate_node;

#[path = "lexer_str.rs"]
mod lexer_str;

const KEYWORDS: &[&str] = &[
    "fn",
    "let",
    "if",
    "ret",
    "pre",
    "post",
    "example",
    "cap",
    "and",
    "or",
    "not",
    "true",
    "false",
    "u32",
    "i64",
    "f64",
    "bool",
    "str",
    "to-f64",
    "read-file",
    "write-file",
    "append-file",
    "file-exists",
    "call",
    "loop_bounded",
    "max_steps",
    "lib",
    "export",
    "use",
    "as",
];

const OPS: &[&str] = &[
    "+", "-", "*", "/", "==", "!=", "<", "<=", ">", ">=", "->", "=>",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TokenKind {
    LParen,
    RParen,
    Number(String),
    Str(String),
    Ident(String),
    Keyword(String),
    Op(String),
}

#[derive(Clone, Debug)]
pub struct Token {
    pub kind: TokenKind,
    pub line: usize,
    pub col: usize,
    pub canon: String,
}

pub struct LexResult {
    pub tokens: Vec<Token>,
    pub errors: Vec<Diagnostic>,
}

fn is_ident(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn is_number(s: &str) -> bool {
    let b = s.as_bytes();
    let mut i = 0;
    if b.get(i) == Some(&b'-') {
        i += 1;
    }
    let start = i;
    while b.get(i).is_some_and(|x| x.is_ascii_digit()) {
        i += 1;
    }
    if i == start {
        return false;
    }
    if b.get(i) == Some(&b'.') {
        i += 1;
        let frac = i;
        while b.get(i).is_some_and(|x| x.is_ascii_digit()) {
            i += 1;
        }
        if i == frac {
            return false;
        }
    }
    i == b.len()
}

fn looks_like_number(raw: &str) -> bool {
    let mut it = raw.chars();
    match it.next() {
        Some(c) if c.is_ascii_digit() => true,
        Some('-') => it.next().is_some_and(|c| c.is_ascii_digit()),
        _ => false,
    }
}

pub(crate) fn bump(chars: &[char], idx: &mut usize, line: &mut usize, col: &mut usize) -> char {
    let c = chars[*idx];
    *idx += 1;
    if c == '\n' {
        *line += 1;
        *col = 1;
    } else if c == '\r' {
        if *idx < chars.len() && chars[*idx] == '\n' {
            *idx += 1;
        }
        *line += 1;
        *col = 1;
    } else {
        *col += 1;
    }
    c
}

pub fn lex(src: &str) -> LexResult {
    let chars: Vec<char> = src.chars().collect();
    let mut idx = 0;
    let mut line = 1;
    let mut col = 1;
    let mut tokens = Vec::new();
    let mut errors = Vec::new();
    while idx < chars.len() {
        let c = chars[idx];
        if c == ' ' || c == '\t' || c == '\r' || c == '\n' {
            bump(&chars, &mut idx, &mut line, &mut col);
            continue;
        }
        if c == ';' {
            while idx < chars.len() && chars[idx] != '\n' && chars[idx] != '\r' {
                bump(&chars, &mut idx, &mut line, &mut col);
            }
            continue;
        }
        let start_line = line;
        let start_col = col;
        if c == '(' || c == ')' {
            bump(&chars, &mut idx, &mut line, &mut col);
            let kind = if c == '(' {
                TokenKind::LParen
            } else {
                TokenKind::RParen
            };
            tokens.push(Token {
                kind,
                line: start_line,
                col: start_col,
                canon: c.to_string(),
            });
            continue;
        }
        if c == '"' {
            if let Some(tok) =
                lexer_str::scan_string(&chars, &mut idx, &mut line, &mut col, &mut errors)
            {
                tokens.push(tok);
            }
            continue;
        }
        let mut raw = String::new();
        while idx < chars.len() {
            let ch = chars[idx];
            if matches!(ch, ' ' | '\t' | '\r' | '\n' | '(' | ')' | ';' | '"') {
                break;
            }
            raw.push(ch);
            bump(&chars, &mut idx, &mut line, &mut col);
        }
        if is_number(&raw) {
            tokens.push(Token {
                kind: TokenKind::Number(raw.clone()),
                line: start_line,
                col: start_col,
                canon: raw,
            });
        } else if looks_like_number(&raw) {
            errors.push(Diagnostic::new(
                "E_LEX",
                &truncate_node(&raw),
                start_line,
                start_col,
                format!("Invalid number literal '{}'", truncate_node(&raw)),
                "Numbers must match -?[0-9]+(\\.[0-9]+)? with digits after any decimal point.",
            ));
        } else if OPS.contains(&raw.as_str()) {
            tokens.push(Token {
                kind: TokenKind::Op(raw.clone()),
                line: start_line,
                col: start_col,
                canon: raw,
            });
        } else if KEYWORDS.contains(&raw.as_str()) {
            tokens.push(Token {
                kind: TokenKind::Keyword(raw.clone()),
                line: start_line,
                col: start_col,
                canon: raw,
            });
        } else if is_ident(&raw) {
            tokens.push(Token {
                kind: TokenKind::Ident(raw.clone()),
                line: start_line,
                col: start_col,
                canon: raw,
            });
        } else {
            let shown = if raw.trim().is_empty() {
                raw.chars()
                    .map(|c| format!("\\u{{{:04x}}}", c as u32))
                    .collect::<String>()
            } else {
                truncate_node(&raw)
            };
            errors.push(Diagnostic::new(
                "E_IDENT",
                &shown,
                start_line,
                start_col,
                format!("Invalid identifier or atom '{}'", shown),
                "Identifiers match [A-Za-z_][A-Za-z0-9_]*; use only valid operators and keywords.",
            ));
        }
    }
    LexResult { tokens, errors }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(src: &str) -> Vec<TokenKind> {
        let r = lex(src);
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        r.tokens.into_iter().map(|t| t.kind).collect()
    }

    #[test]
    fn lexes_negative_number_and_minus() {
        assert_eq!(
            kinds("-5 - x"),
            vec![
                TokenKind::Number("-5".into()),
                TokenKind::Op("-".into()),
                TokenKind::Ident("x".into())
            ]
        );
    }

    #[test]
    fn decodes_string_escapes_and_tracks_crlf() {
        let r = lex("\"a\\\"b\\n\"\r\n(fn");
        assert!(r.errors.is_empty());
        assert_eq!(r.tokens[0].kind, TokenKind::Str("a\"b\n".into()));
        assert_eq!(r.tokens[0].canon, "\"a\\\"b\\n\"");
        assert_eq!((r.tokens[1].line, r.tokens[1].col), (2, 1));
    }

    #[test]
    fn reports_lex_and_ident_errors() {
        let r = lex("\"unterminated\n123abc foo-bar");
        let codes: Vec<&str> = r.errors.iter().map(|e| e.code.as_str()).collect();
        assert_eq!(codes, vec!["E_LEX", "E_LEX", "E_IDENT"]);
        assert_eq!(r.errors[0].line, 1);
        assert_eq!(r.errors[2].line, 2);
    }
}
