//! Minimal S-expression parser for `prism shell` `(step (...))` lines.

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StepCmd {
    ReadFile(String),
    WriteFile(String, String),
    AppendFile(String, String),
    Exec { tool: String, args: Vec<String> },
    RunIr(String),
    Status,
    ResetTaint,
    UndoSession,
}

const MAX_INPUT: usize = 2_097_152;

fn is_ws(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\r' | '\n')
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Value {
    Atom(String),
    Str(String),
    List(Vec<Value>),
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
}

impl Parser {
    fn new(src: &str) -> Self {
        Parser {
            chars: src.chars().collect(),
            pos: 0,
        }
    }

    fn skip_ws(&mut self) {
        while self.pos < self.chars.len() && is_ws(self.chars[self.pos]) {
            self.pos += 1;
        }
    }

    fn peek(&mut self) -> Option<char> {
        self.skip_ws();
        self.chars.get(self.pos).copied()
    }

    fn parse_string(&mut self) -> Result<String, String> {
        self.pos += 1;
        let mut out = String::new();
        loop {
            let Some(c) = self.chars.get(self.pos).copied() else {
                return Err("unterminated string literal".into());
            };
            self.pos += 1;
            match c {
                '"' => return Ok(out),
                '\\' => {
                    let Some(esc) = self.chars.get(self.pos).copied() else {
                        return Err("unterminated escape sequence".into());
                    };
                    self.pos += 1;
                    match esc {
                        '"' => out.push('"'),
                        '\\' => out.push('\\'),
                        'n' => out.push('\n'),
                        'r' => out.push('\r'),
                        't' => out.push('\t'),
                        other => return Err(format!("unsupported escape '\\{}'", other)),
                    }
                }
                c if (c as u32) < 0x20 => {
                    return Err("raw control character in string literal".into())
                }
                c => out.push(c),
            }
        }
    }

    fn parse_atom(&mut self) -> Result<String, String> {
        self.skip_ws();
        let start = self.pos;
        while self.pos < self.chars.len() {
            let c = self.chars[self.pos];
            if is_ws(c) || c == '(' || c == ')' || c == '"' {
                break;
            }
            self.pos += 1;
        }
        if self.pos == start {
            return Err("unexpected empty atom".into());
        }
        Ok(self.chars[start..self.pos].iter().collect())
    }

    fn parse_value(&mut self, depth: usize) -> Result<Value, String> {
        if depth > 32 {
            return Err("step nesting is too deep".into());
        }
        let Some(c) = self.peek() else {
            return Err("unexpected end of step".into());
        };
        match c {
            '(' => {
                self.pos += 1;
                let mut items = Vec::new();
                loop {
                    match self.peek() {
                        Some(')') => {
                            self.pos += 1;
                            return Ok(Value::List(items));
                        }
                        Some(_) => items.push(self.parse_value(depth + 1)?),
                        None => return Err("unterminated list".into()),
                    }
                }
            }
            ')' => Err("unexpected ')'".into()),
            '"' => self.parse_string().map(Value::Str),
            _ => self.parse_atom().map(Value::Atom),
        }
    }
}

fn expect_arity(name: &str, args: &[Value], expected: usize) -> Result<(), String> {
    if args.len() != expected {
        return Err(format!(
            "'{}' expects {} argument(s), got {}",
            name,
            expected,
            args.len()
        ));
    }
    Ok(())
}

fn as_str(value: &Value) -> Result<String, String> {
    match value {
        Value::Str(text) => Ok(text.clone()),
        _ => Err("expected a string argument".into()),
    }
}

pub fn parse_step(input: &str) -> Result<StepCmd, String> {
    let trimmed = input.trim_matches(is_ws);
    if trimmed.is_empty() {
        return Err("empty step".into());
    }
    if trimmed.len() > MAX_INPUT {
        return Err("step exceeds the maximum input size".into());
    }
    let mut parser = Parser::new(trimmed);
    let root = parser.parse_value(0)?;
    if parser.peek().is_some() {
        return Err("trailing tokens after step".into());
    }
    let Value::List(items) = root else {
        return Err("step must be a list: (step (...))".into());
    };
    if items.len() != 2 || !matches!(items.first(), Some(Value::Atom(a)) if a == "step") {
        return Err("expected (step (...))".into());
    }
    let Value::List(cmd_items) = &items[1] else {
        return Err("expected a command list after step".into());
    };
    let Some(Value::Atom(name)) = cmd_items.first() else {
        return Err("missing shell command name".into());
    };
    let args = &cmd_items[1..];
    match name.as_str() {
        "read-file" => {
            expect_arity(name, args, 1)?;
            Ok(StepCmd::ReadFile(as_str(&args[0])?))
        }
        "write-file" => {
            expect_arity(name, args, 2)?;
            Ok(StepCmd::WriteFile(as_str(&args[0])?, as_str(&args[1])?))
        }
        "append-file" => {
            expect_arity(name, args, 2)?;
            Ok(StepCmd::AppendFile(as_str(&args[0])?, as_str(&args[1])?))
        }
        "exec" => {
            if args.is_empty() {
                return Err("'exec' requires at least a tool name".into());
            }
            let mut values = Vec::with_capacity(args.len());
            for arg in args {
                values.push(as_str(arg)?);
            }
            let tool = values.remove(0);
            Ok(StepCmd::Exec { tool, args: values })
        }
        "run-ir" => {
            expect_arity(name, args, 1)?;
            Ok(StepCmd::RunIr(as_str(&args[0])?))
        }
        "status" => {
            expect_arity(name, args, 0)?;
            Ok(StepCmd::Status)
        }
        "reset-taint" => {
            expect_arity(name, args, 0)?;
            Ok(StepCmd::ResetTaint)
        }
        "undo-session" => {
            expect_arity(name, args, 0)?;
            Ok(StepCmd::UndoSession)
        }
        other => Err(format!("unknown shell command '{}'", other)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_supported_step_forms() {
        assert_eq!(
            parse_step("(step (read-file \"notes/a.txt\"))").unwrap(),
            StepCmd::ReadFile("notes/a.txt".into())
        );
        assert_eq!(
            parse_step("(step (write-file \"a\" \"hi\\n\"))").unwrap(),
            StepCmd::WriteFile("a".into(), "hi\n".into())
        );
        assert_eq!(
            parse_step("(step (exec \"git\" \"status\"))").unwrap(),
            StepCmd::Exec {
                tool: "git".into(),
                args: vec!["status".into()]
            }
        );
        assert_eq!(parse_step(" (step (status)) ").unwrap(), StepCmd::Status);
        assert!(parse_step("(step (nope))").is_err());
        assert!(parse_step("(step (status)").is_err());
        assert!(parse_step("(other (status))").is_err());
    }
}
