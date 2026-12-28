//! Recursive safe loader for LEL libraries and their imports.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use crate::ast::{ImportBinding, Module};
use crate::diagnostics::{DiagMode, Diagnostic};
use crate::lel::{validate_lib_decl, LoadedLib};
use crate::lexer;
use crate::lib_index::LibIndex;
use crate::parser;
use crate::sha256;

use super::lel_path::{io_diag, read_lib_source, resolve_library_file, validate_lib_name};

pub(crate) enum LoadState {
    Loading,
    Loaded(usize),
}

pub(crate) struct Loader {
    pub(crate) dir: Option<PathBuf>,
    pub(crate) libs: Vec<LoadedLib>,
    states: HashMap<String, LoadState>,
    stack: Vec<String>,
    pub(crate) diags: Vec<Diagnostic>,
    pub(crate) index: LibIndex,
    mode: DiagMode,
}

impl Loader {
    pub(crate) fn new(dir: Option<PathBuf>, mode: DiagMode) -> Self {
        let index = LibIndex::build(dir.as_deref());
        Loader {
            dir,
            libs: Vec::new(),
            states: HashMap::new(),
            stack: Vec::new(),
            diags: Vec::new(),
            index,
            mode,
        }
    }

    fn load(&mut self, name: &str, line: usize, col: usize, node: &str) -> Option<usize> {
        if let Err(msg) = validate_lib_name(name) {
            self.diags.push(Diagnostic::new(
                "E_IMPORT",
                node,
                line,
                col,
                msg,
                "Use (use \"math\" ...) with a simple library name.",
            ));
            return None;
        }
        match self.states.get(name) {
            Some(LoadState::Loading) => {
                let pos = self.stack.iter().position(|s| s == name).unwrap_or(0);
                let mut path: Vec<String> = self.stack[pos..].to_vec();
                path.push(name.to_string());
                self.diags.push(Diagnostic::new(
                    "E_CALL_CYCLE",
                    node,
                    line,
                    col,
                    format!(
                        "Cross-module library cycle is forbidden: {}",
                        path.join(" -> ")
                    ),
                    "Remove the cyclic (use ...) imports; library call graphs must be acyclic.",
                ));
                return None;
            }
            Some(LoadState::Loaded(idx)) => return Some(*idx),
            None => {}
        }
        let dir = match &self.dir {
            Some(d) => d.clone(),
            None => {
                self.diags.push(io_diag(
                    node,
                    format!("--lib-dir is required to resolve library '{}'", name),
                    "Pass --lib-dir <dir> to prism check/build.",
                ));
                return None;
            }
        };
        let path = match resolve_library_file(&dir, name, line, col, node) {
            Ok(p) => p,
            Err(d) => {
                self.diags.push(d);
                return None;
            }
        };
        let src = match read_lib_source(&path, line, col, node) {
            Ok(s) => s,
            Err(d) => {
                self.diags.push(d);
                return None;
            }
        };
        let source_sha256 = sha256::sha256_hex(src.as_bytes());
        let lexed = lexer::lex(&src);
        if !lexed.errors.is_empty() {
            self.diags.extend(lexed.errors);
            return None;
        }
        let (mut module, mut perrs) = parser::parse(&lexed.tokens);
        if !perrs.is_empty() {
            self.diags.append(&mut perrs);
            return None;
        }
        let declared = match &module.lib {
            Some(d) => d.name.clone(),
            None => {
                self.diags.push(Diagnostic::new(
                    "E_IMPORT",
                    node,
                    line,
                    col,
                    format!("Library file '{}.prism' has no (lib ...) declaration", name),
                    "Add (lib <name> (export ...)) at the top of the library file.",
                ));
                return None;
            }
        };
        if declared != name {
            self.diags.push(Diagnostic::new(
                "E_IMPORT",
                node,
                line,
                col,
                format!(
                    "Library file '{}.prism' declares (lib {}) but was imported as '{}'",
                    name, declared, name
                ),
                "Make the library name match its filename stem and the (use ...) string.",
            ));
            return None;
        }
        validate_lib_decl(&module, &mut self.diags);
        self.states.insert(name.to_string(), LoadState::Loading);
        self.stack.push(name.to_string());
        let mut sub = Vec::new();
        self.resolve_uses(&mut module, &mut sub);
        self.diags.append(&mut sub);
        self.stack.pop();
        let idx = self.libs.len();
        self.libs.push(LoadedLib {
            name: name.to_string(),
            file_name: format!("{}.prism", name),
            source_sha256,
            module,
        });
        self.states.insert(name.to_string(), LoadState::Loaded(idx));
        Some(idx)
    }

    pub(crate) fn resolve_uses(&mut self, module: &mut Module, diags: &mut Vec<Diagnostic>) {
        let local_names: HashSet<String> =
            module.functions.iter().map(|f| f.name.clone()).collect();
        let mut aliases: HashSet<String> = HashSet::new();
        let mut bindings = Vec::new();
        for u in module.uses.clone() {
            if let Err(msg) = validate_lib_name(&u.lib) {
                diags.push(Diagnostic::new(
                    "E_IMPORT",
                    &u.node,
                    u.line,
                    u.col,
                    msg,
                    "Use a simple library name such as \"math\"; traversal is forbidden.",
                ));
                continue;
            }
            let idx = match self.load(&u.lib, u.line, u.col, &u.node) {
                Some(i) => i,
                None => continue,
            };
            let exports: HashSet<String> = self.libs[idx]
                .module
                .lib
                .as_ref()
                .map(|d| d.exports.iter().cloned().collect())
                .unwrap_or_default();
            let fnames: HashSet<String> = self.libs[idx]
                .module
                .functions
                .iter()
                .map(|f| f.name.clone())
                .collect();
            for item in &u.items {
                if !fnames.contains(&item.name) {
                    let hint = self
                        .index
                        .import_hint(&u.lib, &item.name, self.mode)
                        .unwrap_or_else(|| {
                            "Check the function name in the library or run prism catalog --lib-dir."
                                .to_string()
                        });
                    diags.push(Diagnostic::new(
                        "E_IMPORT",
                        &item.name,
                        item.line,
                        item.col,
                        format!(
                            "Function '{}' is not defined in library '{}'",
                            item.name, u.lib
                        ),
                        hint,
                    ));
                    continue;
                }
                if !exports.contains(&item.name) {
                    let hint = self
                        .index
                        .not_exported_hint(&u.lib, &item.name, self.mode)
                        .unwrap_or_else(|| {
                            "Only functions listed in (lib ... (export ...)) can be imported."
                                .to_string()
                        });
                    diags.push(Diagnostic::new(
                        "E_IMPORT",
                        &item.name,
                        item.line,
                        item.col,
                        format!(
                            "Function '{}' is not exported by library '{}'",
                            item.name, u.lib
                        ),
                        hint,
                    ));
                    continue;
                }
                if !aliases.insert(item.alias.clone()) {
                    diags.push(Diagnostic::new(
                        "E_IMPORT",
                        &item.alias,
                        item.line,
                        item.col,
                        format!("Duplicate import alias '{}'", item.alias),
                        "Use a unique alias for every imported function.",
                    ));
                    continue;
                }
                if local_names.contains(&item.alias) {
                    diags.push(Diagnostic::new(
                        "E_IMPORT",
                        &item.alias,
                        item.line,
                        item.col,
                        format!(
                            "Import alias '{}' conflicts with a local function",
                            item.alias
                        ),
                        "Choose an alias that does not match any (fn ...) in this module.",
                    ));
                    continue;
                }
                bindings.push(ImportBinding {
                    alias: item.alias.clone(),
                    lib: u.lib.clone(),
                    name: item.name.clone(),
                });
            }
        }
        module.imports = bindings;
    }
}
