# ROADMAP: Prism Shell + MCP (master plan)

Статус: **master plan v1.0** (2026-12-27), ветка `feat/compiler-hardening-v06`,
база `3d8474f` (v0.6 hardening) + `149b034` (VibeMap Native MVP).
Назначение: зафиксировать единый план развития локального контура Prism-IR:
**Prism Shell** (интерактивная/пакетная оболочка компилятора) и **Prism MCP**
(std-only stdio JSON-RPC сервер для AI-агентов), опирающегося на ядро v0.6.

## 1. Цели и границы

### Цели
1. Один локальный вход для человека и агента: `prism` CLI → `prism shell` → `prism-mcp`.
2. Детерминированная «рентген»-верификация каждого шага: `explain`, `audit --trace`,
   `map` (JSON/Markdown/HTML/Mermaid), SHA-256 артефактов.
3. Безопасное исполнение: `#![forbid(unsafe_code)]`, sandbox-пути, I/O taint,
   лимиты файлов 1 MiB / 5 MiB, fuel 100 000, `max_call_depth = 64`.
4. Нулевые внешние зависимости: ядро и Shell — Rust `std`; MCP — Python stdlib.
5. Обратная совместимость S-expression синтаксиса для моделей 3B/7B/14B.

### Non-goals (в этот roadmap не входят)
- Облачная оркестрация и биллинг (отдельный training/cloud контур).
- Обучающие пайплайны и веса моделей (хранятся в training/ и HF).
- Внешние Rust-крейты, сеть/процессы/криптография в генерируемом коде.
- GUI-приложение; VibeMap Native остаётся самодостаточным HTML-артефактом.

## 2. Архитектура

```text
                    +---------------------------+
  человек  -------->|  prism shell (Rust std)   |
                    |  команды, сессия, отчёты  |
                    +-------------+-------------+
                                  | вызывает те же функции ядра / CLI
  агент (MCP) ---->+-------------v-------------+
                    | tools/prism-mcp (Python)  |
                    | stdio JSON-RPC 2.0        |
                    +-------------+-------------+
                                  | spawnt prism.exe (без shell, timeout)
                    +-------------v-------------+
                    | prism v0.6 core (Rust)    |
                    | check build explain audit |
                    | map catalog emit-gbnf     |
                    +-------------+-------------+
                                  |
              safe Rust (#![forbid(unsafe_code)]) + sandbox + fuel/taint
```

Ключевой принцип: **один источник правды — Prism Core**. Shell и MCP не дублируют
семантику компилятора; они вызывают публичные функции/CLI и передают детерминированные
JSON-структуры (`prism.explain/1`, `prism.map/1`, diagnostics JSON).

## 3. Что уже есть (P0 — выполнено)

| Компонент | Статус | Артефакты |
|---|---|---|
| Компилятор v0.6: explain/audit/22 правила | DONE | `src/explain*.rs`, `src/proof*.rs`, `src/rules.rs`, `docs/SPEC_v0.6.md` |
| Fuel + call depth + sandbox limits + I/O taint + implicit taint | DONE | `src/codegen_runtime.rs`, `codegen_fs_runtime.rs`, `src/taint.rs` (`E_TAINT_PATH`, `E_TAINT_IMPLICIT`) |
| Python backend (`--target python`) | DONE | `src/codegen_python*.rs`, `tests/v06_python_backend.rs`, `training/test_python_backend_replay.py` |
| Poka-Yoke: sandbox guard, backup/undo | DONE | `src/sandbox_guard.rs`, `src/backup.rs`, `src/cli_support.rs` (`prism undo`, `.prism_backup/`) |
| Prism MCP на Rust std (`prism-mcp.exe`) | DONE | `src/mcp_*.rs`, `src/bin/prism_mcp.rs`, `docs/OPENCODE_MCP.md`, `tests/v07_mcp_and_pokayoke.rs` |
| v0.8 `prism_exec_tool` + `exec_guard` (Safe-by-Default whitelist) | DONE | `src/exec_guard.rs`, `src/exec_config.rs`, `src/exec_run.rs`, `src/mcp_exec_tool.rs`, `tests/v08_exec_tool.rs` |
| VibeMap Native MVP (`prism map`) | DONE | `src/vibemap*.rs`, `docs/VIBEMAP.md`, `tests/v06_vibemap.rs` |
| MCP server (Python, legacy tools) | DONE | `tools/prism-mcp/server.py` (оставлен для совместимости) |
| Проверки | PASS | `cargo test --all-targets`, `scripts/verify.ps1` |

## 4. Фазы

### Phase 1 — Prism Shell MVP (Rust std, 1–2 итерации)
**Статус:** Poka-Yoke-фундамент готов (`--sandbox` guard, `E_TAINT_IMPLICIT`,
protected paths, `.prism_backup/` + `prism undo`); интерактивный `prism shell` остаётся
следующим шагом.

**Цель:** воспроизводимый интерактивный и пакетный сценарий для демо/отладки.

Команды Shell (псевдо-repl, префикс `:`; вне Shell — `prism shell [--exec <script>]`):
- `:load <file.prism>` / `:lib-dir <dir>` / `:mode full|compact`;
- `:check` → JSON diagnostics; `:build [-o out.rs]` → Rust + manifest;
- `:explain [--format markdown|json]`; `:audit --trace [--format ...]`;
- `:map [--format html|json|mermaid] [--out path]` (VibeMap Native);
- `:test` → `rustc --test` сгенерированного Rust + прогон (sandbox cwd);
- `:report [--out path]` → сводный Markdown/JSON (проверка + 22 правила + карта);
- `:history`, `:clear`, `:help`, `:quit`; пакетный режим читает команды из файла/stdio.

Требования:
- только `std`, без внешних крейтов; файлы `src/*.rs` ≤300 строк;
- stdout — только результат команды (JSON/Markdown/HTML), логи/подсказки — в stderr;
- exit codes 0/1/2 как у CLI; детерминированный вывод; никаких timestamp/random;
- запуск `:test` только в изолированной временной директории с `sandbox/` внутри;
- Windows-friendly UTF-8; drag-and-drop/двойной клик сохраняет совместимость.

Критерии приёмки: `prism shell --exec script` с `check → explain → map → test` даёт
PASS на `examples/accuracy.prism`; детерминизм вывода (два запуска байт-в-байт);
`cargo fmt/clippy/test` и `verify.ps1` PASS; `prism-v06.exe` пересобран.

### Phase 2 — Prism MCP v0.8 (stdio JSON-RPC + safe exec whitelist)
**Статус: DONE для OpenCode** — нативный std-сервер `prism-mcp.exe` (`src/mcp_json.rs`,
`src/mcp_exec.rs`, `src/mcp_tools.rs`, `src/mcp_map_tool.rs`, `src/mcp_server.rs`,
`docs/OPENCODE_MCP.md`): `initialize`/`tools/list`/`tools/call` для `prism_run`,
`prism_inspect_map` и `prism_exec_tool`. В v0.8 добавлен декларативный Safe-by-Default
белый список `prism-tools.json` (`src/exec_guard.rs`, `src/exec_config.rs`,
`src/exec_run.rs`, `src/mcp_exec_tool.rs`): stop-list (`rm`, `bash`, `powershell`, `curl` и др.),
очищенное окружение, sandbox cwd, таймаут 15 с и лимит stdout/stderr 64 КБ. Legacy
`tools/prism-mcp/server.py` остаётся для старых клиентов; дальнейшие расширения
(resources, batch) — опционально.

Новые/обновлённые tools (новые имена и схемы — в `tools/prism-mcp/README.md`):
| Tool | Вход | Выход (structuredContent) |
|---|---|---|
| `prism_check` | `source` или `path`, `lib_dir?`, `diag_mode?` | `{ok, functions, diagnostics[]}` |
| `prism_build` | `source`/`path`, `out_rs?`, `lib_dir?` | `{ok, rust, manifest?, diagnostics[]}` |
| `prism_explain` | `source`/`path`, `lib_dir?`, `format?` | `prism.explain/1` JSON или markdown |
| `prism_audit_trace` | `source`/`path`, `lib_dir?` | `prism.explain/1` JSON (22 правила, contracts, capabilities) |
| `prism_map` | `source`/`path`, `lib_dir?`, `format?: json|mermaid|html` | `prism.map/1` / mermaid / self-contained HTML |
| `prism_catalog` | `lib_dir?`, `compact?` | текст каталога |
| `prism_emit_gbnf` | — | GBNF |

Правила: новые tool-вызовы проходят существующий контракт ошибок (`-32602` на
неверные аргументы, tool result `isError:true` на ошибки компилятора), timeout ≤600 с,
stdout MCP остаётся чистым (newline-delimited JSON), большие HTML/JSON отчёты
ограничиваются разумным размером или отдаются как `resource_link`/`text` с явным лимитом.
MCP ресурсы (опционально): `prism://explain/latest`, `prism://map/latest`.

Критерии приёмки: `python tools/prism-mcp/test_server.py` PASS; smoke-вызовы всех
новых tools на `examples/accuracy.prism` и `fixtures/v04/lel_ok.prism --lib-dir stdlib`;
`prism_explain` возвращает 22 правила; `prism_map --format html` не содержит внешних URL.

### Phase 3 — VibeMap Native в Shell/MCP
- `:map` в Shell открывает/сохраняет HTML и печатает путь + SHA-256;
- MCP `prism_map` отдаёт JSON/Mermaid как structuredContent, HTML — как файл-артефакт
  (без авто-открытия браузера в headless-режиме);
- единый словарь узлов: `id = <module>::<fn>`, рёбра = deduplicated calls + `count`,
  цвета/бейджи = cap/loop/io; контракт схемы `prism.map/1` заморожен.

Критерии приёмки: одинаковый `prism.map/1` из CLI, Shell и MCP (байт-в-байт);
HTML не содержит `<script src=`, `http://`, `https://`, CDN; тесты на LEL-алиасы.

### Phase 4 — Агентный цикл и верификация
- Shell/MCP предоставляют единый сценарий `check → explain/audit → repair → build → test`
  с compact-диагностикой для LLM и полной — для человека;
- отчёты всегда показывают: capabilities, static vs runtime contracts, 22 правила,
  fuel/depth/fs limits, taint (`E_TAINT_PATH`);
- интеграция с моделями: внешний `llama-server` (не встроен в ядро), строгий
  `prism.gbnf`, LoRA GGUF адаптеры; eval-гейты Fixed Dev-18 / Holdout v0.5:
  сравнение с эталоном 7B c1500 (8/18 off, 7/18 compact, 3/3 adv, 9/26 holdout).

Критерии приёмки: сквозной smoke `prism shell --exec demo.script` и MCP-сессия
воспроизводят полный цикл; отчёты детерминированы; adversarial-тесты (fuel, depth,
fs limits, taint) PASS.

### Phase 5 — Релиз и эксплуатация
- `docs/SPEC_v0.6.md`, `docs/VIBEMAP.md`, `docs/ROADMAP_PRISM_SHELL_MCP.md`,
  `tools/prism-mcp/README.md` синхронизированы;
- `scripts/verify.ps1` расширяется проверками `explain`, `map`, MCP smoke;
- релизный бинарник `prism-v06.exe` + воспроизводимая сборка (`cargo build --release`);
- обратная совместимость: S-expression синтаксис не меняется; манифест schema `1.1`.

## 5. Безопасность и качество (инварианты)

1. **Никакого `unsafe`** в генерируемом Rust и ядре; forbidden: `std::process`, `std::net`
   в генерируемом коде; sandbox пути канонизируются, symlink-escape запрещён.
2. **Ресурсные потолки:** fuel `100_000` (function entry + loop entry + iteration),
   `max_call_depth = 64`, файл ≤1 MiB, суммарная запись ≤5 MiB, `read-file` >1 MiB → `""`.
3. **I/O taint:** `read-file` → данные непроверенные; запрещены в путях (`E_TAINT_PATH`)
   напрямую, через `let`, возвраты и аргументы вызовов (включая LEL).
4. **Детерминизм:** запрещены timestamp/random в отчётах; сортировка diagnostics и
   правил фиксирована; SHA-256 source/Rust/manifest.
5. **Секреты:** токены только в `.env`/внешнем хранилище, не в repo/логах/чате.
6. **Чистота stdout:** MCP/Shell stdout — только протокол/результат; логи в stderr.
7. **Лимит файлов:** `src/**/*.rs` ≤300 строк; zero external crates.

## 6. План проверок по фазам

| Фаза | Команды-гейты |
|---|---|
| P0 | `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --all-targets`, `scripts/verify.ps1` |
| P1 Shell | всё P0 + `prism shell --exec` smoke + детерминизм вывода + `verify.ps1` PASS |
| P2 MCP | `python tools/prism-mcp/test_server.py` + новые tool smoke + MCP stdout purity |
| P3 VibeMap | `prism map` HTML/JSON/Mermaid тесты + LEL-карта + отсутствие внешних URL |
| P4 Agent loop | Fixed Dev-18 off/compact, adversarial 3/3, Holdout v0.5; отчёты в `training/judge_results/` |
| P5 Release | `cargo build --release`, SHA-256, обновлённый README/SPEC, verify.ps1 22+/0 |

Статусы в отчётах: только `PASS` / `FAIL` / `BLOCKED` / `NOT RUN`.

## 7. Риски и меры

| Риск | Мера |
|---|---|
| Ломание старого API функций из-за `fuel: &mut u64` | версия v0.6, адаптация внешних eval-харнессов, сохранение синтаксиса S-expressions |
| Огромный HTML/JSON в MCP-ответе | явный лимит/запись в temp-файл + `resource_link`, не ломать stdio |
| Windows-кодировки/слэши в путях | UTF-8, `pathlib`/`std::path`, тесты на Windows |
| Sandbox escape / path traversal | канонизация, запрет symlink, `E_TAINT_PATH`, тесты adversarial |
| Нестабильность T=0 на llama-server | строго один активный клиент (serial), `--parallel 1`, фиксированный seed/температура 0 |
| Долгие eval на 3060 Ti | фиксированные бюджеты n_predict/ctx, ранний smoke, логи и таймауты |

## 8. Текущий фокус (2026-12-27)

- Phase 1 (оценка 14B v23): загрузка `SUMMARY_14B.md`, GGUF `c1200`/`c900` на 3060 Ti;
  `llama-server` ngl=38 + LoRA + `prism.gbnf`; Fixed Dev-18 (off/compact),
  adversarial 3/3, при хорошем темпе Holdout v0.5 (26) через `prism-v06.exe`.
- Параллельно: фикс конвертации `config-only base_model_cfg` внесён в
  `training/cloud/run_14b_and_shelve.sh`; этот roadmap зафиксирован в ветке
  `feat/compiler-hardening-v06`.

## 9. Изменения

- 2026-12-27: v0.6 hardening, Python backend, Poka-Yoke (`E_TAINT_IMPLICIT`, sandbox
  guard, backup/undo) и нативный `prism-mcp` для OpenCode (`docs/OPENCODE_MCP.md`).
- 2026-12-27: P0 done (v0.6 hardening + VibeMap Native MVP; P1–P5 запланированы).
- 2026-12-27: v0.8 `prism_exec_tool` + `exec_guard` (Safe-by-Default whitelist,
  `prism-tools.json`, stop-list, clean env, 15 s timeout, 64 KB output cap, tests v08).
