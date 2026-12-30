//! Call-graph recursion detection for v1.0.

use crate::v10::ast::VFunc;
use crate::v10::check::Checker;

impl Checker {
    pub(crate) fn check_cycles(&mut self, funcs: &[VFunc]) {
        for f in funcs {
            if let Some(hit) = self.reaches(&f.name, &f.name, &mut Vec::new()) {
                if hit {
                    self.diag(
                        "E_RECURSION",
                        &f.name,
                        f.line,
                        f.col,
                        format!(
                            "Recursive or mutually recursive call involving '{}'",
                            f.name
                        ),
                        "Remove call cycles; recursion is forbidden.",
                    );
                }
            }
        }
    }

    fn reaches(&self, start: &str, cur: &str, stack: &mut Vec<String>) -> Option<bool> {
        if stack.iter().any(|x| x == cur) {
            return Some(false);
        }
        stack.push(cur.to_string());
        if let Some(nexts) = self.edges.get(cur) {
            for n in nexts {
                if n == start {
                    stack.pop();
                    return Some(true);
                }
                if self.reaches(start, n, stack) == Some(true) {
                    stack.pop();
                    return Some(true);
                }
            }
        }
        stack.pop();
        None
    }
}
