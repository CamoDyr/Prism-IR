//! Output/input alias validation for protected writes.

use std::path::{Path, PathBuf};

use super::backup_path::SafeTarget;
use super::{canonical_candidate, normalize_lexical, protected_diag, same_file, same_path};
use crate::diagnostics::Diagnostic;

pub(super) fn validate_no_alias(
    targets: &[SafeTarget],
    reserved: &[PathBuf],
    cwd: &Path,
) -> Result<(), Diagnostic> {
    for (i, target) in targets.iter().enumerate() {
        for other in targets.iter().skip(i + 1) {
            if same_path(&target.canonical, &other.canonical)
                || same_file(&target.lexical, &other.lexical)
            {
                return Err(protected_diag(
                    &other.lexical,
                    format!(
                        "Output path '{}' duplicates another output path",
                        other.lexical.display()
                    ),
                ));
            }
        }
        for input in reserved {
            let abs = if input.is_absolute() {
                normalize_lexical(input)
            } else {
                normalize_lexical(&cwd.join(input))
            };
            let canon = canonical_candidate(&abs).unwrap_or_else(|_| abs.clone());
            if same_path(&target.canonical, &canon)
                || same_path(&target.lexical, &abs)
                || same_file(&target.lexical, &abs)
            {
                return Err(protected_diag(
                    &target.lexical,
                    format!(
                        "Refusing output path '{}' because it aliases input '{}'",
                        target.lexical.display(),
                        input.display()
                    ),
                ));
            }
        }
    }
    Ok(())
}
