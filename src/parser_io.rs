//! Parser for v0.2 filesystem action forms.

use super::parser_expr::{parse_expr_required, Cursor};
use crate::ast::ExprKind;
use crate::diagnostics::Diagnostic;

pub(super) fn parse_io_kind(
    keyword: &str,
    cur: &mut Cursor<'_>,
) -> Option<Result<ExprKind, Diagnostic>> {
    match keyword {
        "read-file" => {
            Some(parse_expr_required(cur, "read-file").map(|arg| ExprKind::ReadFile(Box::new(arg))))
        }
        "file-exists" => Some(
            parse_expr_required(cur, "file-exists").map(|arg| ExprKind::FileExists(Box::new(arg))),
        ),
        "write-file" | "append-file" => Some((|| {
            let path = parse_expr_required(cur, keyword)?;
            let content = parse_expr_required(cur, keyword)?;
            let kind = if keyword == "write-file" {
                ExprKind::WriteFile(Box::new(path), Box::new(content))
            } else {
                ExprKind::AppendFile(Box::new(path), Box::new(content))
            };
            Ok(kind)
        })()),
        _ => None,
    }
}
