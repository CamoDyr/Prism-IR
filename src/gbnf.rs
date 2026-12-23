//! Static GBNF grammar export for Prism-IR v0.1.

pub const GRAMMAR: &str = r#"root ::= ws module ws
module ::= top-form (ws1 top-form)*
top-form ::= function | lib-decl | use-decl
function ::= "(" ws "fn" ws1 identifier ws1 "(" ws params? ws ")" ws "->" ws1 type ws1 cap-clause (ws1 pre-clause)+ (ws1 post-clause)+ (ws1 example-clause)+ ws1 expression ws ")"
lib-decl ::= "(" ws "lib" ws1 identifier ws1 "(" ws "export" ws1 identifier (ws1 identifier)* ws ")" ws ")"
use-decl ::= "(" ws "use" ws1 string (ws1 use-item)* ws ")"
use-item ::= "(" ws identifier (ws1 "as" ws1 identifier)? ws ")"
params ::= param (ws1 param)*
param ::= "(" ws identifier ws1 type ws ")"
type ::= "u32" | "i64" | "f64" | "bool" | "str"
cap-clause ::= "(" ws "cap" ws1 capability ws ")"
capability ::= "none" | "fs_read" | "fs_write"
pre-clause ::= "(" ws "pre" ws1 expression ws ")"
post-clause ::= "(" ws "post" ws1 expression ws ")"
example-clause ::= "(" ws "example" (ws1 example-args)? ws1 "=>" ws1 literal ws ")"
example-args ::= example-arg (ws1 example-arg)*
example-arg ::= "(" ws identifier ws1 literal ws ")"
expression ::= literal | identifier | "(" ws "let" ws1 "(" ws (binding (ws1 binding)*)? ws ")" ws1 expression ws ")" | "(" ws "if" ws1 expression ws1 expression ws1 expression ws ")" | "(" ws "ret" ws1 expression ws ")" | "(" ws "and" ws1 expression ws1 expression ws ")" | "(" ws "or" ws1 expression ws1 expression ws ")" | "(" ws "not" ws1 expression ws ")" | "(" ws arithmetic ws1 expression ws1 expression ws ")" | "(" ws comparison ws1 expression ws1 expression ws ")" | "(" ws "to-f64" ws1 expression ws ")" | "(" ws "read-file" ws1 expression ws ")" | "(" ws "write-file" ws1 expression ws1 expression ws ")" | "(" ws "append-file" ws1 expression ws1 expression ws ")" | "(" ws "file-exists" ws1 expression ws ")" | "(" ws "call" ws1 identifier (ws1 expression)* ws ")" | "(" ws "loop_bounded" ws1 loop-index ws1 loop-acc ws1 loop-max ws1 expression ws ")"
loop-index ::= "(" ws "(" ws identifier ws1 loop-index-type ws ")" ws1 expression ws1 expression ws ")"
loop-index-type ::= "u32" | "i64"
loop-acc ::= "(" ws "(" ws identifier ws1 type ws ")" ws1 expression ws ")"
loop-max ::= "(" ws "max_steps" ws1 loop-bound ws ")"
loop-bound ::= "100000" | [1-9] [0-9]? [0-9]? [0-9]? [0-9]?
binding ::= "(" ws identifier ws1 type ws1 expression ws ")"
arithmetic ::= "+" | "-" | "*" | "/"
comparison ::= "==" | "!=" | "<" | "<=" | ">" | ">="
literal ::= number | "true" | "false" | string
identifier ::= [A-Za-z_] [A-Za-z0-9_]*
number ::= "-"? [0-9]+ ("." [0-9]+)?
string ::= "\"" ("\\" ["\\" "n" "t" "r"] | [^"\\\n\r])* "\""
ws ::= [ \t\r\n]*
ws1 ::= [ \t\r\n]+
"#;

pub fn grammar() -> &'static str {
    GRAMMAR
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
}
