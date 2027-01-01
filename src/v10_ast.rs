//! AST and type model for Prism-IR v1.0 profiles (v10 and sw-gb).

use crate::ast::BinOp;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ty {
    U8,
    U16,
    U32,
    U64,
    I32,
    I64,
    F64,
    Bool,
    Str,
    Bytes { cap: usize, explicit: bool },
    Arr(Box<Ty>, usize),
    Never,
}

impl Ty {
    pub fn from_scalar_name(name: &str) -> Option<Ty> {
        match name {
            "u8" => Some(Ty::U8),
            "u16" => Some(Ty::U16),
            "u32" => Some(Ty::U32),
            "u64" => Some(Ty::U64),
            "i32" => Some(Ty::I32),
            "i64" => Some(Ty::I64),
            "f64" => Some(Ty::F64),
            "bool" => Some(Ty::Bool),
            "str" => Some(Ty::Str),
            _ => None,
        }
    }

    pub fn label(&self) -> String {
        match self {
            Ty::U8 => "u8".into(),
            Ty::U16 => "u16".into(),
            Ty::U32 => "u32".into(),
            Ty::U64 => "u64".into(),
            Ty::I32 => "i32".into(),
            Ty::I64 => "i64".into(),
            Ty::F64 => "f64".into(),
            Ty::Bool => "bool".into(),
            Ty::Str => "str".into(),
            Ty::Bytes { cap, explicit } => {
                if *explicit {
                    format!("(bytes {})", cap)
                } else {
                    "bytes".into()
                }
            }
            Ty::Arr(elem, n) => format!("(arr {} {})", elem.label(), n),
            Ty::Never => "never".into(),
        }
    }

    pub fn is_scalar(&self) -> bool {
        matches!(
            self,
            Ty::U8 | Ty::U16 | Ty::U32 | Ty::U64 | Ty::I32 | Ty::I64 | Ty::F64 | Ty::Bool
        )
    }

    pub fn is_numeric(&self) -> bool {
        self.is_scalar() && !matches!(self, Ty::Bool)
    }

    pub fn is_int(&self) -> bool {
        matches!(
            self,
            Ty::U8 | Ty::U16 | Ty::U32 | Ty::U64 | Ty::I32 | Ty::I64
        )
    }

    pub fn bytes_cap(&self) -> Option<usize> {
        match self {
            Ty::Bytes { cap, .. } => Some(*cap),
            _ => None,
        }
    }

    pub fn size_bytes(&self) -> usize {
        match self {
            Ty::U8 | Ty::Bool => 1,
            Ty::U16 => 2,
            Ty::U32 | Ty::I32 => 4,
            Ty::U64 | Ty::I64 | Ty::F64 => 8,
            Ty::Str => 24,
            Ty::Bytes { cap, .. } => cap.saturating_add(8),
            Ty::Arr(elem, n) => elem.size_bytes().saturating_mul(*n).saturating_add(12),
            Ty::Never => 0,
        }
    }
}

#[derive(Clone, Debug)]
pub enum VLit {
    Number(String),
    Str(String),
    Bytes(Vec<u8>),
    Bool(bool),
}

#[derive(Clone, Debug)]
pub struct VExpr {
    pub kind: VExprKind,
    pub line: usize,
    pub col: usize,
    pub node: String,
    pub ty: Option<Ty>,
    pub taint: bool,
    pub escape: bool,
}

impl VExpr {
    pub fn new(kind: VExprKind, line: usize, col: usize, node: String) -> Self {
        Self {
            kind,
            line,
            col,
            node,
            ty: None,
            taint: false,
            escape: false,
        }
    }
    pub fn ty_label(&self) -> String {
        self.ty
            .as_ref()
            .map(|t| t.label())
            .unwrap_or_else(|| "?".into())
    }
}

#[derive(Clone, Debug)]
pub struct VLet {
    pub name: String,
    pub ty: Ty,
    pub init: VExpr,
    pub line: usize,
    pub col: usize,
}

#[derive(Clone, Debug)]
pub struct VParam {
    pub name: String,
    pub ty: Ty,
    pub line: usize,
    pub col: usize,
}

#[derive(Clone, Debug)]
pub struct VContract {
    pub expr: VExpr,
    pub line: usize,
    pub col: usize,
}

#[derive(Clone, Debug)]
pub struct VExample {
    pub args: Vec<(String, VExpr)>,
    pub expected: VExpr,
    pub line: usize,
    pub col: usize,
}

#[derive(Clone, Debug)]
pub struct VUseItem {
    pub name: String,
    pub alias: String,
    pub line: usize,
    pub col: usize,
}

#[derive(Clone, Debug)]
pub struct VUse {
    pub lib: String,
    pub items: Vec<VUseItem>,
    pub line: usize,
    pub col: usize,
}

#[derive(Clone, Debug)]
pub struct VLib {
    pub name: String,
    pub exports: Vec<String>,
    pub line: usize,
    pub col: usize,
}

#[derive(Clone, Debug)]
pub struct VLibraryInfo {
    pub name: String,
    pub file_name: String,
    pub source_sha256: String,
    pub exports: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct VFunc {
    pub name: String,
    pub line: usize,
    pub col: usize,
    pub params: Vec<VParam>,
    pub ret: Ty,
    pub cap: Option<String>,
    pub cap_line: usize,
    pub cap_col: usize,
    pub pres: Vec<VContract>,
    pub posts: Vec<VContract>,
    pub examples: Vec<VExample>,
    pub body: VExpr,
}

#[derive(Clone, Debug)]
pub struct VModule {
    pub functions: Vec<VFunc>,
    pub lib: Option<VLib>,
    pub uses: Vec<VUse>,
}

impl VModule {
    pub fn empty() -> Self {
        Self {
            functions: Vec::new(),
            lib: None,
            uses: Vec::new(),
        }
    }
}

#[derive(Clone, Debug)]
pub enum VExprKind {
    Lit(VLit),
    Ident(String),
    Let(Vec<VLet>, Box<VExpr>),
    If(Box<VExpr>, Box<VExpr>, Box<VExpr>),
    Ret(Box<VExpr>),
    Bin(BinOp, Box<VExpr>, Box<VExpr>),
    Not(Box<VExpr>),
    Cast(String, Box<VExpr>),
    ReadFile(Box<VExpr>),
    WriteFile(Box<VExpr>, Box<VExpr>),
    AppendFile(Box<VExpr>, Box<VExpr>),
    FileExists(Box<VExpr>),
    Call(String, Vec<VExpr>),
    Loop(Box<VLoop>),
    BytesLen(Box<VExpr>),
    ByteAtOr(Box<VExpr>, Box<VExpr>, Box<VExpr>),
    Array(Vec<VExpr>),
    ArrayCap(usize, Vec<VExpr>),
    Len(Box<VExpr>),
    GetOr(Box<VExpr>, Box<VExpr>, Box<VExpr>),
    SetOr(Box<VExpr>, Box<VExpr>, Box<VExpr>),
    Map(String, Box<VExpr>),
    Filter(String, Box<VExpr>),
    Fold(String, Box<VExpr>, Box<VExpr>),
}

#[derive(Clone, Debug)]
pub struct VLoop {
    pub index: String,
    pub index_ty: Ty,
    pub start: VExpr,
    pub end: VExpr,
    pub acc: String,
    pub acc_ty: Ty,
    pub init: VExpr,
    pub max_steps: u32,
    pub step: VExpr,
}
