use prism::v10::gbnf::{GRAMMAR_SW_GB, GRAMMAR_V10};

#[test]
fn sw_gb_grammar_has_defined_string_and_plan_comment_support() {
    assert!(GRAMMAR_SW_GB.contains("string ::="));
    assert!(GRAMMAR_SW_GB.contains("comment ::="));
    assert!(GRAMMAR_SW_GB.contains("use-decl ::= \"(\" ws \"use\" ws1 string"));
    assert!(!GRAMMAR_SW_GB.contains("str\" | \"bytes"));
    assert!(GRAMMAR_SW_GB.contains("ws ::= ([ \\t\\r\\n] | comment)*"));
    assert!(GRAMMAR_V10.contains("comment ::="));
}

#[test]
fn grammar_lookup_returns_nonempty_sw_gb() {
    let g = prism::gbnf::grammar_for("sw-gb").expect("sw-gb grammar");
    assert_eq!(g, GRAMMAR_SW_GB);
    assert!(g.starts_with("root ::= ws module ws"));
}
