//! String literal scanning for the Prism-IR lexer.

use crate::diagnostics::Diagnostic;
use crate::lexer::{bump, Token, TokenKind};
use crate::literals::{prism_string_literal, truncate_node};

/// Scan a string literal; `chars[*idx]` must be the opening quote.
pub(crate) fn scan_string(
    chars: &[char],
    idx: &mut usize,
    line: &mut usize,
    col: &mut usize,
    errors: &mut Vec<Diagnostic>,
) -> Option<Token> {
    let start_line = *line;
    let start_col = *col;
    bump(chars, idx, line, col);
    let mut decoded = String::new();
    let mut raw = String::from("\"");
    let mut closed = false;
    let mut reported = false;
    while *idx < chars.len() {
        let ch = chars[*idx];
        if ch == '\n' || ch == '\r' {
            errors.push(Diagnostic::new(
                "E_LEX",
                &truncate_node(&raw),
                start_line,
                start_col,
                "Unterminated string literal",
                "Close the string with '\"' before the end of the line.",
            ));
            reported = true;
            break;
        }
        if ch == '"' {
            bump(chars, idx, line, col);
            raw.push('"');
            closed = true;
            break;
        }
        if ch == '\\' {
            let esc_line = *line;
            let esc_col = *col;
            bump(chars, idx, line, col);
            match chars.get(*idx).copied() {
                Some('\\') => {
                    bump(chars, idx, line, col);
                    decoded.push('\\');
                    raw.push_str("\\\\");
                }
                Some('"') => {
                    bump(chars, idx, line, col);
                    decoded.push('"');
                    raw.push_str("\\\"");
                }
                Some('n') => {
                    bump(chars, idx, line, col);
                    decoded.push('\n');
                    raw.push_str("\\n");
                }
                Some('t') => {
                    bump(chars, idx, line, col);
                    decoded.push('\t');
                    raw.push_str("\\t");
                }
                Some('r') => {
                    bump(chars, idx, line, col);
                    decoded.push('\r');
                    raw.push_str("\\r");
                }
                Some(other) => {
                    let text = format!("\\{}", other);
                    errors.push(Diagnostic::new(
                        "E_LEX",
                        &text,
                        esc_line,
                        esc_col,
                        format!("Invalid string escape '{}'", text),
                        "Use one of the escapes \\\\, \\\", \\n, \\t, \\r.",
                    ));
                    raw.push_str(&text);
                    reported = true;
                    if other != '\n' && other != '\r' {
                        bump(chars, idx, line, col);
                        decoded.push(other);
                    } else {
                        break;
                    }
                }
                None => {
                    errors.push(Diagnostic::new(
                        "E_LEX",
                        "\"",
                        esc_line,
                        esc_col,
                        "Unterminated string escape at end of file",
                        "Add a valid escape character and a closing '\"'.",
                    ));
                    reported = true;
                    break;
                }
            }
            continue;
        }
        raw.push(ch);
        decoded.push(ch);
        bump(chars, idx, line, col);
    }
    if !closed && !reported {
        errors.push(Diagnostic::new(
            "E_LEX",
            &truncate_node(&raw),
            start_line,
            start_col,
            "Unterminated string literal",
            "Add a closing '\"' to finish the string literal.",
        ));
    }
    if closed {
        Some(Token {
            kind: TokenKind::Str(decoded.clone()),
            line: start_line,
            col: start_col,
            canon: prism_string_literal(&decoded),
        })
    } else {
        None
    }
}
