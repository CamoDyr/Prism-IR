//! Safe filesystem runtime helpers emitted for v0.2 capability modules.
//!
//! Only the helpers actually used by a module (or by the main module plus LEL libraries) are
//! emitted. Sandbox failures never panic: boolean forms return `false`, `file-exists` returns
//! `false`, and `read-file` returns an empty string.

use crate::ast::{Expr, ExprKind, Module};
use crate::codegen_fs_ops_runtime::{
    APPEND_FILE, ATOMIC_WRITE, FILE_EXISTS, READ_FILE, WRITE_FILE,
};
use crate::codegen_fs_runtime::{FS_LIMITS, SANDBOX_PATH, SANDBOX_ROOT};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FsUsage {
    pub read: bool,
    pub write: bool,
    pub append: bool,
    pub exists: bool,
}

impl FsUsage {
    pub fn any(self) -> bool {
        self.read || self.write || self.append || self.exists
    }

    pub fn merge(&mut self, other: FsUsage) {
        self.read |= other.read;
        self.write |= other.write;
        self.append |= other.append;
        self.exists |= other.exists;
    }
}

pub fn module_fs_usage(module: &Module) -> FsUsage {
    let mut usage = FsUsage::default();
    for f in &module.functions {
        expr_usage(&f.body, &mut usage);
    }
    usage
}

fn expr_usage(e: &Expr, u: &mut FsUsage) {
    match &e.kind {
        ExprKind::ReadFile(x) | ExprKind::FileExists(x) => {
            if matches!(e.kind, ExprKind::ReadFile(_)) {
                u.read = true;
            } else {
                u.exists = true;
            }
            expr_usage(x, u);
        }
        ExprKind::WriteFile(a, b) => {
            u.write = true;
            expr_usage(a, u);
            expr_usage(b, u);
        }
        ExprKind::AppendFile(a, b) => {
            u.append = true;
            expr_usage(a, u);
            expr_usage(b, u);
        }
        ExprKind::Let(bs, body) => {
            for b in bs {
                expr_usage(&b.init, u);
            }
            expr_usage(body, u);
        }
        ExprKind::If(c, t, el) => {
            expr_usage(c, u);
            expr_usage(t, u);
            expr_usage(el, u);
        }
        ExprKind::Ret(inner) | ExprKind::Not(inner) | ExprKind::ToF64(inner) => {
            expr_usage(inner, u);
        }
        ExprKind::Binary(_, l, r) => {
            expr_usage(l, u);
            expr_usage(r, u);
        }
        ExprKind::Call(c) => {
            for a in &c.args {
                expr_usage(a, u);
            }
        }
        ExprKind::Loop(l) => {
            expr_usage(&l.start, u);
            expr_usage(&l.end, u);
            expr_usage(&l.init, u);
            expr_usage(&l.step, u);
        }
        ExprKind::Lit(_) | ExprKind::Ident(_) => {}
    }
}

/// Build the helper block for the exact set of I/O forms used by the program.
/// Legacy generated code keeps the operation helpers private (they are only
/// called from inside the generated crate).
pub fn generate_helpers(usage: FsUsage) -> String {
    generate_helpers_with_visibility(usage, false)
}

/// Same helper block with public operation helpers, as the v1.0 Rust backend
/// has always exposed them.
pub fn generate_helpers_public(usage: FsUsage) -> String {
    generate_helpers_with_visibility(usage, true)
}

fn generate_helpers_with_visibility(usage: FsUsage, public: bool) -> String {
    if !usage.any() {
        return String::new();
    }
    let mut out = String::from("\n");
    out.push_str(FS_LIMITS);
    out.push('\n');
    out.push_str(SANDBOX_ROOT);
    out.push('\n');
    out.push_str(SANDBOX_PATH);
    if usage.write || usage.append {
        out.push('\n');
        out.push_str(ATOMIC_WRITE);
    }
    for (used, body) in [
        (usage.read, READ_FILE),
        (usage.write, WRITE_FILE),
        (usage.append, APPEND_FILE),
        (usage.exists, FILE_EXISTS),
    ] {
        if used {
            out.push('\n');
            if public {
                out.push_str(body);
            } else {
                out.push_str(&body.replacen("pub fn prism_", "fn prism_", 1));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::lex;
    use crate::parser::parse;

    fn usage_of(src: &str) -> FsUsage {
        let r = lex(src);
        let (m, d) = parse(&r.tokens);
        assert!(d.is_empty());
        module_fs_usage(&m)
    }

    fn assert_panic_free(h: &str) {
        assert!(!h.contains("unsafe"));
        assert!(!h.contains("std::process"));
        assert!(!h.contains("std::net"));
        assert!(!h.contains("#[allow(dead_code)]"));
        assert!(!h.contains(".expect("));
        assert!(!h.contains("panic!"));
    }

    #[test]
    fn detects_used_forms_and_emits_only_required_helpers() {
        let read = usage_of(
            "(fn f () -> str (cap fs_read) (pre true) (post true) (example => \"x\") (read-file \"a.txt\"))",
        );
        assert_eq!(
            read,
            FsUsage {
                read: true,
                ..FsUsage::default()
            }
        );
        let hr = generate_helpers(read);
        assert!(hr.contains("prism_read_file"));
        assert!(hr.contains("prism_sandbox_path"));
        assert!(hr.contains("prism_sandbox_root"));
        assert!(hr.contains("std::os::unix::fs::MetadataExt::nlink"));
        assert!(hr.contains("Cow::Owned"));
        assert!(!hr.contains("Box::leak"));
        assert!(!hr.contains("prism_write_file"));
        assert!(!hr.contains("prism_append_file"));
        assert!(!hr.contains("prism_file_exists"));
        assert_panic_free(&hr);

        let write = usage_of(
            "(fn f () -> bool (cap fs_write) (pre true) (post true) (example => true) (write-file \"a\" \"x\"))",
        );
        assert_eq!(
            write,
            FsUsage {
                write: true,
                ..FsUsage::default()
            }
        );
        let hw = generate_helpers(write);
        assert!(hw.contains("prism_write_file"));
        assert!(!hw.contains("prism_read_file"));
        assert!(!hw.contains("prism_append_file"));
        assert!(!hw.contains("prism_file_exists"));
        assert_panic_free(&hw);

        let append = usage_of(
            "(fn f () -> bool (cap fs_write) (pre true) (post true) (example => true) (append-file \"a\" \"x\"))",
        );
        assert!(append.append && !append.read && !append.write && !append.exists);
        let ha = generate_helpers(append);
        assert!(ha.contains("prism_append_file"));
        assert!(!ha.contains("prism_write_file"));
        assert_panic_free(&ha);

        let exists = usage_of(
            "(fn f () -> bool (cap fs_read) (pre true) (post true) (example => true) (file-exists \"a\"))",
        );
        assert!(exists.exists && !exists.read && !exists.write && !exists.append);
        let he = generate_helpers(exists);
        assert!(he.contains("prism_file_exists"));
        assert!(he.contains("std::os::unix::fs::MetadataExt::nlink"));
        assert!(!he.contains("prism_read_file"));
        assert_panic_free(&he);

        let mut all = read;
        all.merge(write);
        all.merge(append);
        all.merge(exists);
        let hall = generate_helpers(all);
        for name in [
            "prism_read_file",
            "prism_write_file",
            "prism_append_file",
            "prism_file_exists",
        ] {
            assert!(hall.contains(name), "missing {name}");
        }
        assert!(
            !hall.contains("pub fn prism_"),
            "legacy helpers stay private"
        );
        let hpub = generate_helpers_public(all);
        assert!(hpub.contains("pub fn prism_read_file"));
        assert!(hpub.contains("pub fn prism_write_file"));
        assert_panic_free(&hall);
    }

    #[test]
    fn nested_forms_count_and_pure_modules_emit_nothing() {
        let nested = usage_of(
            "(fn f ((p str)) -> str (cap fs_read) (pre true) (post true) (example (p \"a\") => \"x\") (let ((x str (read-file p))) (if (file-exists p) x \"\")))",
        );
        assert!(nested.read && nested.exists && !nested.write && !nested.append);
        let pure = usage_of("(fn g () -> i64 (cap none) (pre true) (post true) (example => 1) 1)");
        assert!(!pure.any());
        assert!(generate_helpers(pure).is_empty());
    }
}
