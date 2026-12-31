//! Static GBNF grammar export for Prism-IR v0.1.

pub const GRAMMAR: &str = r#"root ::= ws module ws
module ::= top-form (ws top-form)*
top-form ::= function | lib-decl | use-decl
function ::= "(" ws "fn" ws1 identifier ws "(" ws params? ws ")" ws "->" ws1 type ws clause (ws clause)* ws expression ws ")"
clause ::= cap-clause | pre-clause | post-clause | example-clause
lib-decl ::= "(" ws "lib" ws1 identifier ws1 "(" ws "export" ws1 identifier (ws1 identifier)* ws ")" ws ")"
use-decl ::= "(" ws "use" ws1 string (ws use-item)* ws ")"
use-item ::= "(" ws identifier (ws "as" ws1 identifier)? ws ")"
params ::= param (ws param)*
param ::= "(" ws identifier ws1 type ws ")"
type ::= "u32" | "i64" | "f64" | "bool" | "str"
cap-clause ::= "(" ws "cap" ws1 capability ws ")"
capability ::= "none" | "fs_read" | "fs_write"
pre-clause ::= "(" ws "pre" ws1 expression ws ")"
post-clause ::= "(" ws "post" ws1 expression ws ")"
example-clause ::= "(" ws "example" (ws1 example-args)? ws1 "=>" ws1 literal ws ")"
example-args ::= example-arg (ws1 example-arg)*
example-arg ::= "(" ws identifier ws1 literal ws ")"
expression ::= literal | identifier | "(" ws "let" ws1 "(" ws (binding (ws1 binding)*)? ws ")" ws expression ws ")" | "(" ws "if" ws1 expression ws1 expression ws1 expression ws ")" | "(" ws "ret" ws1 expression ws ")" | "(" ws "and" ws1 expression ws1 expression ws ")" | "(" ws "or" ws1 expression ws1 expression ws ")" | "(" ws "not" ws1 expression ws ")" | "(" ws arithmetic ws1 expression ws1 expression ws ")" | "(" ws comparison ws1 expression ws1 expression ws ")" | "(" ws "to-f64" ws1 expression ws ")" | "(" ws "read-file" ws1 expression ws ")" | "(" ws "write-file" ws1 expression ws1 expression ws ")" | "(" ws "append-file" ws1 expression ws1 expression ws ")" | "(" ws "file-exists" ws1 expression ws ")" | "(" ws "call" ws1 identifier (ws1 expression)* ws ")" | "(" ws "loop_bounded" ws1 loop-index ws loop-acc ws loop-max ws step-expression ws ")"
step-expression ::= literal | identifier | "(" ws "let" ws1 "(" ws (step-binding (ws1 step-binding)*)? ws ")" ws step-expression ws ")" | "(" ws "if" ws1 step-expression ws1 step-expression ws1 step-expression ws ")" | "(" ws "ret" ws1 step-expression ws ")" | "(" ws "and" ws1 step-expression ws1 step-expression ws ")" | "(" ws "or" ws1 step-expression ws1 step-expression ws ")" | "(" ws "not" ws1 step-expression ws ")" | "(" ws arithmetic ws1 step-expression ws1 step-expression ws ")" | "(" ws comparison ws1 step-expression ws1 step-expression ws ")" | "(" ws "to-f64" ws1 step-expression ws ")" | "(" ws "read-file" ws1 step-expression ws ")" | "(" ws "write-file" ws1 step-expression ws1 step-expression ws ")" | "(" ws "append-file" ws1 step-expression ws1 step-expression ws ")" | "(" ws "file-exists" ws1 step-expression ws ")" | "(" ws "call" ws1 identifier (ws1 step-expression)* ws ")"
loop-index ::= "(" ws "(" ws identifier ws1 loop-index-type ws ")" ws step-expression ws1 step-expression ws ")"
loop-index-type ::= "u32" | "i64"
loop-acc ::= "(" ws "(" ws identifier ws1 type ws ")" ws step-expression ws ")"
loop-max ::= "(" ws "max_steps" ws1 loop-bound ws ")"
loop-bound ::= "100000" | [1-9] [0-9]? [0-9]? [0-9]? [0-9]?
step-binding ::= "(" ws identifier ws1 type ws1 step-expression ws ")"
binding ::= "(" ws identifier ws1 type ws1 expression ws ")"
arithmetic ::= "+" | "-" | "*" | "/"
comparison ::= "==" | "!=" | "<" | "<=" | ">" | ">="
literal ::= number | "true" | "false" | string
identifier ::= [A-Za-z_] [A-Za-z0-9_]*
number ::= "-"? [0-9]+ ("." [0-9]+)?
string ::= "\"" ("\\" ["\\ntr] | [^"\\\n\r])* "\""
comment ::= ";" [^\r\n]*
ws ::= ([ \t\r\n] | comment)*
ws1 ::= ([ \t\r\n] | comment)+
"#;

pub fn grammar() -> &'static str {
    GRAMMAR
}

pub fn grammar_for(profile: &str) -> Option<&'static str> {
    match profile {
        "v09" => Some(grammar()),
        "v10" => Some(crate::v10::gbnf::GRAMMAR_V10),
        "sw-gb" => Some(crate::v10::gbnf::GRAMMAR_SW_GB),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grammar_covers_all_required_tokens() {
        let g = grammar();
        assert!(g.len() >= 500);
        assert!(g.starts_with("root ::="));
        for tok in [
            "root",
            "module",
            "function",
            "param",
            "type",
            "clause",
            "expression",
            "step-expression",
            "literal",
            "identifier",
            "number",
            "string",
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
            "to-f64",
            "u32",
            "i64",
            "f64",
            "bool",
            "str",
            "+",
            "-",
            "*",
            "/",
            "==",
            "!=",
            "<",
            "<=",
            ">",
            ">=",
            "->",
            "=>",
            "call",
            "loop_bounded",
            "max_steps",
            "loop-bound",
            "lib",
            "export",
            "use",
            "use-item",
            "\"as\"",
        ] {
            assert!(g.contains(tok), "missing {}", tok);
        }
    }

    #[test]
    fn grammar_matches_docs_prism_gbnf() {
        let docs = include_str!("../docs/prism.gbnf");
        assert_eq!(
            grammar().replace("\r\n", "\n"),
            docs.replace("\r\n", "\n"),
            "src/gbnf.rs GRAMMAR and docs/prism.gbnf must stay identical"
        );
    }

    #[test]
    fn string_escape_char_set_matches_lexer() {
        assert!(grammar().contains(r#"["\\ntr]"#));
        assert!(!grammar().contains(r#"["\\" "#));
        assert!(!grammar().contains("[\"\\\\\" \"n\""));
    }
}
