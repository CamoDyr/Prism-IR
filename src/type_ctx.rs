//! Shared type-checking context for function signatures, contracts and loops.

use std::collections::HashMap;

use crate::ast::Type;
use crate::calls::FnSig;
use crate::diagnostics::DiagMode;
use crate::lib_index::LibIndex;

#[derive(Clone, Copy)]
pub(crate) struct CheckCtx<'a> {
    pub cap: &'a str,
    pub ret: Type,
    pub sigs: &'a HashMap<String, FnSig>,
    pub in_contract: bool,
    pub index: Option<&'a LibIndex>,
    pub mode: DiagMode,
}
