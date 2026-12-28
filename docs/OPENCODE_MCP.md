# Prism MCP для OpenCode (`prism-mcp`, v0.8)

`prism-mcp.exe` — самостоятельный MCP-сервер на чистом Rust `std` (JSON-RPC 2.0,
newline-delimited, stdio). Внешних зависимостей в Cargo.toml нет; сервер вызывает
встроенный компилятор `prism`, локальные `python` / `rustc` для тестов и — только при
явном разрешении — внешние утилиты из декларативного белого списка.

## Возможности

- `prism_run(code, target="python"|"rust", lib_dir="stdlib")` — конвейер
  `check → explain → compile → sandboxed run`:
  - по умолчанию использует быстрый `--target python`;
  - `target="rust"` компилирует через `rustc --edition 2021 --test -D warnings`;
  - при ошибке возвращает компактную диагностику (`compact`) с `repair_rules` =
    `COMPACT_RULES` (exact `expected_report` path, подбор примеров под статус,
    корректные алиасы импортов / без `to-f64` в i64-хелперах);
  - успешный ответ содержит `explain`: 22 правила, capabilities, static/runtime
    контракты, source SHA-256 и результат запуска.
- `prism_inspect_map(code, format="mermaid"|"json"|"html")` — карта зависимостей:
  узлы/рёбра вызовов, `cap`, pre/post контракты, `fuel` (default `100000`,
  `max_call_depth = 64`) и capability counts. `format=json` возвращает `prism.map/1`,
  `mermaid` — `flowchart LR`, `html` — self-contained HTML.
- `prism_exec_tool(tool, args)` — запуск **только явно разрешённой** внешней утилиты
  из `prism-tools.json` (например, `cargo check`, `cargo test`, `git status`, `git diff`,
  `python -m unittest`). Возвращает структурированный JSON:
  `exit_code`, `stdout`, `stderr`, `duration_ms`, `truncated`, `status`, `tool`.
  При отказе — `isError: true`, код (`E_TOOL_DENIED`, `E_UNSAFE_TOOL_CONFIG`,
  `E_PROTECTED_PATH`, `E_TOOL_TIMEOUT`) и компактная подсказка `hint`.

## Безопасность `prism_exec_tool` (Safe-by-Default, Poka-Yoke)

- **По умолчанию всё запрещено:** если `prism-mcp` запущен без `--tools-config`,
  любой вызов `prism_exec_tool` возвращает `E_TOOL_DENIED`.
- Разрешения задаются только внешним файлом `prism-tools.json`, переданным через
  `--tools-config <path>` **вне каталога песочницы**:
  - конфиг внутри sandbox отклоняется при старте (`E_PROTECTED_PATH`, exit 2);
  - `prism-tools.json` добавлен в protected-пути компилятора: `prism build -o prism-tools.json`
    возвращает `E_PROTECTED_PATH`;
  - аргументы, адресующие `prism-tools.json`, также отклоняются с `E_PROTECTED_PATH`.
- **Жёсткий встроенный стоп-лист:** даже если вписать в конфиг `rm`, `del`, `rmdir`,
  `format`, `sh`, `bash`, `cmd`, `powershell`, `pwsh`, `curl`, `wget` (включая `.exe`),
  загрузка конфига завершается ошибкой `E_UNSAFE_TOOL_CONFIG` (exit 2).
- **Без shell:** запуск идёт строго через `std::process::Command` напрямую; argv
  передаётся как отдельные элементы. В аргументах запрещены `;`, `&&`, `||`, `|`,
  `` ` ``, `$()`, `>`, `<`, `..`, абсолютные пути (`/...`, `\...`, `C:\...`,
  `~/...`, `~\...`), незаданные флаги и позиционные аргументы без `allow_positional: true`.
- **Чистое окружение:** `env_clear()` + только `PATH`, `CARGO_HOME`, `RUSTUP_HOME`;
  токены/секреты/ключи родительского окружения не пробрасываются.
- **Песочница и лимиты:** `current_dir` жёстко равен проверенной `--sandbox`
  директории; таймаут по умолчанию `15000 мс` (`timeout_ms`, жёсткий предел 60000 мс);
  `stdout` и `stderr` ограничены `64 КБ` каждый (`max_output_bytes`, максимум 65536);
  при превышении выставляется `truncated: true`; по таймауту — `E_TOOL_TIMEOUT`.
- **Важно: allowlist — не OS-изоляция.** Разрешённый инструмент (например,
  `python -m unittest`, `cargo`, `git`) исполняет код/команды внутри sandbox без
  OS-изоляции и может читать и писать вне каталога песочницы в пределах прав
  пользователя. `current_dir` — не граница безопасности. Для реальной изоляции
  используйте ограниченный токен/учётную запись, контейнер или ACL; см. раздел
  «Honest limits» в `SECURITY.md`.

### Известная граница allowlist (`RT13`: запуск интерпретаторов/тест-раннеров уровня ОС без AppContainer)

`RT13` — принятое и документированное ограничение: allowlist `prism_exec_tool` не является OS-sandbox, а `py -3.12 -m unittest` исполняет пользовательский тестовый скрипт с правами процесса пользователя и может читать/писать вне каталога песочницы (например, `../outside/...`). `current_dir` не является границей безопасности.

**Для строгого zero-trust контура:** в `prism-tools.json` не разрешайте произвольный `python -m unittest` поверх пользовательских скриптов внутри sandbox без OS-изоляции. Используйте `cargo test` на заранее проверенном коде либо запускайте процесс под ограниченным токеном ОС (AppContainer / Job Object / ACL / контейнер).

## Безопасность песочницы (Poka-Yoke)

- При старте `prism-mcp` проверяет `--sandbox <dir>` (по умолчанию `cwd`): запуск
  блокируется (exit 2, `E_SANDBOX`) для корня диска, системных папок, каталогов с
  `.env`/`.ssh`/`.pem` (`*.pem`), сырых UNC/device-путей (`\\...`, `//...`, `\\.\...`,
  `\\?\UNC\...`) и symlink/junction reparse-точек.
- После старта сохраняется canonical path и Windows file identity (`FileId`);
  перед каждым вызовом `prism_run`, `prism_inspect_map` и `prism_exec_tool`
  песочница перепроверяется (canonical path, reparse-точки, identity, `.prism_backup`)
  — при подмене каталога/junction инструмент не запускается и возвращает `E_SANDBOX`.
- Каждый вызов `prism_run` выполняется во временной поддиректории
  `.prism_mcp/run-<pid>-<n>` внутри `--sandbox`, затем удаляется.
- `prism` CLI принимает глобальный `--sandbox <dir>`; вывод protected-файлов
  блокируется (`E_PROTECTED_PATH`), если не передан `--force`.
- `prism undo` восстанавливает последний авто-снапшот `.prism_backup/run-*`
  (хранятся последние 10 запусков).

## Конфигурация OpenCode

Пример `opencode.json` / `opencode.jsonc`:

```json
{
  "$schema": "https://opencode.ai/config.json",
  "mcp": {
    "prism-ir": {
      "type": "local",
      "command": [
        "C:\\path\\to\\Prism-IR-rnd\\prism-mcp.exe",
        "--sandbox",
        "C:\\path\\to\\safe-sandbox",
        "--lib-dir",
        "C:\\path\\to\\Prism-IR-rnd\\stdlib",
        "--tools-config",
        "C:\\path\\to\\Prism-IR-rnd\\prism-tools.json"
      ],
      "enabled": true
    }
  }
}
```

`--tools-config` можно не указывать — тогда `prism_exec_tool` полностью отключён.
`--sandbox` должен быть отдельной рабочей папкой (не корень/системная папка, не
UNC/device-путь и не symlink/junction, без `.env`/`.ssh`/`*.pem`). Помните:
`--sandbox` и `current_dir` не являются OS-границей безопасности — разрешённый
allowlist-инструмент (например, `python -m unittest`) может читать/писать вне
каталога; для реальной изоляции нужны ограниченный токен/пользователь, контейнер
или ACL (см. `SECURITY.md`). `--lib-dir` опционален: сервер найдёт `stdlib` рядом с
бинарником/репозиторием. Для Python можно задать `PRISM_PYTHON`.

### Пример безопасного `prism-tools.json` для Terminal-Bench

Файл должен лежать **вне** песочницы (например, рядом с `prism-mcp.exe` или в корне
проекта) и не перезаписываться из sandbox.

```json
{
  "timeout_ms": 15000,
  "max_output_bytes": 65536,
  "tools": {
    "cargo": {
      "binary": "cargo",
      "subcommands": ["check", "test"],
      "flags": ["--quiet", "--locked", "--offline", "--all-targets", "--workspace", "--no-run"],
      "allow_positional": false,
      "max_args": 8
    },
    "git": {
      "binary": "git",
      "subcommands": ["status", "diff"],
      "flags": ["--short", "--porcelain", "--stat", "--name-only", "--no-color"],
      "allow_positional": true,
      "max_args": 8
    },
    "python": {
      "binary": "python",
      "subcommands": ["-m unittest", "-m unittest discover"],
      "flags": ["-v", "-q"],
      "allow_positional": true,
      "max_args": 8
    }
  }
}
```

`subcommands` может быть массивом строк (строка с пробелом трактуется как
последовательность argv-токенов, например `"-m unittest"`) или массивом массивов
токенов. `tools` также может быть массивом объектов с полем `"name"`.
Для Windows, если `python` не на PATH, укажите безопасный wrapper/алиас или
используйте `py` с подкомандой `"-3.12 -m unittest"`.

## Пример JSON-RPC сессии

```json
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}
{"jsonrpc":"2.0","id":2,"method":"tools/list"}
{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"prism_run","arguments":{"code":"(fn f ((x u32)) -> u32 (cap none) (pre (> x 0)) (post (>= result 1)) (example (x 1) => 2) (+ x 1))"}}}
{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"prism_inspect_map","arguments":{"code":"...","format":"mermaid"}}}
{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"prism_exec_tool","arguments":{"tool":"git","args":["status","--short"]}}}
```

Ответы — одна строка JSON (`\n`-delimited), stdout содержит только JSON-RPC; ошибки
валидации аргументов возвращаются как JSON-RPC `-32602`, неизвестный метод — `-32601`,
ошибки компиляции/запуска/отказы `exec_guard` — как tool result с `isError: true` и
`structuredContent`.
