//! GBNF grammars for v1.0 profiles (v10 and sw-gb). v09 stays in `crate::gbnf`.

pub const GRAMMAR_V10: &str = r#"root ::= ws module ws
module ::= top-form (ws top-form)*
top-form ::= function | lib-decl | use-decl
function ::= "(" ws "fn" ws1 identifier ws "(" ws params? ws ")" ws "->" ws1 type ws clause (ws clause)* ws expression ws ")"
clause ::= cap-clause | pre-clause | post-clause | example-clause
cap-clause ::= "(" ws "cap" ws1 capability ws ")"
capability ::= "none" | "fs_read" | "fs_write"
lib-decl ::= "(" ws "lib" ws1 identifier ws1 "(" ws "export" ws1 identifier (ws1 identifier)* ws ")" ws ")"
use-decl ::= "(" ws "use" ws1 string (ws use-item)* ws ")"
use-item ::= "(" ws identifier (ws "as" ws1 identifier)? ws ")"
params ::= param (ws param)*
param ::= "(" ws identifier ws1 type ws ")"
type ::= "u8" | "u16" | "u32" | "u64" | "i32" | "i64" | "f64" | "bool" | "str" | "bytes" | bytes-type | arr-type
bytes-type ::= "(" ws "bytes" ws1 capacity ws ")"
arr-type ::= "(" ws "arr" ws1 scalar ws1 array-capacity ws ")"
scalar ::= "u8" | "u16" | "u32" | "u64" | "i32" | "i64" | "f64" | "bool"
capacity ::= [1-9] [0-9]? [0-9]? [0-9]? [0-9]? [0-9]? | "10" [0-3] [0-9] [0-9] [0-9] [0-9] | "104" [0-7] [0-9] [0-9] [0-9] | "1048" [0-4] [0-9] [0-9] | "10485" [0-6] [0-9] | "104857" [0-6]
array-capacity ::= [1-9] [0-9]? [0-9]? | "100" [0-9] | "101" [0-9] | "102" [0-4]
pre-clause ::= "(" ws "pre" ws1 expression ws ")"
post-clause ::= "(" ws "post" ws1 expression ws ")"
example-clause ::= "(" ws "example" ws1 "=>" ws1 expression ws ")" | "(" ws "example" ws example-arg (ws example-arg)* ws "=>" ws1 expression ws ")"
example-arg ::= "(" ws identifier ws1 expression ws ")"
expression ::= literal | identifier | "(" ws "let" ws1 "(" ws (binding (ws1 binding)*)? ws ")" ws expression ws ")" | "(" ws "if" ws1 expression ws1 expression ws1 expression ws ")" | "(" ws "ret" ws1 expression ws ")" | "(" ws "and" ws1 expression ws1 expression ws ")" | "(" ws "or" ws1 expression ws1 expression ws ")" | "(" ws "not" ws1 expression ws ")" | "(" ws arithmetic ws1 expression ws1 expression ws ")" | "(" ws comparison ws1 expression ws1 expression ws ")" | "(" ws cast ws1 expression ws ")" | "(" ws "to-f64" ws1 expression ws ")" | "(" ws "read-file" ws1 expression ws ")" | "(" ws "write-file" ws1 expression ws1 expression ws ")" | "(" ws "append-file" ws1 expression ws1 expression ws ")" | "(" ws "file-exists" ws1 expression ws ")" | "(" ws "call" ws1 identifier (ws1 expression)* ws ")" | "(" ws "loop_bounded" ws1 loop-index ws loop-acc ws loop-max ws expression ws ")" | "(" ws "bytes-len" ws1 expression ws ")" | "(" ws "byte-at-or" ws1 expression ws1 expression ws1 expression ws ")" | "(" ws "array" (ws1 expression)+ ws ")" | "(" ws "array-cap" ws1 array-capacity (ws1 expression)* ws ")" | "(" ws "len" ws1 expression ws ")" | "(" ws "get-or" ws1 expression ws1 expression ws1 expression ws ")" | "(" ws "set-or" ws1 expression ws1 expression ws1 expression ws ")" | "(" ws "map" ws1 identifier ws1 expression ws ")" | "(" ws "filter" ws1 identifier ws1 expression ws ")" | "(" ws "fold" ws1 identifier ws1 expression ws1 expression ws ")"
loop-index ::= "(" ws "(" ws identifier ws1 scalar ws ")" ws expression ws1 expression ws ")"
loop-acc ::= "(" ws "(" ws identifier ws1 type ws ")" ws expression ws ")"
loop-max ::= "(" ws "max_steps" ws1 loop-bound ws ")"
loop-bound ::= "100000" | [1-9] [0-9]? [0-9]? [0-9]? [0-9]?
binding ::= "(" ws identifier ws1 type ws1 expression ws ")"
arithmetic ::= "+" | "-" | "*" | "/"
comparison ::= "==" | "!=" | "<" | "<=" | ">" | ">="
cast ::= "to-u8" | "to-u16" | "to-u32" | "to-u64" | "to-i32" | "to-i64" | "to-f64"
literal ::= number | "true" | "false" | string | byte-literal
number ::= "-"? [0-9]+ ("." [0-9]+)?
string ::= "\"" ("\\" ["\\ntr] | [^"\\\n\r])* "\""
byte-literal ::= "b\"" (byte-escape | byte-char)* "\""
byte-escape ::= "\\" ["\\ntr] | "\\x" [0-9a-fA-F] [0-9a-fA-F]
byte-char ::= [\x00-\x09\x0b\x0c\x0e-\x21\x23-\x5b\x5d-\x7f]
identifier ::= [A-Za-z_] [A-Za-z0-9_]*
comment ::= ";" [^\r\n]*
ws ::= ([ \t\r\n] | comment)*
ws1 ::= ([ \t\r\n] | comment)+
"#;

pub const GRAMMAR_SW_GB: &str = r#"root ::= ws module ws
module ::= top-form (ws top-form)*
top-form ::= function | lib-decl | use-decl
function ::= "(" ws "fn" ws1 identifier ws "(" ws params? ws ")" ws "->" ws1 type ws cap-clause (ws clause)* ws expression ws ")"
cap-clause ::= "(" ws "cap" ws1 "none" ws ")"
clause ::= pre-clause | post-clause | example-clause
lib-decl ::= "(" ws "lib" ws1 identifier ws1 "(" ws "export" ws1 identifier (ws1 identifier)* ws ")" ws ")"
use-decl ::= "(" ws "use" ws1 string (ws use-item)* ws ")"
use-item ::= "(" ws identifier (ws "as" ws1 identifier)? ws ")"
params ::= param (ws param)*
param ::= "(" ws identifier ws1 type ws ")"
type ::= "u8" | "u16" | "u32" | "u64" | "i32" | "i64" | "f64" | "bool" | bytes-type | arr-type
bytes-type ::= "(" ws "bytes" ws1 capacity ws ")"
arr-type ::= "(" ws "arr" ws1 scalar ws1 array-capacity ws ")"
scalar ::= "u8" | "u16" | "u32" | "u64" | "i32" | "i64" | "f64" | "bool"
capacity ::= [1-9] [0-9]? [0-9]? [0-9]? [0-9]? [0-9]? | "10" [0-3] [0-9] [0-9] [0-9] [0-9] | "104" [0-7] [0-9] [0-9] [0-9] | "1048" [0-4] [0-9] [0-9] | "10485" [0-6] [0-9] | "104857" [0-6]
array-capacity ::= [1-9] [0-9]? [0-9]? | "100" [0-9] | "101" [0-9] | "102" [0-4]
pre-clause ::= "(" ws "pre" ws1 expression ws ")"
post-clause ::= "(" ws "post" ws1 expression ws ")"
example-clause ::= "(" ws "example" ws1 "=>" ws1 expression ws ")" | "(" ws "example" ws example-arg (ws example-arg)* ws "=>" ws1 expression ws ")"
example-arg ::= "(" ws identifier ws1 expression ws ")"
expression ::= literal | identifier | "(" ws "let" ws1 "(" ws (binding (ws1 binding)*)? ws ")" ws expression ws ")" | "(" ws "if" ws1 expression ws1 expression ws1 expression ws ")" | "(" ws "ret" ws1 expression ws ")" | "(" ws "and" ws1 expression ws1 expression ws ")" | "(" ws "or" ws1 expression ws1 expression ws ")" | "(" ws "not" ws1 expression ws ")" | "(" ws arithmetic ws1 expression ws1 expression ws ")" | "(" ws comparison ws1 expression ws1 expression ws ")" | "(" ws cast ws1 expression ws ")" | "(" ws "call" ws1 identifier (ws1 expression)* ws ")" | "(" ws "loop_bounded" ws1 loop-index ws loop-acc ws loop-max ws expression ws ")" | "(" ws "bytes-len" ws1 expression ws ")" | "(" ws "byte-at-or" ws1 expression ws1 expression ws1 expression ws ")" | "(" ws "array" (ws1 expression)+ ws ")" | "(" ws "array-cap" ws1 array-capacity (ws1 expression)* ws ")" | "(" ws "len" ws1 expression ws ")" | "(" ws "get-or" ws1 expression ws1 expression ws1 expression ws ")" | "(" ws "set-or" ws1 expression ws1 expression ws1 expression ws ")" | "(" ws "map" ws1 identifier ws1 expression ws ")" | "(" ws "filter" ws1 identifier ws1 expression ws ")" | "(" ws "fold" ws1 identifier ws1 expression ws1 expression ws ")"
loop-index ::= "(" ws "(" ws identifier ws1 scalar ws ")" ws expression ws1 expression ws ")"
loop-acc ::= "(" ws "(" ws identifier ws1 type ws ")" ws expression ws ")"
loop-max ::= "(" ws "max_steps" ws1 loop-bound ws ")"
loop-bound ::= "100000" | [1-9] [0-9]? [0-9]? [0-9]? [0-9]?
binding ::= "(" ws identifier ws1 type ws1 expression ws ")"
arithmetic ::= "+" | "-" | "*" | "/"
comparison ::= "==" | "!=" | "<" | "<=" | ">" | ">="
cast ::= "to-u8" | "to-u16" | "to-u32" | "to-u64" | "to-i32" | "to-i64" | "to-f64"
literal ::= number | "true" | "false" | byte-literal
number ::= "-"? [0-9]+ ("." [0-9]+)?
string ::= "\"" ("\\" ["\\ntr] | [^"\\\n\r])* "\""
byte-literal ::= "b\"" (byte-escape | byte-char)* "\""
byte-escape ::= "\\" ["\\ntr] | "\\x" [0-9a-fA-F] [0-9a-fA-F]
byte-char ::= [\x00-\x09\x0b\x0c\x0e-\x21\x23-\x5b\x5d-\x7f]
identifier ::= [A-Za-z_] [A-Za-z0-9_]*
comment ::= ";" [^\r\n]*
ws ::= ([ \t\r\n] | comment)*
ws1 ::= ([ \t\r\n] | comment)+
"#;
