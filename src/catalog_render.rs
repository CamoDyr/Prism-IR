//! Catalog rendering.

use super::CatalogLib;

pub(super) fn render_catalog(libs: &[CatalogLib], compact: bool) -> String {
    let mut out = String::new();
    if compact {
        for lib in libs {
            let fns: Vec<String> = lib
                .fns
                .iter()
                .map(|f| {
                    let params = f
                        .params
                        .iter()
                        .map(|(_, t)| t.as_str())
                        .collect::<Vec<_>>()
                        .join(",");
                    format!("{}({})->{}[{}]", f.name, params, f.ret.as_str(), f.cap)
                })
                .collect();
            out.push_str(&format!("{}: {}\n", lib.name, fns.join(", ")));
        }
    } else {
        for lib in libs {
            out.push_str(&format!("[{}]\n", lib.name));
            for f in &lib.fns {
                let params = f
                    .params
                    .iter()
                    .map(|(n, t)| format!("{}: {}", n, t.as_str()))
                    .collect::<Vec<_>>()
                    .join(", ");
                out.push_str(&format!(
                    "  fn {}({}) -> {} | cap {} | pre {} post {} examples {}\n",
                    f.name,
                    params,
                    f.ret.as_str(),
                    f.cap,
                    f.pres,
                    f.posts,
                    f.examples
                ));
            }
        }
    }
    out
}
