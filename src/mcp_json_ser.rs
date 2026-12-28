//! JSON serializer for the std-only MCP server.

use crate::mcp_json::Json;

fn esc_into(out: &mut String, c: char) {
    match c {
        '"' => out.push_str("\\\""),
        '\\' => out.push_str("\\\\"),
        '\n' => out.push_str("\\n"),
        '\r' => out.push_str("\\r"),
        '\t' => out.push_str("\\t"),
        c if (c as u32) < 0x20 || (c as u32) > 0x7e => {
            let cp = c as u32;
            if cp <= 0xffff {
                out.push_str(&format!("\\u{:04x}", cp));
            } else {
                let v = cp - 0x10000;
                out.push_str(&format!(
                    "\\u{:04x}\\u{:04x}",
                    0xD800 + (v >> 10),
                    0xDC00 + (v & 0x3FF)
                ));
            }
        }
        c => out.push(c),
    }
}

fn write_json(j: &Json, out: &mut String) {
    match j {
        Json::Null => out.push_str("null"),
        Json::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Json::Num(raw) => out.push_str(raw),
        Json::Str(s) => {
            out.push('"');
            for c in s.chars() {
                esc_into(out, c);
            }
            out.push('"');
        }
        Json::Arr(items) => {
            out.push('[');
            for (i, v) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_json(v, out);
            }
            out.push(']');
        }
        Json::Obj(items) => {
            out.push('{');
            for (i, (k, v)) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push('"');
                for c in k.chars() {
                    esc_into(out, c);
                }
                out.push_str("\":");
                write_json(v, out);
            }
            out.push('}');
        }
    }
}

pub fn to_string(j: &Json) -> String {
    let mut out = String::new();
    write_json(j, &mut out);
    out
}
