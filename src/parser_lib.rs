//! Parsers for top-level LEL forms: (lib name (export fn...)) and (use "lib" (...)).

use super::form_node;
use super::parser_cursor::Cursor;
use crate::ast::{LibDecl, UseDecl, UseItem};
use crate::diagnostics::Diagnostic;
use crate::lexer::{Token, TokenKind};
use crate::literals::{is_reserved, truncate_node};

fn syntax(tok: &Token, msg: impl Into<String>, hint: impl Into<String>) -> Diagnostic {
    Diagnostic::new(
        "E_SYNTAX",
        &truncate_node(&tok.canon),
        tok.line,
        tok.col,
        msg,
        hint,
    )
}

macro_rules! need {
    ($diags:ident, $e:expr) => {
        match $e {
            Ok(v) => v,
            Err(d) => {
                $diags.push(d);
                return None;
            }
        }
    };
}

macro_rules! need_tok {
    ($diags:ident, $cur:ident) => {
        match $cur.peek() {
            Some(t) => t,
            None => {
                $diags.push($cur.syntax_here(
                    "Unexpected end of input in LEL form",
                    "Close the form with the missing ')' or tokens.",
                ));
                return None;
            }
        }
    };
}

fn expect_keyword(cur: &mut Cursor<'_>, kw: &str) -> Result<Token, Diagnostic> {
    let tok = cur.peek().ok_or_else(|| {
        Diagnostic::new(
            "E_SYNTAX",
            kw,
            1,
            1,
            format!("Expected '{}'", kw),
            format!("Write ({} ...).", kw),
        )
    })?;
    match &tok.kind {
        TokenKind::Keyword(k) if k == kw => {
            let out = tok.clone();
            cur.pos += 1;
            Ok(out)
        }
        _ => Err(syntax(
            tok,
            format!("Expected '{}', found '{}'", kw, tok.canon),
            format!("Write ({} ...).", kw),
        )),
    }
}

fn expect_lparen(cur: &mut Cursor<'_>, what: &str) -> Result<Token, Diagnostic> {
    let tok = cur.peek().ok_or_else(|| {
        Diagnostic::new(
            "E_SYNTAX",
            what,
            1,
            1,
            format!("Expected '(' for {}", what),
            "Check the form parentheses and closing ')'.",
        )
    })?;
    if matches!(tok.kind, TokenKind::LParen) {
        let out = tok.clone();
        cur.pos += 1;
        Ok(out)
    } else {
        Err(syntax(
            tok,
            format!("Expected '(' for {}", what),
            "Check the form parentheses and closing ')'.",
        ))
    }
}

fn ident(
    cur: &mut Cursor<'_>,
    what: &str,
    hint: &str,
    diags: &mut Vec<Diagnostic>,
) -> Option<String> {
    let tok = need_tok!(diags, cur).clone();
    match &tok.kind {
        TokenKind::Ident(name) => {
            if is_reserved(name) {
                diags.push(Diagnostic::new(
                    "E_RESERVED_IDENT",
                    &tok.canon,
                    tok.line,
                    tok.col,
                    format!("Identifier '{}' is reserved", name),
                    "Rename it; reserved names cannot be used as identifiers.",
                ));
            }
            cur.pos += 1;
            Some(name.clone())
        }
        _ => {
            diags.push(syntax(
                &tok,
                format!("Expected {} identifier, found '{}'", what, tok.canon),
                hint,
            ));
            None
        }
    }
}

pub(super) fn parse_lib(slice: &[Token], diags: &mut Vec<Diagnostic>) -> Option<LibDecl> {
    let mut cur = Cursor {
        toks: slice,
        pos: 0,
    };
    let open = need!(diags, expect_lparen(&mut cur, "lib form"));
    need!(diags, expect_keyword(&mut cur, "lib"));
    let name = ident(
        &mut cur,
        "library name",
        "Use a simple identifier such as (lib math (export clamp_i64)).",
        diags,
    )?;
    need!(diags, expect_lparen(&mut cur, "export list"));
    need!(diags, expect_keyword(&mut cur, "export"));
    let mut exports = Vec::new();
    loop {
        let tok = need_tok!(diags, cur).clone();
        match &tok.kind {
            TokenKind::RParen => {
                cur.pos += 1;
                break;
            }
            TokenKind::Ident(_) => {
                let n = ident(
                    &mut cur,
                    "exported function",
                    "List exported function names as identifiers inside (export ...).",
                    diags,
                )?;
                if exports.contains(&n) {
                    diags.push(Diagnostic::new(
                        "E_IMPORT",
                        &tok.canon,
                        tok.line,
                        tok.col,
                        format!("Duplicate exported function '{}'", n),
                        "List each exported function once in (export ...).",
                    ));
                } else {
                    exports.push(n);
                }
            }
            _ => {
                diags.push(syntax(
                    &tok,
                    format!(
                        "Expected exported function identifier, found '{}'",
                        tok.canon
                    ),
                    "List exported function names as identifiers inside (export ...).",
                ));
                return None;
            }
        }
    }
    if exports.is_empty() {
        diags.push(Diagnostic::new(
            "E_IMPORT",
            "export",
            open.line,
            open.col,
            "(export ...) must list at least one function",
            "Add one or more exported function names inside (export ...).",
        ));
    }
    let end = need_tok!(diags, cur).clone();
    if !matches!(end.kind, TokenKind::RParen) {
        diags.push(syntax(
            &end,
            "Unexpected token after (export ...) in (lib ...)",
            "Use (lib name (export fn1 fn2 ...)).",
        ));
        return None;
    }
    Some(LibDecl {
        name,
        exports,
        line: open.line,
        col: open.col,
        node: form_node(slice, 0),
    })
}

pub(super) fn parse_use(slice: &[Token], diags: &mut Vec<Diagnostic>) -> Option<UseDecl> {
    let mut cur = Cursor {
        toks: slice,
        pos: 0,
    };
    let open = need!(diags, expect_lparen(&mut cur, "use form"));
    need!(diags, expect_keyword(&mut cur, "use"));
    let lib_tok = need_tok!(diags, cur).clone();
    let lib = match &lib_tok.kind {
        TokenKind::Str(s) => s.clone(),
        _ => {
            diags.push(syntax(
                &lib_tok,
                "Expected a quoted library name after 'use'",
                "Use (use \"math\" (clamp_i64 as clamp)).",
            ));
            return None;
        }
    };
    cur.pos += 1;
    let mut items = Vec::new();
    loop {
        let tok = need_tok!(diags, cur).clone();
        match &tok.kind {
            TokenKind::RParen => break,
            TokenKind::LParen => {
                cur.pos += 1;
                let name_tok = need_tok!(diags, cur).clone();
                let name = ident(
                    &mut cur,
                    "imported function",
                    "Use (fn_name) or (fn_name as alias).",
                    diags,
                )?;
                let alias = match cur.peek().map(|t| &t.kind) {
                    Some(TokenKind::Keyword(k)) if k == "as" => {
                        cur.pos += 1;
                        ident(
                            &mut cur,
                            "import alias",
                            "Use (fn_name as alias) with an identifier alias.",
                            diags,
                        )?
                    }
                    _ => name.clone(),
                };
                if let Err(d) = cur.expect_rparen("use item") {
                    diags.push(d);
                    return None;
                }
                items.push(UseItem {
                    name,
                    alias,
                    line: name_tok.line,
                    col: name_tok.col,
                });
            }
            _ => {
                diags.push(syntax(
                    &tok,
                    format!("Expected import item, found '{}'", tok.canon),
                    "Use (use \"lib\" (fn1) (fn2 as alias)).",
                ));
                return None;
            }
        }
    }
    if items.is_empty() {
        diags.push(Diagnostic::new(
            "E_IMPORT",
            "use",
            open.line,
            open.col,
            "(use ...) must import at least one function",
            "Add one or more parenthesized import items after the library name.",
        ));
    }
    Some(UseDecl {
        lib,
        items,
        line: open.line,
        col: open.col,
        node: form_node(slice, 0),
    })
}
