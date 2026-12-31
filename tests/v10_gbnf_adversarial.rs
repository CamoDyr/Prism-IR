use std::collections::{BTreeSet, HashMap, HashSet};

use prism::v10::gbnf::{GRAMMAR_SW_GB, GRAMMAR_V10};

#[test]
fn sw_gb_grammar_is_strict_and_comment_free() {
    for g in [GRAMMAR_SW_GB, GRAMMAR_V10, prism::gbnf::grammar()] {
        assert!(!g.contains("comment ::="));
        assert!(!g.contains("| comment"));
        assert!(g.lines().any(|l| l == "ws ::= [ \\t\\r\\n]*"));
        assert!(g.lines().any(|l| l == "ws1 ::= [ \\t\\r\\n]+"));
        assert!(g.contains("string ::="));
    }
    assert!(GRAMMAR_SW_GB.contains("use-decl ::= \"(\" ws \"use\" ws1 string"));
    assert!(!GRAMMAR_SW_GB.contains("str\" | \"bytes"));
}

#[test]
fn grammar_lookup_returns_nonempty_sw_gb() {
    let g = prism::gbnf::grammar_for("sw-gb").expect("sw-gb grammar");
    assert_eq!(g, GRAMMAR_SW_GB);
    assert!(g.starts_with("root ::= ws module ws"));
}

// --- Self-contained GBNF recognizer (no external crates) -------------------
// It parses the emitted grammar rules and computes the set of reachable end
// positions for every rule/input position, so ambiguity is preserved (all
// alternatives are explored, not just a greedy parse).

#[derive(Clone, Debug)]
enum Expr {
    Lit(Vec<u8>),
    Class(CharClass),
    Ref(String),
    Seq(Vec<Expr>),
    Alt(Vec<Expr>),
    Star(Box<Expr>),
    Plus(Box<Expr>),
    Opt(Box<Expr>),
}

#[derive(Clone, Debug)]
struct CharClass {
    negated: bool,
    ranges: Vec<(u8, u8)>,
}

impl CharClass {
    fn matches(&self, b: u8) -> bool {
        let inside = self.ranges.iter().any(|&(lo, hi)| b >= lo && b <= hi);
        inside != self.negated
    }
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
}

impl<'a> Parser<'a> {
    fn skip_ws(&mut self) {
        while self.i < self.s.len() && self.s[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    fn parse_alt(&mut self) -> Expr {
        let mut alts = vec![self.parse_seq()];
        loop {
            self.skip_ws();
            if self.peek() == Some(b'|') {
                self.i += 1;
                alts.push(self.parse_seq());
            } else {
                break;
            }
        }
        if alts.len() == 1 {
            alts.pop().unwrap()
        } else {
            Expr::Alt(alts)
        }
    }

    fn parse_seq(&mut self) -> Expr {
        let mut items = Vec::new();
        loop {
            self.skip_ws();
            match self.peek() {
                None | Some(b'|') | Some(b')') => break,
                _ => items.push(self.parse_postfix()),
            }
        }
        match items.len() {
            0 => Expr::Seq(Vec::new()),
            1 => items.pop().unwrap(),
            _ => Expr::Seq(items),
        }
    }

    fn parse_postfix(&mut self) -> Expr {
        let mut e = self.parse_atom();
        loop {
            match self.peek() {
                Some(b'?') => {
                    self.i += 1;
                    e = Expr::Opt(Box::new(e));
                }
                Some(b'*') => {
                    self.i += 1;
                    e = Expr::Star(Box::new(e));
                }
                Some(b'+') => {
                    self.i += 1;
                    e = Expr::Plus(Box::new(e));
                }
                _ => break,
            }
        }
        e
    }

    fn parse_atom(&mut self) -> Expr {
        self.skip_ws();
        match self.peek().expect("unexpected end of GBNF") {
            b'(' => {
                self.i += 1;
                let e = self.parse_alt();
                self.skip_ws();
                assert_eq!(self.peek(), Some(b')'), "unclosed group in GBNF");
                self.i += 1;
                e
            }
            b'"' => Expr::Lit(self.parse_string()),
            b'[' => Expr::Class(self.parse_class()),
            b if b.is_ascii_alphabetic() || b == b'_' => {
                let start = self.i;
                while let Some(c) = self.peek() {
                    if c.is_ascii_alphanumeric() || c == b'_' || c == b'-' {
                        self.i += 1;
                    } else {
                        break;
                    }
                }
                let name = std::str::from_utf8(&self.s[start..self.i])
                    .unwrap()
                    .to_string();
                Expr::Ref(name)
            }
            other => panic!("unexpected byte {:?} in GBNF", other as char),
        }
    }

    fn parse_escape(&mut self) -> u8 {
        let c = self.peek().expect("escape at EOF");
        self.i += 1;
        match c {
            b'n' => b'\n',
            b'r' => b'\r',
            b't' => b'\t',
            b'\\' => b'\\',
            b'"' => b'"',
            b'x' => self.parse_hex2(),
            other => other,
        }
    }

    fn parse_hex2(&mut self) -> u8 {
        let h = std::str::from_utf8(&self.s[self.i..self.i + 2]).expect("hex escape");
        self.i += 2;
        u8::from_str_radix(h, 16).expect("hex escape digits")
    }

    fn parse_string(&mut self) -> Vec<u8> {
        assert_eq!(self.peek(), Some(b'"'));
        self.i += 1;
        let mut out = Vec::new();
        loop {
            let c = self.peek().expect("unterminated GBNF string");
            self.i += 1;
            match c {
                b'"' => break,
                b'\\' => out.push(self.parse_escape()),
                _ => out.push(c),
            }
        }
        out
    }

    fn parse_class(&mut self) -> CharClass {
        assert_eq!(self.peek(), Some(b'['));
        self.i += 1;
        let negated = if self.peek() == Some(b'^') {
            self.i += 1;
            true
        } else {
            false
        };
        let mut ranges = Vec::new();
        loop {
            match self.peek() {
                Some(b']') => {
                    self.i += 1;
                    break;
                }
                None => panic!("unterminated GBNF char class"),
                _ => {}
            }
            let start = self.parse_class_byte();
            if self.peek() == Some(b'-') && self.s.get(self.i + 1).copied() != Some(b']') {
                self.i += 1;
                let end = self.parse_class_byte();
                ranges.push((start, end));
            } else {
                ranges.push((start, start));
            }
        }
        CharClass { negated, ranges }
    }

    fn parse_class_byte(&mut self) -> u8 {
        let c = self.peek().expect("char class at EOF");
        self.i += 1;
        if c == b'\\' {
            self.parse_escape()
        } else {
            c
        }
    }
}

#[derive(Clone)]
struct Grammar {
    rules: HashMap<String, Expr>,
}

impl Grammar {
    fn parse(text: &str) -> Self {
        let mut rules = HashMap::new();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let (name, rhs) = line
                .split_once("::=")
                .unwrap_or_else(|| panic!("bad GBNF rule line: {line}"));
            let mut p = Parser {
                s: rhs.as_bytes(),
                i: 0,
            };
            let e = p.parse_alt();
            p.skip_ws();
            assert_eq!(p.i, rhs.len(), "trailing garbage in rule {name}");
            assert!(
                rules.insert(name.trim().to_string(), e).is_none(),
                "duplicate rule {name}"
            );
        }
        Grammar { rules }
    }
}

struct Matcher<'a> {
    grammar: &'a Grammar,
    input: &'a [u8],
    memo: HashMap<(String, usize), BTreeSet<usize>>,
    active: HashSet<(String, usize)>,
}

impl<'a> Matcher<'a> {
    fn new(grammar: &'a Grammar, input: &'a [u8]) -> Self {
        Matcher {
            grammar,
            input,
            memo: HashMap::new(),
            active: HashSet::new(),
        }
    }

    fn accepts(&mut self, rule: &str) -> bool {
        self.rule(rule, 0).contains(&self.input.len())
    }

    fn rule(&mut self, name: &str, pos: usize) -> BTreeSet<usize> {
        let key = (name.to_string(), pos);
        if let Some(v) = self.memo.get(&key) {
            return v.clone();
        }
        if !self.active.insert(key.clone()) {
            return BTreeSet::new();
        }
        let expr = self
            .grammar
            .rules
            .get(name)
            .unwrap_or_else(|| panic!("undefined rule {name}"))
            .clone();
        let out = self.expr(&expr, pos);
        self.active.remove(&key);
        self.memo.insert(key, out.clone());
        out
    }

    fn expr(&mut self, e: &Expr, pos: usize) -> BTreeSet<usize> {
        let mut out = BTreeSet::new();
        match e {
            Expr::Lit(lit) => {
                if self.input[pos..].starts_with(lit) {
                    out.insert(pos + lit.len());
                }
            }
            Expr::Class(cc) => {
                if let Some(&b) = self.input.get(pos) {
                    if cc.matches(b) {
                        out.insert(pos + 1);
                    }
                }
            }
            Expr::Ref(name) => return self.rule(name, pos),
            Expr::Seq(items) => {
                let mut cur = BTreeSet::new();
                cur.insert(pos);
                for item in items {
                    let mut next = BTreeSet::new();
                    for p in &cur {
                        next.extend(self.expr(item, *p));
                    }
                    cur = next;
                    if cur.is_empty() {
                        break;
                    }
                }
                return cur;
            }
            Expr::Alt(alts) => {
                for a in alts {
                    out.extend(self.expr(a, pos));
                }
            }
            Expr::Star(inner) => {
                let mut seen = BTreeSet::new();
                let mut frontier = BTreeSet::new();
                seen.insert(pos);
                frontier.insert(pos);
                while !frontier.is_empty() {
                    let mut next = BTreeSet::new();
                    for p in &frontier {
                        for q in self.expr(inner, *p) {
                            if seen.insert(q) {
                                next.insert(q);
                            }
                        }
                    }
                    frontier = next;
                }
                return seen;
            }
            Expr::Plus(inner) => {
                let mut seen = BTreeSet::new();
                let mut frontier = BTreeSet::new();
                for q in self.expr(inner, pos) {
                    if seen.insert(q) {
                        frontier.insert(q);
                    }
                }
                while !frontier.is_empty() {
                    let mut next = BTreeSet::new();
                    for p in &frontier {
                        for q in self.expr(inner, *p) {
                            if seen.insert(q) {
                                next.insert(q);
                            }
                        }
                    }
                    frontier = next;
                }
                return seen;
            }
            Expr::Opt(inner) => {
                out.insert(pos);
                out.extend(self.expr(inner, pos));
            }
        }
        out
    }
}

fn accepts(grammar_text: &str, input: &str) -> bool {
    let grammar = Grammar::parse(grammar_text);
    let mut m = Matcher::new(&grammar, input.as_bytes());
    m.accepts("root")
}

fn with_legacy_comment_rule(g: &str) -> String {
    g.replace(
        "ws ::= [ \\t\\r\\n]*",
        "comment ::= \";\" [^\\r\\n]*\nws ::= ([ \\t\\r\\n] | comment)*",
    )
    .replace("ws1 ::= [ \\t\\r\\n]+", "ws1 ::= ([ \\t\\r\\n] | comment)+")
}

const VALID_MODULE: &str = r#"(fn id ((x i64)) -> i64
  (cap none)
  (pre true)
  (post true)
  (example (x 1) => 1)
  (example (x 2) => 2)
  x)
"#;

// `)` is hidden in a `;` comment. The Prism lexer strips the comment to EOL,
// leaving the function without a closing paren (E_PAREN), but the old GBNF
// could treat that `)` as the function's structural closing paren.
const HIDDEN_CLOSE_MODULE: &str = r#"(fn id ((x i64)) -> i64
  (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2)
  x ; )
"#;

const MISSING_CLOSE_MODULE: &str = r#"(fn id ((x i64)) -> i64
  (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2)
  x
"#;

const EXTRA_CLOSE_MODULE: &str = r#"(fn id ((x i64)) -> i64
  (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2)
  x))
"#;

const COMMENTED_VALID_MODULE: &str = r#"; leading comment
(fn id ((x i64)) -> i64
  (cap none) (pre true) (post true)
  (example (x 1) => 1) (example (x 2) => 2)
  x)
; trailing comment
"#;

#[test]
fn strict_grammars_reject_comment_hidden_closing_paren_and_unbalanced_input() {
    for g in [GRAMMAR_SW_GB, GRAMMAR_V10] {
        assert!(
            accepts(g, VALID_MODULE),
            "valid comment-free module must be accepted"
        );

        // The recognizer must see the ambiguity in the legacy grammar ...
        let legacy = with_legacy_comment_rule(g);
        assert!(
            accepts(&legacy, HIDDEN_CLOSE_MODULE),
            "legacy grammar should have accepted a comment-hidden closing paren"
        );
        // ... and the strict grammar must reject it.
        assert!(
            !accepts(g, HIDDEN_CLOSE_MODULE),
            "strict grammar must reject `; )` closing a function"
        );
        assert!(
            !accepts(g, COMMENTED_VALID_MODULE),
            "strict grammar must be comment-free"
        );
        assert!(!accepts(g, MISSING_CLOSE_MODULE));
        assert!(!accepts(g, EXTRA_CLOSE_MODULE));

        // Unbalanced parens inside an expression.
        let missing_inner = VALID_MODULE.replace("(pre true)", "(pre (and true true)");
        assert!(accepts(g, VALID_MODULE));
        assert!(!accepts(g, &missing_inner));
        let extra_inner = VALID_MODULE.replace("(pre true)", "(pre (and true true)))");
        assert!(!accepts(g, &extra_inner));
    }
}

#[test]
fn strict_v09_grammar_rejects_comment_hidden_closing_paren() {
    let g = prism::gbnf::grammar();
    assert!(accepts(g, VALID_MODULE));
    assert!(!accepts(g, HIDDEN_CLOSE_MODULE));
    assert!(!accepts(g, COMMENTED_VALID_MODULE));
    assert!(!accepts(g, MISSING_CLOSE_MODULE));
    assert!(!accepts(g, EXTRA_CLOSE_MODULE));
    let legacy = with_legacy_comment_rule(g);
    assert!(accepts(&legacy, HIDDEN_CLOSE_MODULE));
}
