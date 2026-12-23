//! Build manifest generation with schema 1.1 and library SHA-256 hashes.

use crate::ast::Module;
use crate::diagnostics::json_escape;
use crate::lel::LoadedLib;
use crate::sha256;

fn function_entries(module: &Module, fns: &mut Vec<String>) -> usize {
    let mut tests = 0usize;
    for f in &module.functions {
        let params: Vec<String> = f
            .params
            .iter()
            .map(|p| format!("\"{}:{}\"", json_escape(&p.name), p.ty.as_str()))
            .collect();
        let capability = f.caps.first().map(|c| c.name.as_str()).unwrap_or("none");
        tests += f.examples.len();
        fns.push(format!(
            "{{\"name\":\"{}\",\"params\":[{}],\"return_type\":\"{}\",\"capability\":\"{}\",\"pre_count\":{},\"post_count\":{},\"example_count\":{}}}",
            json_escape(&f.name),
            params.join(","),
            f.ret.as_str(),
            json_escape(capability),
            f.pres.len(),
            f.posts.len(),
            f.examples.len()
        ));
    }
    tests
}

pub fn build_manifest(source: &str, rust: &str, module: &Module, libs: &[LoadedLib]) -> String {
    let source_sha256 = sha256::sha256_hex(source.as_bytes());
    let rust_sha256 = sha256::sha256_hex(rust.as_bytes());
    let mut fns = Vec::new();
    let mut test_count = function_entries(module, &mut fns);
    let mut libs_sorted: Vec<&LoadedLib> = libs.iter().collect();
    libs_sorted.sort_by(|a, b| a.name.cmp(&b.name));
    let mut lib_entries = Vec::new();
    for l in libs_sorted {
        test_count += function_entries(&l.module, &mut Vec::new());
        lib_entries.push(format!(
            "{{\"name\":\"{}\",\"file\":\"{}\",\"sha256\":\"{}\"}}",
            json_escape(&l.name),
            json_escape(&l.file_name),
            l.source_sha256
        ));
    }
    format!(
        "{{\"schema_version\":\"1.1\",\"compiler_version\":\"{}\",\"source_sha256\":\"{}\",\"rust_sha256\":\"{}\",\"libraries\":[{}],\"functions\":[{}],\"test_count\":{}}}",
        crate::COMPILER_VERSION,
        source_sha256,
        rust_sha256,
        lib_entries.join(","),
        fns.join(","),
        test_count
    )
}
