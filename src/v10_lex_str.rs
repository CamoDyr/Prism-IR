//! String and byte-literal scanners for the v1.0 lexer.

use crate::diagnostics::Diagnostic;
use crate::v10::profile::MAX_BYTES_CAP;

use super::{err, Cursor, Tok, TokKind};

pub(super) fn scan_string(cur: &mut Cursor, errors: &mut Vec<Diagnostic>) -> Option<Tok> {
    let (line, col) = (cur.line, cur.col);
    cur.bump();
    let mut out = String::new();
    let mut closed = false;
    while let Some(c) = cur.peek() {
        if c == '\n' || c == '\r' {
            errors.push(err(
                "E_LEX",
                "\"",
                line,
                col,
                "Unterminated string literal",
                "Close the string with '\"' before the end of the line.",
            ));
            break;
        }
        if c == '"' {
            cur.bump();
            closed = true;
            break;
        }
        if c == '\\' {
            let (el, ec) = (cur.line, cur.col);
            cur.bump();
            match cur.peek() {
                Some('\\') => {
                    cur.bump();
                    out.push('\\');
                }
                Some('"') => {
                    cur.bump();
                    out.push('"');
                }
                Some('n') => {
                    cur.bump();
                    out.push('\n');
                }
                Some('t') => {
                    cur.bump();
                    out.push('\t');
                }
                Some('r') => {
                    cur.bump();
                    out.push('\r');
                }
                other => {
                    let shown = other
                        .map(|x| format!("\\{}", x))
                        .unwrap_or_else(|| "\\".into());
                    errors.push(err(
                        "E_LEX",
                        &shown,
                        el,
                        ec,
                        &format!("Invalid string escape '{}'", shown),
                        "Use \\\\, \\\", \\n, \\t, or \\r.",
                    ));
                    if other.is_some_and(|x| x != '\n' && x != '\r') {
                        cur.bump();
                    }
                }
            }
            continue;
        }
        cur.bump();
        out.push(c);
    }
    if !closed && !errors.iter().any(|e| e.line == line && e.col == col) {
        errors.push(err(
            "E_LEX",
            "\"",
            line,
            col,
            "Unterminated string literal",
            "Add a closing '\"' to finish the string literal.",
        ));
    }
    closed.then_some(Tok {
        kind: TokKind::Str(out),
        line,
        col,
    })
}

pub(super) fn scan_bytes(cur: &mut Cursor, errors: &mut Vec<Diagnostic>) -> Option<Tok> {
    let (line, col) = (cur.line, cur.col);
    cur.bump();
    cur.bump();
    let mut out: Vec<u8> = Vec::new();
    let mut closed = false;
    while let Some(c) = cur.peek() {
        if c == '\n' || c == '\r' {
            errors.push(err(
                "E_LEX",
                "b\"",
                line,
                col,
                "Unterminated byte literal",
                "Close the byte literal with '\"' on the same line.",
            ));
            break;
        }
        if c == '"' {
            cur.bump();
            closed = true;
            break;
        }
        if c == '\\' {
            let (el, ec) = (cur.line, cur.col);
            cur.bump();
            match cur.peek() {
                Some('\\') => {
                    cur.bump();
                    out.push(b'\\');
                }
                Some('"') => {
                    cur.bump();
                    out.push(b'"');
                }
                Some('n') => {
                    cur.bump();
                    out.push(b'\n');
                }
                Some('t') => {
                    cur.bump();
                    out.push(b'\t');
                }
                Some('r') => {
                    cur.bump();
                    out.push(b'\r');
                }
                Some('x') => {
                    cur.bump();
                    let h1 = cur.peek().and_then(|x| x.to_digit(16));
                    let h2 = cur.peek_n(1).and_then(|x| x.to_digit(16));
                    match (h1, h2) {
                        (Some(a), Some(b)) => {
                            cur.bump();
                            cur.bump();
                            out.push(((a << 4) | b) as u8);
                        }
                        _ => errors.push(err(
                            "E_LEX",
                            "\\x",
                            el,
                            ec,
                            "Invalid byte escape: expected \\xHH with two hex digits",
                            "Use exactly two hex digits after \\x, for example \\x41.",
                        )),
                    }
                }
                other => {
                    errors.push(err(
                        "E_LEX",
                        "b\"",
                        el,
                        ec,
                        &format!("Invalid byte escape '\\{}'", other.unwrap_or(' ')),
                        "Byte literals allow \\\\, \\\", \\n, \\t, \\r, and \\xHH.",
                    ));
                    if other.is_some_and(|x| x != '\n' && x != '\r') {
                        cur.bump();
                    }
                }
            }
            continue;
        }
        cur.bump();
        if !c.is_ascii() {
            errors.push(err(
                "E_LEX",
                "b\"",
                line,
                col,
                "Byte literal contains a non-ASCII character",
                "Use ASCII characters or \\xHH escapes inside b\"...\".",
            ));
        } else {
            out.push(c as u8);
        }
    }
    if !closed
        && !errors
            .iter()
            .any(|e| e.line == line && e.col == col && e.message == "Unterminated byte literal")
    {
        errors.push(err(
            "E_LEX",
            "b\"",
            line,
            col,
            "Unterminated byte literal",
            "Add a closing '\"' to finish the byte literal.",
        ));
    }
    if out.len() > MAX_BYTES_CAP {
        errors.push(err(
            "E_BYTES_CAP",
            "b\"...\"",
            line,
            col,
            "Byte literal exceeds 1048576 bytes",
            "Keep byte literals at or below 1 MiB.",
        ));
    }
    closed.then_some(Tok {
        kind: TokKind::Bytes(out),
        line,
        col,
    })
}
