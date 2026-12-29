//! Compact GBNF grammar for `prism shell` `(step (...))` commands.

pub const GRAMMAR: &str = r#"root ::= ws step ws
step ::= "(" ws "step" ws command ws ")"
command ::= read-file | write-file | append-file | exec | run-ir | status | reset-taint | undo-session
read-file ::= "(" ws "read-file" ws string ws ")"
write-file ::= "(" ws "write-file" ws string ws1 string ws ")"
append-file ::= "(" ws "append-file" ws string ws1 string ws ")"
exec ::= "(" ws "exec" ws1 string (ws1 string)* ws ")"
run-ir ::= "(" ws "run-ir" ws1 string ws ")"
status ::= "(" ws "status" ws ")"
reset-taint ::= "(" ws "reset-taint" ws ")"
undo-session ::= "(" ws "undo-session" ws ")"
string ::= "\"" ("\\" ["\\nrt] | [^"\\\x00-\x1f])* "\""
ws ::= [ \t\r\n]*
ws1 ::= [ \t\r\n]+
"#;

/// Host-only reset grammar: `reset-taint` is intentionally absent so untrusted
/// model output cannot even generate the host/trust-boundary command.
pub const UNTRUSTED_GRAMMAR: &str = r#"root ::= ws step ws
step ::= "(" ws "step" ws command ws ")"
command ::= read-file | write-file | append-file | exec | run-ir | status | undo-session
read-file ::= "(" ws "read-file" ws string ws ")"
write-file ::= "(" ws "write-file" ws string ws1 string ws ")"
append-file ::= "(" ws "append-file" ws string ws1 string ws ")"
exec ::= "(" ws "exec" ws1 string (ws1 string)* ws ")"
run-ir ::= "(" ws "run-ir" ws1 string ws ")"
status ::= "(" ws "status" ws ")"
undo-session ::= "(" ws "undo-session" ws ")"
string ::= "\"" ("\\" ["\\nrt] | [^"\\\x00-\x1f])* "\""
ws ::= [ \t\r\n]*
ws1 ::= [ \t\r\n]+
"#;

pub fn grammar() -> &'static str {
    GRAMMAR
}

pub fn grammar_no_reset_taint() -> &'static str {
    UNTRUSTED_GRAMMAR
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_grammar_covers_all_step_forms() {
        let g = grammar();
        assert!(g.starts_with("root ::="));
        for token in [
            "root",
            "step",
            "command",
            "read-file",
            "write-file",
            "append-file",
            "exec",
            "run-ir",
            "status",
            "reset-taint",
            "undo-session",
            "string",
            "ws",
            "ws1",
        ] {
            assert!(g.contains(token), "missing {}", token);
        }
    }

    #[test]
    fn shell_grammar_matches_docs_prism_shell_gbnf() {
        let docs = include_str!("../docs/prism_shell.gbnf");
        assert_eq!(
            grammar().replace("\r\n", "\n"),
            docs.replace("\r\n", "\n"),
            "src/shell_gbnf.rs GRAMMAR and docs/prism_shell.gbnf must stay identical"
        );
    }
}
