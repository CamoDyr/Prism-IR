//! Function definition parsing (signature, clauses, body).

use super::form_node;
use super::parser_clause::parse_clauses;
use super::parser_expr::{parse_expr, Cursor};
use crate::ast::*;
use crate::diagnostics::Diagnostic;
use crate::lexer::{Token, TokenKind};
use crate::literals::{is_reserved, truncate_node};

fn parse_type_tok(tok: &Token, what: &str) -> Result<Type, Diagnostic> {
    let ty = match &tok.kind {
        TokenKind::Keyword(k) => Type::from_keyword(k),
        _ => None,
    };
    ty.ok_or_else(|| {
        Diagnostic::new(
            "E_SYNTAX",
            &truncate_node(&tok.canon),
            tok.line,
            tok.col,
            format!("Expected {} type name, found '{}'", what, tok.canon),
            "Use one of the types u32, i64, f64, bool, str.",
        )
    })
}

pub(super) fn parse_fn(slice: &[Token], diags: &mut Vec<Diagnostic>) -> Option<Func> {
    let open = &slice[0];
    let mut cur = Cursor {
        toks: slice,
        pos: 1,
    };
    let syntax = |tok: &Token, msg: &str, hint: &str| {
        Diagnostic::new(
            "E_SYNTAX",
            &truncate_node(&tok.canon),
            tok.line,
            tok.col,
            msg,
            hint,
        )
    };
    match cur.peek() {
        Some(t) if matches!(&t.kind, TokenKind::Keyword(k) if k == "fn") => cur.pos += 1,
        Some(_) => {
            let node = form_node(slice, 0);
            diags.push(Diagnostic::new(
                "E_SYNTAX",
                &node,
                open.line,
                open.col,
                "Top-level form must start with 'fn'",
                "Use (fn name ((param type) ...) -> type clauses... body).",
            ));
            return None;
        }
        None => return None,
    }
    let name_tok = cur.peek()?.clone();
    let name = match &name_tok.kind {
        TokenKind::Ident(n) => n.clone(),
        _ => {
            diags.push(syntax(
                &name_tok,
                "Expected function name identifier",
                "Function names match [A-Za-z_][A-Za-z0-9_]*.",
            ));
            return None;
        }
    };
    if is_reserved(&name) {
        diags.push(Diagnostic::new(
            "E_RESERVED_IDENT",
            &name_tok.canon,
            name_tok.line,
            name_tok.col,
            format!("Function name '{}' is reserved", name),
            "Rename the function; reserved names are result, unsafe, and Rust keywords.",
        ));
    }
    cur.pos += 1;
    let lp = cur.peek()?.clone();
    if !matches!(lp.kind, TokenKind::LParen) {
        diags.push(syntax(
            &lp,
            "Expected '(' to start parameter list",
            "Use (fn name ((param type) ...) -> type ...).",
        ));
        return None;
    }
    cur.pos += 1;
    let mut params: Vec<Param> = Vec::new();
    let mut param_names: std::collections::HashSet<String> = std::collections::HashSet::new();
    loop {
        match cur.peek() {
            Some(t) if matches!(t.kind, TokenKind::RParen) => {
                cur.pos += 1;
                break;
            }
            Some(t) if matches!(t.kind, TokenKind::LParen) => cur.pos += 1,
            Some(t) => {
                diags.push(syntax(
                    t,
                    "Malformed parameter list",
                    "Each parameter is (name type), e.g. (hits u32).",
                ));
                return None;
            }
            None => return None,
        }
        let pname_tok = cur.peek()?.clone();
        let pname = match &pname_tok.kind {
            TokenKind::Ident(n) => n.clone(),
            _ => {
                diags.push(syntax(
                    &pname_tok,
                    "Expected parameter name identifier",
                    "Each parameter is (name type).",
                ));
                return None;
            }
        };
        if is_reserved(&pname) {
            diags.push(Diagnostic::new(
                "E_RESERVED_IDENT",
                &pname,
                pname_tok.line,
                pname_tok.col,
                format!("Parameter name '{}' is reserved", pname),
                "Rename the parameter; reserved names are result, unsafe, and Rust keywords.",
            ));
        }
        if !param_names.insert(pname.clone()) {
            diags.push(Diagnostic::new(
                "E_DUPLICATE_BINDING",
                &pname,
                pname_tok.line,
                pname_tok.col,
                format!("Duplicate parameter name '{}'", pname),
                "Parameters and let bindings in one function must have unique names.",
            ));
        }
        cur.pos += 1;
        let pty_tok = cur.peek()?.clone();
        let pty = match parse_type_tok(&pty_tok, "parameter") {
            Ok(t) => t,
            Err(d) => {
                diags.push(d);
                return None;
            }
        };
        cur.pos += 1;
        match cur.peek() {
            Some(t) if matches!(t.kind, TokenKind::RParen) => cur.pos += 1,
            Some(t) => {
                diags.push(syntax(
                    t,
                    "Malformed parameter: expected ')' after type",
                    "Each parameter is (name type).",
                ));
                return None;
            }
            None => return None,
        }
        params.push(Param {
            name: pname,
            ty: pty,
            line: pname_tok.line,
            col: pname_tok.col,
            node: pname_tok.canon.clone(),
        });
    }
    let arrow = cur.peek()?.clone();
    if !matches!(&arrow.kind, TokenKind::Op(o) if o == "->") {
        diags.push(syntax(
            &arrow,
            "Expected '->' before return type",
            "Write the signature as (fn name ((param type) ...) -> type ...).",
        ));
        return None;
    }
    cur.pos += 1;
    let ret_tok = cur.peek()?.clone();
    let ret = match parse_type_tok(&ret_tok, "return") {
        Ok(t) => t,
        Err(d) => {
            diags.push(d);
            return None;
        }
    };
    cur.pos += 1;
    let clauses = match parse_clauses(&mut cur) {
        Ok(c) => c,
        Err(d) => {
            diags.push(d);
            return None;
        }
    };
    let (caps, pres, posts, examples) =
        (clauses.caps, clauses.pres, clauses.posts, clauses.examples);
    if cur.at_rparen() {
        let tok = cur.peek().unwrap();
        diags.push(syntax(
            tok,
            "Missing function body",
            "Add a single body expression after all clauses.",
        ));
        return None;
    }
    let body = match parse_expr(&mut cur) {
        Ok(e) => e,
        Err(d) => {
            diags.push(d);
            return None;
        }
    };
    match cur.peek() {
        Some(t) if matches!(t.kind, TokenKind::RParen) => {}
        Some(t) => {
            diags.push(syntax(
                t,
                "Unexpected token after function body",
                "Place all clauses before the body and provide exactly one body expression.",
            ));
            return None;
        }
        None => return None,
    }
    let fn_node = format!("fn {}", name);
    if pres.is_empty() {
        diags.push(Diagnostic::new(
            "E_PRE_MISSING",
            &fn_node,
            open.line,
            open.col,
            format!("Function '{}' is missing a (pre ...) clause", name),
            "Add at least one (pre <bool-expr>) clause before the body.",
        ));
    }
    if posts.is_empty() {
        diags.push(Diagnostic::new(
            "E_POST_MISSING",
            &fn_node,
            open.line,
            open.col,
            format!("Function '{}' is missing a (post ...) clause", name),
            "Add at least one (post <bool-expr>) clause before the body.",
        ));
    }
    if examples.is_empty() {
        diags.push(Diagnostic::new(
            "E_EXAMPLE_MISSING",
            &fn_node,
            open.line,
            open.col,
            format!("Function '{}' is missing an (example ...) clause", name),
            "Add at least one (example (param literal) ... => literal) clause before the body.",
        ));
    }
    Some(Func {
        name,
        name_line: name_tok.line,
        name_col: name_tok.col,
        name_node: name_tok.canon.clone(),
        line: open.line,
        col: open.col,
        params,
        ret,
        caps,
        pres,
        posts,
        examples,
        body,
    })
}
