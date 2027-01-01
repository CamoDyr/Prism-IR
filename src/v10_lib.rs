//! Library loading and LEL merging for v1.0 modules.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

use crate::diagnostics::Diagnostic;
use crate::v10::ast::{VFunc, VLibraryInfo, VModule, VUseItem};
use crate::v10::merge::{collect_func_refs, rewrite_func};
use crate::v10::profile::Profile;

use super::lib_util::{lib_diag, library_infos, prefix, retain_functions, valid_lib_name};

struct Loader<'a> {
    profile: Profile,
    lib_dir: Option<&'a Path>,
    diags: &'a mut Vec<Diagnostic>,
    cache: HashMap<String, Vec<VFunc>>,
    exports: HashMap<String, Vec<String>>,
    visiting: Vec<String>,
    order: Vec<String>,
    sources: HashMap<String, String>,
    type_diags: Vec<(String, Diagnostic)>,
}

impl<'a> Loader<'a> {
    fn ensure(&mut self, lib: &str) -> bool {
        if self.cache.contains_key(lib) {
            return true;
        }
        if self.visiting.iter().any(|x| x == lib) {
            self.diags.push(lib_diag(
                "E_IMPORT",
                lib,
                format!("Cyclic library import involving '{}'", lib),
                "Remove the cycle between library imports.",
            ));
            return false;
        }
        if !valid_lib_name(lib) {
            self.diags.push(lib_diag(
                "E_IMPORT",
                lib,
                format!("Invalid library name '{}'", lib),
                "Use a simple identifier without path separators.",
            ));
            return false;
        }
        let Some(dir) = self.lib_dir else {
            self.diags.push(lib_diag(
                "E_LIB_IO",
                lib,
                "Using (use ...) requires --lib-dir".into(),
                "Pass --lib-dir <dir> for imported libraries.",
            ));
            return false;
        };
        let path = dir.join(format!("{}.prism", lib));
        let src = match fs::read_to_string(&path) {
            Ok(s) => s,
            Err(_) => {
                self.diags.push(lib_diag(
                    "E_LIB_IO",
                    lib,
                    format!("Library '{}' could not be read from --lib-dir", lib),
                    "Pass an existing --lib-dir containing <name>.prism.",
                ));
                return false;
            }
        };
        self.sources
            .insert(lib.to_string(), crate::sha256::sha256_hex(src.as_bytes()));
        self.visiting.push(lib.to_string());
        let lexed = crate::v10::lex::lex(&src);
        let had_lex = !lexed.errors.is_empty();
        self.diags.extend(lexed.errors);
        let (mut module, mut parse_diags) = if had_lex {
            (VModule::empty(), Vec::new())
        } else {
            crate::v10::parse::parse(&lexed.tokens, self.profile)
        };
        if module.lib.as_ref().map(|l| l.name.as_str()) != Some(lib) {
            self.diags.extend(parse_diags);
            self.diags.push(lib_diag(
                "E_IMPORT",
                lib,
                format!("Library '{}' does not declare (lib {} ...)", lib, lib),
                "Add the matching (lib <name> (export ...)) declaration.",
            ));
            self.visiting.pop();
            return false;
        }
        let mut map: HashMap<String, String> = HashMap::new();
        let func_names: HashSet<String> = module.functions.iter().map(|f| f.name.clone()).collect();
        for f in &module.functions {
            map.insert(f.name.clone(), prefix(lib, &f.name));
        }
        if let Some(decl) = module.lib.as_ref() {
            for exp in &decl.exports {
                if !func_names.contains(exp) {
                    self.diags.push(Diagnostic::new(
                        "E_IMPORT",
                        exp,
                        decl.line,
                        decl.col,
                        format!("Library '{}' exports undefined function '{}'", lib, exp),
                        "Export only functions defined in the library.",
                    ));
                }
            }
        }
        let uses = module.uses.clone();
        let mut aliases: HashSet<String> = HashSet::new();
        for u in &uses {
            if !self.ensure(&u.lib) {
                continue;
            }
            for item in &u.items {
                self.bind_import(&mut map, &mut aliases, &func_names, &u.lib, item);
            }
        }
        for f in &mut module.functions {
            rewrite_func(f, &map, true);
        }
        if self.profile.is_sw_gb() {
            for d in parse_diags.drain(..) {
                if matches!(d.code.as_str(), "E_SW_GB_TYPE" | "E_BYTES_CAP") {
                    let owner = module
                        .functions
                        .iter()
                        .filter(|f| f.line <= d.line)
                        .max_by_key(|f| f.line)
                        .map(|f| f.name.clone());
                    if let Some(name) = owner {
                        self.type_diags.push((name, d));
                        continue;
                    }
                }
                self.diags.push(d);
            }
        } else {
            self.diags.extend(parse_diags);
        }
        let exports = module
            .lib
            .as_ref()
            .map(|l| l.exports.clone())
            .unwrap_or_default();
        self.exports.insert(lib.to_string(), exports);
        self.cache.insert(lib.to_string(), module.functions);
        self.order.push(lib.to_string());
        self.visiting.pop();
        true
    }

    fn bind_import(
        &mut self,
        map: &mut HashMap<String, String>,
        aliases: &mut HashSet<String>,
        local_names: &HashSet<String>,
        lib: &str,
        item: &VUseItem,
    ) {
        let (exported, defined) =
            super::lib_util::import_status(&self.exports, &self.cache, lib, &item.name);
        let mut err = |code: &str, node: &str, msg: String, hint: &str| {
            self.diags
                .push(Diagnostic::new(code, node, item.line, item.col, msg, hint));
        };
        if !exported || !defined {
            err(
                "E_IMPORT",
                &item.name,
                format!("Library '{}' does not export '{}'", lib, item.name),
                "Import only functions listed in the library export clause.",
            );
            return;
        }
        if local_names.contains(&item.alias) {
            err(
                "E_IMPORT",
                &item.alias,
                format!(
                    "Import alias '{}' collides with a local function",
                    item.alias
                ),
                "Use a unique alias for the imported function.",
            );
            return;
        }
        if crate::v10::names::is_reserved_alias(&item.alias) {
            err(
                "E_RESERVED_IDENT",
                &item.alias,
                format!(
                    "Reserved identifier '{}' cannot be used as an import alias",
                    item.alias
                ),
                "Choose a non-reserved alias.",
            );
            return;
        }
        if !aliases.insert(item.alias.clone()) {
            err(
                "E_IMPORT",
                &item.alias,
                format!("Duplicate import alias '{}'", item.alias),
                "Use unique aliases for imported functions.",
            );
            return;
        }
        map.insert(item.alias.clone(), prefix(lib, &item.name));
    }
}

pub fn merge_libraries(
    profile: Profile,
    mut module: VModule,
    lib_dir: Option<&Path>,
    diags: &mut Vec<Diagnostic>,
) -> (VModule, Vec<String>, Vec<VLibraryInfo>) {
    if module.uses.is_empty() {
        let origins = vec!["main".to_string(); module.functions.len()];
        return (module, origins, Vec::new());
    }
    let mut loader = Loader {
        profile,
        lib_dir,
        diags,
        cache: HashMap::new(),
        exports: HashMap::new(),
        visiting: Vec::new(),
        order: Vec::new(),
        sources: HashMap::new(),
        type_diags: Vec::new(),
    };
    let mut map: HashMap<String, String> = HashMap::new();
    let mut aliases: HashSet<String> = HashSet::new();
    let local_names: HashSet<String> = module.functions.iter().map(|f| f.name.clone()).collect();
    let uses = module.uses.clone();
    for u in &uses {
        if !loader.ensure(&u.lib) {
            continue;
        }
        for item in &u.items {
            loader.bind_import(&mut map, &mut aliases, &local_names, &u.lib, item);
        }
    }
    let main_names: Vec<String> = module.functions.iter().map(|f| f.name.clone()).collect();
    for f in &mut module.functions {
        rewrite_func(f, &map, false);
    }
    let mut all = module.functions;
    let mut origins = vec!["main".to_string(); all.len()];
    for lib in &loader.order {
        if let Some(mut funcs) = loader.cache.remove(lib) {
            origins.resize(origins.len() + funcs.len(), lib.clone());
            all.append(&mut funcs);
        }
    }
    if profile.is_sw_gb() {
        let mut keep: HashSet<String> = HashSet::new();
        let mut stack: Vec<String> = main_names;
        stack.extend(map.values().cloned());
        let mut by_name: HashMap<String, usize> = HashMap::new();
        for (i, f) in all.iter().enumerate() {
            by_name.insert(f.name.clone(), i);
        }
        while let Some(name) = stack.pop() {
            if !keep.insert(name.clone()) {
                continue;
            }
            if let Some(&idx) = by_name.get(&name) {
                let mut refs = Vec::new();
                collect_func_refs(&all[idx], &mut refs);
                for r in refs {
                    if by_name.contains_key(&r) && !keep.contains(&r) {
                        stack.push(r);
                    }
                }
            }
        }
        let (kept, kept_origins) = retain_functions(all, origins, &keep);
        all = kept;
        origins = kept_origins;
        let kept: Vec<Diagnostic> = loader
            .type_diags
            .iter()
            .filter(|(name, _)| keep.contains(name))
            .map(|(_, d)| d.clone())
            .collect();
        loader.diags.extend(kept);
    }
    let libraries = library_infos(&loader.order, &origins, &loader.sources, &loader.exports);
    module.functions = all;
    module.uses.clear();
    (module, origins, libraries)
}
