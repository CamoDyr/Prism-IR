//! File-exists checking for v1.0 expressions.

use std::collections::HashMap;

use crate::v10::ast::*;
use crate::v10::check::{Checker, VarInfo};

impl Checker {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn check_file_exists(
        &mut self,
        arg: &mut VExpr,
        scope: &mut HashMap<String, VarInfo>,
        cond_tainted: bool,
        line: usize,
        col: usize,
        node: &str,
    ) -> (Ty, bool) {
        let ty = self.check_expr(arg, Some(&Ty::Str), scope, cond_tainted);
        if ty != Ty::Str && ty != Ty::Never {
            self.diag(
                "E_TYPE",
                node,
                arg.line,
                arg.col,
                "file-exists path must be str",
                "Pass a string path.",
            );
        }
        if arg.taint {
            self.diag(
                "E_TAINT_PATH",
                node,
                arg.line,
                arg.col,
                "Tainted data may not flow into a file-exists path",
                "Use a fixed trusted path.",
            );
        }
        self.check_io_cap("fs_read", line, col, node);
        (Ty::Bool, arg.taint)
    }
}
