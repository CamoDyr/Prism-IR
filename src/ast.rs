//! Core AST and type definitions for Prism-IR v0.1.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Type {
    U32,
    I64,
    F64,
    Bool,
    Str,
    Never,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    And,
    Or,
}

#[derive(Clone, Debug)]
pub enum LitKind {
    Number(String),
    Str(String),
    Bool(bool),
}

#[derive(Clone, Debug)]
pub struct Literal {
    pub kind: LitKind,
    pub text: String,
    pub line: usize,
    pub col: usize,
}

impl Literal {
    pub fn is_int_literal(&self) -> bool {
        matches!(&self.kind, LitKind::Number(raw) if !raw.contains('.'))
    }
}

#[derive(Clone, Debug)]
pub struct Binding {
    pub name: String,
    pub ty: Type,
    pub init: Expr,
    pub line: usize,
    pub col: usize,
    pub node: String,
}

#[derive(Clone, Debug)]
pub struct Expr {
    pub kind: ExprKind,
    pub line: usize,
    pub col: usize,
    pub canon: String,
    pub ty: Option<Type>,
}

impl Expr {
    /// Canonical form node without outer parentheses (for diagnostics).
    pub fn node(&self) -> String {
        let trimmed = self
            .canon
            .strip_prefix('(')
            .and_then(|s| s.strip_suffix(')'))
            .unwrap_or(&self.canon);
        crate::literals::truncate_node(trimmed)
    }
}

#[derive(Clone, Debug)]
pub struct CallExpr {
    pub name: String,
    pub args: Vec<Expr>,
}

#[derive(Clone, Debug)]
pub struct LoopExpr {
    pub index: String,
    pub index_ty: Type,
    pub start: Box<Expr>,
    pub end: Box<Expr>,
    pub acc: String,
    pub acc_ty: Type,
    pub init: Box<Expr>,
    pub max_steps: u32,
    pub max_node: String,
    pub max_line: usize,
    pub max_col: usize,
    pub step: Box<Expr>,
}

#[derive(Clone, Debug)]
pub enum ExprKind {
    Lit(Literal),
    Ident(String),
    Let(Vec<Binding>, Box<Expr>),
    If(Box<Expr>, Box<Expr>, Box<Expr>),
    Ret(Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    Not(Box<Expr>),
    ToF64(Box<Expr>),
    ReadFile(Box<Expr>),
    WriteFile(Box<Expr>, Box<Expr>),
    AppendFile(Box<Expr>, Box<Expr>),
    FileExists(Box<Expr>),
    Call(CallExpr),
    Loop(LoopExpr),
}

#[derive(Clone, Debug)]
pub struct Param {
    pub name: String,
    pub ty: Type,
    pub line: usize,
    pub col: usize,
    pub node: String,
}

#[derive(Clone, Debug)]
pub struct CapClause {
    pub name: String,
    pub line: usize,
    pub col: usize,
    pub node: String,
}

#[derive(Clone, Debug)]
pub struct Contract {
    pub expr: Expr,
    pub line: usize,
    pub col: usize,
    pub node: String,
}

#[derive(Clone, Debug)]
pub struct Example {
    pub args: Vec<(String, Literal)>,
    pub expected: Literal,
    pub line: usize,
    pub col: usize,
    pub node: String,
}

#[derive(Clone, Debug)]
pub struct Func {
    pub name: String,
    pub name_line: usize,
    pub name_col: usize,
    pub name_node: String,
    pub line: usize,
    pub col: usize,
    pub params: Vec<Param>,
    pub ret: Type,
    pub caps: Vec<CapClause>,
    pub pres: Vec<Contract>,
    pub posts: Vec<Contract>,
    pub examples: Vec<Example>,
    pub body: Expr,
}

#[derive(Clone, Debug)]
pub struct LibDecl {
    pub name: String,
    pub exports: Vec<String>,
    pub line: usize,
    pub col: usize,
    pub node: String,
}

#[derive(Clone, Debug)]
pub struct UseItem {
    pub name: String,
    pub alias: String,
    pub line: usize,
    pub col: usize,
}

#[derive(Clone, Debug)]
pub struct UseDecl {
    pub lib: String,
    pub items: Vec<UseItem>,
    pub line: usize,
    pub col: usize,
    pub node: String,
}

#[derive(Clone, Debug)]
pub struct ImportBinding {
    pub alias: String,
    pub lib: String,
    pub name: String,
}

#[derive(Clone, Debug)]
pub struct Module {
    pub functions: Vec<Func>,
    pub lib: Option<LibDecl>,
    pub uses: Vec<UseDecl>,
    pub imports: Vec<ImportBinding>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn type_helpers_and_binops() {
        assert_eq!(Type::from_keyword("bool"), Some(Type::Bool));
        assert_eq!(Type::Str.rust_type(), "std::borrow::Cow<'static, str>");
        assert!(Type::F64.is_numeric());
        assert!(!Type::Bool.is_numeric());
        assert_eq!(BinOp::from_symbol(">="), Some(BinOp::Ge));
        assert_eq!(BinOp::And.symbol(), "&&");
        assert!(BinOp::Div.is_arith());
        assert!(BinOp::Eq.is_eq());
    }
}
