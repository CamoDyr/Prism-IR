//! Minimal dependency-free JSON parser/serializer for the std-only MCP server.

#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Num(String),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(items) => items.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Json::Bool(b) => Some(*b),
            _ => None,
        }
    }
    pub fn as_arr(&self) -> Option<&[Json]> {
        match self {
            Json::Arr(a) => Some(a),
            _ => None,
        }
    }
}

pub fn obj(items: Vec<(&str, Json)>) -> Json {
    Json::Obj(items.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}
pub fn arr(items: Vec<Json>) -> Json {
    Json::Arr(items)
}
pub fn s(v: &str) -> Json {
    Json::Str(v.to_string())
}
pub fn n(v: i64) -> Json {
    Json::Num(v.to_string())
}
pub fn b(v: bool) -> Json {
    Json::Bool(v)
}

struct Parser<'a> {
    chars: Vec<char>,
    pos: usize,
    _src: &'a str,
}

impl<'a> Parser<'a> {
    fn new(src: &'a str) -> Self {
        Parser {
            chars: src.chars().collect(),
            pos: 0,
            _src: src,
        }
    }
    fn skip_ws(&mut self) {
        while self.pos < self.chars.len() && self.chars[self.pos].is_whitespace() {
            self.pos += 1;
        }
    }
    fn peek(&mut self) -> Option<char> {
        self.skip_ws();
        self.chars.get(self.pos).copied()
    }
    fn next(&mut self) -> Option<char> {
        let c = self.chars.get(self.pos).copied();
        if c.is_some() {
            self.pos += 1;
        }
        c
    }
    fn expect(&mut self, c: char) -> Result<(), String> {
        match self.next() {
            Some(x) if x == c => Ok(()),
            _ => Err(format!("expected '{}'", c)),
        }
    }
    fn parse_string(&mut self) -> Result<String, String> {
        self.expect('"')?;
        let mut out = String::new();
        while let Some(c) = self.next() {
            match c {
                '"' => return Ok(out),
                '\\' => {
                    let esc = self.next().ok_or("unterminated escape")?;
                    match esc {
                        '"' | '\\' | '/' => out.push(esc),
                        'b' => out.push('\u{0008}'),
                        'f' => out.push('\u{000c}'),
                        'n' => out.push('\n'),
                        'r' => out.push('\r'),
                        't' => out.push('\t'),
                        'u' => {
                            let mut code = self.hex4()?;
                            if (0xD800..=0xDBFF).contains(&code) {
                                if self.next() != Some('\\') || self.next() != Some('u') {
                                    return Err("bad surrogate".into());
                                }
                                let low = self.hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&low) {
                                    return Err("bad surrogate".into());
                                }
                                code = 0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00);
                            }
                            out.push(char::from_u32(code).ok_or("bad unicode escape")?);
                        }
                        _ => return Err("invalid escape".into()),
                    }
                }
                c if (c as u32) < 0x20 => return Err("control char in string".into()),
                c => out.push(c),
            }
        }
        Err("unterminated string".into())
    }
    fn hex4(&mut self) -> Result<u32, String> {
        let mut v = 0u32;
        for _ in 0..4 {
            let c = self.next().ok_or("short \\u escape")?;
            v = v * 16 + c.to_digit(16).ok_or("bad \\u hex")?;
        }
        Ok(v)
    }
    fn parse_value(&mut self, depth: usize) -> Result<Json, String> {
        if depth > MAX_JSON_DEPTH {
            return Err("nesting too deep".into());
        }
        match self.peek().ok_or("unexpected end")? {
            '{' => {
                self.next();
                let mut items = Vec::new();
                if self.peek() == Some('}') {
                    self.next();
                    return Ok(Json::Obj(items));
                }
                loop {
                    self.skip_ws();
                    let key = self.parse_string()?;
                    if items.iter().any(|(existing, _)| existing == &key) {
                        return Err(format!("duplicate object key '{}'", key));
                    }
                    self.skip_ws();
                    self.expect(':')?;
                    let val = self.parse_value(depth + 1)?;
                    items.push((key, val));
                    match self.peek() {
                        Some(',') => {
                            self.next();
                        }
                        Some('}') => {
                            self.next();
                            break;
                        }
                        _ => return Err("expected ',' or '}'".into()),
                    }
                }
                Ok(Json::Obj(items))
            }
            '[' => {
                self.next();
                let mut items = Vec::new();
                if self.peek() == Some(']') {
                    self.next();
                    return Ok(Json::Arr(items));
                }
                loop {
                    items.push(self.parse_value(depth + 1)?);
                    match self.peek() {
                        Some(',') => {
                            self.next();
                        }
                        Some(']') => {
                            self.next();
                            break;
                        }
                        _ => return Err("expected ',' or ']'".into()),
                    }
                }
                Ok(Json::Arr(items))
            }
            '"' => Ok(Json::Str(self.parse_string()?)),
            't' => {
                for c in "true".chars() {
                    self.expect(c)?;
                }
                Ok(Json::Bool(true))
            }
            'f' => {
                for c in "false".chars() {
                    self.expect(c)?;
                }
                Ok(Json::Bool(false))
            }
            'n' => {
                for c in "null".chars() {
                    self.expect(c)?;
                }
                Ok(Json::Null)
            }
            c if c == '-' || c.is_ascii_digit() => self.parse_number(),
            _ => Err("unexpected token".into()),
        }
    }

    fn parse_digits(&mut self, required: bool) -> Result<(), String> {
        let start = self.pos;
        while let Some(c) = self.chars.get(self.pos).copied() {
            if c.is_ascii_digit() {
                self.pos += 1;
            } else {
                break;
            }
        }
        if required && self.pos == start {
            Err("invalid number".into())
        } else {
            Ok(())
        }
    }

    fn parse_number(&mut self) -> Result<Json, String> {
        let start = self.pos;
        if self.chars.get(self.pos) == Some(&'-') {
            self.pos += 1;
        }
        match self.chars.get(self.pos).copied() {
            Some('0') => {
                self.pos += 1;
                if matches!(self.chars.get(self.pos), Some(c) if c.is_ascii_digit()) {
                    return Err("leading zero in number".into());
                }
            }
            Some(c) if c.is_ascii_digit() => {
                self.pos += 1;
                self.parse_digits(false)?;
            }
            _ => return Err("invalid number".into()),
        }
        if self.chars.get(self.pos) == Some(&'.') {
            self.pos += 1;
            self.parse_digits(true)?;
        }
        if matches!(self.chars.get(self.pos), Some('e' | 'E')) {
            self.pos += 1;
            if matches!(self.chars.get(self.pos), Some('+' | '-')) {
                self.pos += 1;
            }
            self.parse_digits(true)?;
        }
        let raw: String = self.chars[start..self.pos].iter().collect();
        Ok(Json::Num(raw))
    }
}

const MAX_JSON_DEPTH: usize = 256;

pub fn parse(src: &str) -> Result<Json, String> {
    let mut p = Parser::new(src);
    let val = p.parse_value(0)?;
    p.skip_ws();
    if p.pos != p.chars.len() {
        return Err("trailing characters".into());
    }
    Ok(val)
}

pub use crate::mcp_json_ser::to_string;
