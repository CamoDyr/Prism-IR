//! Structural parser entry: tokens -> AST with canonical source text.

use std::collections::HashSet;

use crate::ast::Module;
use crate::diagnostics::Diagnostic;
use crate::lexer::{Token, TokenKind};
use crate::literals::truncate_node;

#[path = "parser_call.rs"]
mod parser_call;
#[path = "parser_clause.rs"]
mod parser_clause;
#[path = "parser_cursor.rs"]
mod parser_cursor;
#[path = "parser_example.rs"]
mod parser_example;
#[path = "parser_expr.rs"]
mod parser_expr;
#[path = "parser_fn.rs"]
mod parser_fn;
#[path = "parser_io.rs"]
mod parser_io;
#[path = "parser_let.rs"]
mod parser_let;
#[path = "parser_lib.rs"]
mod parser_lib;
#[path = "parser_loop.rs"]
mod parser_loop;

enum TopForm<'a> {
    Atom(&'a Token),
    List(&'a [Token]),
}

pub(crate) fn render_range(toks: &[Token], start: usize, end: usize) -> String {
    let mut out = String::new();
    for (i, tok) in toks[start..end].iter().enumerate() {
        if i > 0 {
            let prev = &toks[start + i - 1].kind;
            let cur = &tok.kind;
            if !matches!(prev, TokenKind::LParen) && !matches!(cur, TokenKind::RParen) {
                out.push(' ');
            }
        }
        out.push_str(&tok.canon);
    }
    out
}

pub(crate) fn matching_close(toks: &[Token], start: usize) -> usize {
    let mut depth = 0usize;
    for (i, t) in toks.iter().enumerate().skip(start) {
        match t.kind {
            TokenKind::LParen => depth += 1,
            TokenKind::RParen => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return i;
                }
            }
            _ => {}
        }
    }
    toks.len().saturating_sub(1)
}

pub(crate) fn form_node(toks: &[Token], lparen: usize) -> String {
    let close = matching_close(toks, lparen);
    truncate_node(&render_range(toks, lparen + 1, close))
}

fn check_depth_and_balance(tokens: &[Token], diags: &mut Vec<Diagnostic>) {
    let mut depth = 0usize;
    let mut stack: Vec<&Token> = Vec::new();
    for tok in tokens {
        match tok.kind {
            TokenKind::LParen => {
                depth += 1;
                stack.push(tok);
                if depth > 128 {
                    diags.push(Diagnostic::new(
                        "E_DEPTH",
                        "(",
                        tok.line,
                        tok.col,
                        "S-expression nesting depth exceeds 128",
                        "Reduce nesting below 128 parentheses using let bindings or smaller expressions.",
                    ));
                    return;
                }
            }
            TokenKind::RParen => {
                depth = depth.saturating_sub(1);
                if stack.pop().is_none() {
                    diags.push(Diagnostic::new(
                        "E_PAREN",
                        ")",
                        tok.line,
                        tok.col,
                        "Unexpected ')' without a matching '('",
                        "Remove the extra ')' or add the matching '(' before it.",
                    ));
                }
            }
            _ => {}
        }
    }
    if let Some(tok) = stack.last() {
        diags.push(Diagnostic::new(
            "E_PAREN",
            "(",
            tok.line,
            tok.col,
            "Unclosed '(' before end of file",
            "Add the missing ')' to close this form.",
        ));
    }
}

fn split_top_level(tokens: &[Token]) -> Vec<TopForm<'_>> {
    let mut forms = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        if matches!(tokens[i].kind, TokenKind::LParen) {
            let start = i;
            let mut depth = 0usize;
            while i < tokens.len() {
                match tokens[i].kind {
                    TokenKind::LParen => depth += 1,
                    TokenKind::RParen => {
                        depth = depth.saturating_sub(1);
                        if depth == 0 {
                            i += 1;
                            break;
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
            forms.push(TopForm::List(&tokens[start..i]));
        } else {
            forms.push(TopForm::Atom(&tokens[i]));
            i += 1;
        }
    }
    forms
}

pub fn parse(tokens: &[Token]) -> (Module, Vec<Diagnostic>) {
    let mut diags = Vec::new();
    check_depth_and_balance(tokens, &mut diags);
    let empty_module = || Module {
        functions: vec![],
        lib: None,
        uses: vec![],
        imports: vec![],
    };
    if !diags.is_empty() {
        return (empty_module(), diags);
    }
    let mut functions = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut lib: Option<crate::ast::LibDecl> = None;
    let mut uses: Vec<crate::ast::UseDecl> = Vec::new();
    for form in split_top_level(tokens) {
        match form {
            TopForm::Atom(tok) => diags.push(Diagnostic::new(
                "E_SYNTAX",
                &truncate_node(&tok.canon),
                tok.line,
                tok.col,
                format!("Expected a top-level (fn ...) form, found '{}'", tok.canon),
                "Wrap each form in parentheses, e.g. (fn name ...), (lib ...), or (use ...).",
            )),
            TopForm::List(slice) => {
                let head = slice.get(1).map(|t| &t.kind);
                match head {
                    Some(TokenKind::Keyword(k)) if k == "lib" => {
                        if let Some(d) = parser_lib::parse_lib(slice, &mut diags) {
                            if lib.is_some() {
                                diags.push(Diagnostic::new(
                                    "E_IMPORT",
                                    &d.node,
                                    d.line,
                                    d.col,
                                    "Duplicate (lib ...) declaration in module",
                                    "A module may contain at most one (lib <name> (export ...)) form.",
                                ));
                            } else {
                                lib = Some(d);
                            }
                        }
                    }
                    Some(TokenKind::Keyword(k)) if k == "use" => {
                        if let Some(u) = parser_lib::parse_use(slice, &mut diags) {
                            uses.push(u);
                        }
                    }
                    _ => {
                        if let Some(f) = parser_fn::parse_fn(slice, &mut diags) {
                            if !seen.insert(f.name.clone()) {
                                diags.push(Diagnostic::new(
                                    "E_DUPLICATE_FN",
                                    &f.name,
                                    f.name_line,
                                    f.name_col,
                                    format!("Duplicate function name '{}'", f.name),
                                    "Rename or remove one of the duplicate function definitions.",
                                ));
                            }
                            functions.push(f);
                        }
                    }
                }
            }
        }
    }
    if functions.is_empty() && diags.is_empty() {
        diags.push(Diagnostic::new(
            "E_NO_FUNCTIONS",
            "module",
            1,
            1,
            "Module contains no functions",
            "Add at least one (fn ...) definition.",
        ));
    }
    (
        Module {
            functions,
            lib,
            uses,
            imports: vec![],
        },
        diags,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::lex;

    #[test]
    fn reports_depth_limit_and_unknown_form() {
        let nested = format!(
            "(fn f () -> bool {} true{})",
            "(not ".repeat(130),
            ")".repeat(130)
        );
        let r = lex(&nested);
        let (_, diags) = parse(&r.tokens);
        assert!(diags.iter().any(|d| d.code == "E_DEPTH"));
        let src =
            "(fn f () -> bool (cap none) (pre true) (post true) (example => true) (while true))";
        let r = lex(src);
        let (_, diags) = parse(&r.tokens);
        assert!(diags.iter().any(|d| d.code == "E_UNKNOWN_FORM"));
    }

    #[test]
    fn reports_unbalanced_parens() {
        let r = lex("(fn f () -> bool (cap none)");
        let (_, diags) = parse(&r.tokens);
        assert_eq!(diags[0].code, "E_PAREN");
        assert_eq!((diags[0].line, diags[0].col), (1, 1));
        let r = lex(")");
        let (_, diags) = parse(&r.tokens);
        assert_eq!(diags[0].code, "E_PAREN");
    }

    #[test]
    fn parse_ok_tracks_canonical_forms() {
        let src =
            "(fn f ((x u32)) -> u32 (cap none) (pre (> x 0)) (post true) (example (x 1) => 1) x)";
        let r = lex(src);
        let (m, diags) = parse(&r.tokens);
        assert!(diags.is_empty(), "{:?}", diags);
        assert_eq!(m.functions.len(), 1);
        assert_eq!(m.functions[0].pres[0].node, "pre (> x 0)");
        assert_eq!(m.functions[0].body.canon, "x");
    }
}
