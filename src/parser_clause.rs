//! Clause parsing (cap, pre, post, example) before a function body.

use super::form_node;
use super::parser_example::parse_example;
use super::parser_expr::{parse_expr_required, Cursor};
use crate::ast::{CapClause, Contract, Example};
use crate::diagnostics::Diagnostic;
use crate::lexer::{Token, TokenKind};
use crate::literals::truncate_node;

pub(super) struct Clauses {
    pub caps: Vec<CapClause>,
    pub pres: Vec<Contract>,
    pub posts: Vec<Contract>,
    pub examples: Vec<Example>,
}

fn is_clause_start(cur: &Cursor<'_>) -> bool {
    matches!(
        cur.toks.get(cur.pos + 1),
        Some(Token { kind: TokenKind::Keyword(k), .. })
            if matches!(k.as_str(), "cap" | "pre" | "post" | "example")
    )
}

pub(super) fn parse_clauses(cur: &mut Cursor<'_>) -> Result<Clauses, Diagnostic> {
    let mut out = Clauses {
        caps: Vec::new(),
        pres: Vec::new(),
        posts: Vec::new(),
        examples: Vec::new(),
    };
    while is_clause_start(cur) {
        let start = cur.pos;
        let open_tok = cur.toks[start].clone();
        let node = form_node(cur.toks, start);
        let head = match &cur.toks[start + 1].kind {
            TokenKind::Keyword(k) => k.clone(),
            _ => unreachable!(),
        };
        cur.pos += 2;
        match head.as_str() {
            "cap" => {
                let t = cur.peek().ok_or_else(|| {
                    Diagnostic::new(
                        "E_SYNTAX",
                        &truncate_node(&open_tok.canon),
                        open_tok.line,
                        open_tok.col,
                        "Malformed cap clause",
                        "Use (cap none).",
                    )
                })?;
                let cap_name = match &t.kind {
                    TokenKind::Ident(n) => n.clone(),
                    _ => {
                        return Err(Diagnostic::new(
                            "E_SYNTAX",
                            &truncate_node(&t.canon),
                            t.line,
                            t.col,
                            "Expected capability name identifier",
                            "Use (cap none) in v0.1.",
                        ))
                    }
                };
                cur.pos += 1;
                cur.expect_rparen("cap clause")?;
                out.caps.push(CapClause {
                    name: cap_name,
                    line: open_tok.line,
                    col: open_tok.col,
                    node: node.clone(),
                });
            }
            "pre" | "post" => {
                let expr = parse_expr_required(cur, &head)?;
                cur.expect_rparen("contract clause")?;
                let c = Contract {
                    expr,
                    line: open_tok.line,
                    col: open_tok.col,
                    node: node.clone(),
                };
                if head == "pre" {
                    out.pres.push(c);
                } else {
                    out.posts.push(c);
                }
            }
            "example" => {
                let example = parse_example(cur, &open_tok, &node)?;
                out.examples.push(example);
            }
            _ => unreachable!(),
        }
    }
    Ok(out)
}
