//! Build manifest generation with schema 1.1 and library SHA-256 hashes.

use crate::ast::Module;
use crate::diagnostics::json_escape;
use crate::lel::LoadedLib;
use crate::sha256;
use crate::v10::ast::{VLibraryInfo, VModule};

fn function_entries(module: &Module, fns: &mut Vec<String>) -> usize {
    let mut tests = 0usize;
    for f in &module.functions {
        let params: Vec<String> = f
            .params
            .iter()
            .map(|p| format!("\"{}:{}\"", json_escape(&p.name), p.ty.as_str()))
            .collect();
        let capability = match f.caps.as_slice() {
            [cap] => cap.name.as_str(),
            _ => "invalid",
        };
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
    build_manifest_with_target(source, rust, module, libs, "rust")
}

pub fn build_manifest_with_target(
    source: &str,
    code: &str,
    module: &Module,
    libs: &[LoadedLib],
    target: &str,
) -> String {
    let source_sha256 = sha256::sha256_hex(source.as_bytes());
    let code_sha256 = sha256::sha256_hex(code.as_bytes());
    let rust_field = if target == "python" {
        String::new()
    } else {
        format!(",\"rust_sha256\":\"{}\"", code_sha256)
    };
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
        "{{\"schema_version\":\"1.1\",\"compiler_version\":\"{}\",\"product_version\":\"{}\",\"profile\":\"v09\",\"target\":\"{}\",\"source_sha256\":\"{}\",\"code_sha256\":\"{}\"{},\"libraries\":[{}],\"functions\":[{}],\"test_count\":{}}}",
        crate::COMPILER_VERSION,
        crate::PRODUCT_VERSION,
        target,
        source_sha256,
        code_sha256,
        rust_field,
        lib_entries.join(","),
        fns.join(","),
        test_count
    )
}

pub(crate) fn build_v10_manifest(
    profile_target: (&str, &str),
    source: &str,
    code: &str,
    module: &VModule,
    origins: &[String],
    libraries: &[VLibraryInfo],
    test_count: usize,
) -> String {
    let (profile, target) = profile_target;
    let source_sha256 = sha256::sha256_hex(source.as_bytes());
    let code_sha256 = sha256::sha256_hex(code.as_bytes());
    let rust_field = if target == "python" {
        String::new()
    } else {
        format!(",\"rust_sha256\":\"{}\"", code_sha256)
    };
    let function_entries: Vec<String> = module
        .functions
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let params: Vec<String> = f
                .params
                .iter()
                .map(|p| format!("\"{}\"", json_escape(&format!("{}:{}", p.name, p.ty.label()))))
                .collect();
            format!(
                "{{\"name\":\"{}\",\"module\":\"{}\",\"params\":[{}],\"return_type\":\"{}\",\"capability\":\"{}\",\"pre_count\":{},\"post_count\":{},\"example_count\":{}}}",
                json_escape(&f.name),
                json_escape(origins.get(i).map(String::as_str).unwrap_or("main")),
                params.join(","),
                json_escape(&f.ret.label()),
                json_escape(f.cap.as_deref().unwrap_or("invalid")),
                f.pres.len(),
                f.posts.len(),
                f.examples.len()
            )
        })
        .collect();
    let library_entries: Vec<String> = libraries
        .iter()
        .map(|l| {
            let exports: Vec<String> = l
                .exports
                .iter()
                .map(|e| format!("\"{}\"", json_escape(e)))
                .collect();
            format!(
                "{{\"name\":\"{}\",\"file\":\"{}\",\"sha256\":\"{}\",\"exports\":[{}]}}",
                json_escape(&l.name),
                json_escape(&l.file_name),
                l.source_sha256,
                exports.join(",")
            )
        })
        .collect();
    format!(
        "{{\"schema_version\":\"1.1\",\"compiler_version\":\"{}\",\"product_version\":\"{}\",\"profile\":\"{}\",\"target\":\"{}\",\"source_sha256\":\"{}\",\"code_sha256\":\"{}\"{},\"modules\":{},\"libraries\":[{}],\"functions\":[{}],\"test_count\":{}}}",
        crate::COMPILER_VERSION,
        crate::PRODUCT_VERSION,
        json_escape(profile),
        json_escape(target),
        source_sha256,
        code_sha256,
        rust_field,
        libraries.len() + 1,
        library_entries.join(","),
        function_entries.join(","),
        test_count
    )
}
