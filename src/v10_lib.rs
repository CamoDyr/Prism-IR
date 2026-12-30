//! Library loading for v1.0 `(use ...)` imports.

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use crate::diagnostics::Diagnostic;
use crate::v10::ast::VModule;
use crate::v10::check::FuncSig;
use crate::v10::profile::Profile;

fn lib_diag(code: &str, node: &str, msg: String, hint: &str) -> Diagnostic {
    Diagnostic::new(code, node, 1, 1, msg, hint)
}

fn valid_lib_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        && !name.contains("..")
}

struct LoadedLib {
    funcs: HashMap<String, FuncSig>,
    exports: Vec<String>,
}

pub fn load_imports(
    profile: Profile,
    module: &VModule,
    lib_dir: Option<&Path>,
    diags: &mut Vec<Diagnostic>,
) -> HashMap<String, FuncSig> {
    let mut imports = HashMap::new();
    if module.uses.is_empty() {
        return imports;
    }
    let mut cache: HashMap<String, Option<LoadedLib>> = HashMap::new();
    for use_decl in &module.uses {
        let lib = &use_decl.lib;
        if !valid_lib_name(lib) {
            diags.push(lib_diag(
                "E_IMPORT",
                lib,
                format!("Invalid library name '{}'", lib),
                "Use a simple identifier name without path separators.",
            ));
            continue;
        }
        if !cache.contains_key(lib) {
            let mut loaded = None;
            if let Some(dir) = lib_dir {
                let path = dir.join(format!("{}.prism", lib));
                match fs::read_to_string(&path) {
                    Ok(src) => {
                        let lexed = crate::v10::lex::lex(&src);
                        let (lib_mod, mut perrs) = if lexed.errors.is_empty() {
                            crate::v10::parse::parse(&lexed.tokens, Profile::V10)
                        } else {
                            (VModule::empty(), lexed.errors)
                        };
                        if !perrs.is_empty() {
                            let first = perrs.remove(0);
                            diags.push(lib_diag(
                                "E_IMPORT",
                                lib,
                                format!("Library '{}' has parse errors: {}", lib, first.message),
                                "Fix the library module before importing it.",
                            ));
                        } else if lib_mod.lib.as_ref().map(|l| l.name.as_str())
                            != Some(lib.as_str())
                        {
                            diags.push(lib_diag(
                                "E_IMPORT",
                                lib,
                                format!("Library '{}' does not declare (lib {} ...)", lib, lib),
                                "Add the matching (lib <name> (export ...)) declaration.",
                            ));
                        } else {
                            let mut funcs = HashMap::new();
                            for f in &lib_mod.functions {
                                funcs.insert(
                                    f.name.clone(),
                                    FuncSig {
                                        name: f.name.clone(),
                                        params: f.params.iter().map(|p| p.ty.clone()).collect(),
                                        ret: f.ret.clone(),
                                        cap: f.cap.clone().unwrap_or_else(|| "none".into()),
                                        is_imported: true,
                                        line: f.line,
                                        col: f.col,
                                    },
                                );
                            }
                            let exports = lib_mod
                                .lib
                                .as_ref()
                                .map(|l| l.exports.clone())
                                .unwrap_or_default();
                            loaded = Some(LoadedLib { funcs, exports });
                        }
                    }
                    Err(_) => {
                        diags.push(lib_diag(
                            "E_LIB_IO",
                            lib,
                            format!("Library '{}' could not be read from --lib-dir", lib),
                            "Pass an existing --lib-dir containing <name>.prism.",
                        ));
                    }
                }
            } else {
                diags.push(lib_diag(
                    "E_LIB_IO",
                    lib,
                    "Using (use ...) requires --lib-dir".into(),
                    "Pass --lib-dir <dir> for imported libraries.",
                ));
            }
            cache.insert(lib.clone(), loaded);
        }
        let Some(loaded) = cache.get(lib).and_then(|x| x.as_ref()) else {
            continue;
        };
        for item in &use_decl.items {
            if !loaded.exports.iter().any(|e| e == &item.name) {
                diags.push(Diagnostic::new(
                    "E_IMPORT",
                    &item.name,
                    item.line,
                    item.col,
                    format!("Library '{}' does not export '{}'", lib, item.name),
                    "Import only functions listed in the library export clause.",
                ));
                continue;
            }
            let Some(sig) = loaded.funcs.get(&item.name) else {
                diags.push(Diagnostic::new(
                    "E_IMPORT",
                    &item.name,
                    item.line,
                    item.col,
                    format!("Library '{}' defines no function '{}'", lib, item.name),
                    "Import only exported library functions.",
                ));
                continue;
            };
            if imports.contains_key(&item.alias) {
                diags.push(Diagnostic::new(
                    "E_IMPORT",
                    &item.alias,
                    item.line,
                    item.col,
                    format!("Duplicate import alias '{}'", item.alias),
                    "Use unique aliases for imported functions.",
                ));
                continue;
            }
            let mut s = sig.clone();
            s.is_imported = true;
            s.name = item.alias.clone();
            imports.insert(item.alias.clone(), s);
        }
    }
    let _ = profile;
    imports
}
