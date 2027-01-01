# Prism-IR — дерево проекта, история, проблемы и общий handoff

Дата: 2026-12-31  
Основной репозиторий: `C:\Users\Arsen\Desktop\Prism-IR`  
Текущая ветка: `v1.0-dev`, HEAD `b1145f6` (`release(v1.0.0): strict comment-free GBNF, multi-step prism_run file, PrismBench v1.0 results and docs`)  
Память проекта: `C:\Users\Arsen\.memory\Prism-IR\context.md`, `C:\Users\Arsen\.memory\Prism-IR\tasks.md`, заметки сессии `C:\Users\Arsen\.memory\Prism-IR\sessions\2026-12-26_d4dbdc798ffe\notes.md` и `handoff.md`.

---

## 1. Что такое Prism-IR

Prism-IR — AI-first компилируемый S-expression IR на Safe Rust (`#![forbid(unsafe_code)]`), с контрактами, capabilities/taint-анализом, детерминированными JSON-диагностиками, встроенными тестами из `(example ...)` и обученными моделями Spectrum UV/Spectrum Violet.

Профили:
- **v0.9** — базовый профиль (scalar types, `str`, файлы, LEL-импорты, bounded loops).
- **v1.0 `v10`** — расширенные скаляры (`u8/u16/u32/u64/i32/i64/f64/bool`), массивы `(arr T N)` 1D, `(bytes N)`, taint-изоляция, Rust/Python codegen.
- **v1.0 `sw-gb`** — `no_std`-подмножество Safe Rust для S&W:GB: только `cap none`, без `str`, `(bytes N)` + `b"..."`, скалярные массивы, явные контракты/examples, статический стек-бюджет 65536 байт, bounded loops, детерминированные ошибки `PrismError`.

Артефакты компилятора:
- `prism.exe` — CLI (`check`, `build`, `explain`, `audit`, `map`, `undo`, `catalog`, `emit-gbnf`, `shell`).
- `prism-mcp.exe` — MCP-сервер (JSON-RPC 2.0, stdio) с инструментами `prism_run`, `prism_inspect_map`, `prism_exec_tool`, `prism_shell_step`, `prism_undo`; версия сервера `1.0.0`.
- `prism shell` — персистентная sandbox-сессия с fuel/taint/snapshots; строгий taint по умолчанию.

---

## 2. Дерево репозитория (без `target/`, `.git/`, `.prism_backup/`)

```text
C:\Users\Arsen\Desktop\Prism-IR\
|-- audit/
|   |-- JUDGE_REPORT_V08.md
|   |-- JUDGE_REPORT_V09.md
|   `-- JUDGE_REPORT_V10.md
|-- benchmarks/
|   `-- prismbench_v1/                  # PrismBench v1.0 (120 unseen задач)
|       |-- results/                    # student-Q4_K_M.json, student-Q8_0.json, teacher-Q4_K_M.json
|       |-- PrismBench_v1_results.json  # сводная таблица/метрики
|       |-- REPORT_full.md              # полный отчёт по прогону/проблемам/истории
|       |-- tasks.jsonl                 # 120 задач (sha256 8ba936ea44e9cd559b5520bd5a680084eda7f24cba78794e400f954c7cc37d9b)
|       `-- tasks_manifest.json         # 4x30, Jaccard max 0.2667
|-- dist/                               # релизные сборки v0.4/v0.9, demo-видео, zips, SHA256SUMS
|-- docs/
|   |-- BENCHMARKS.md, IMPLEMENTATION_PLAN.md, OPENCODE_MCP.md
|   |-- ROADMAP_PRISM_SHELL_MCP.md, VIBEMAP.md, SKILL.nano.md, SKILL.standard.md
|   |-- SPEC_v0.1.md ... SPEC_v0.9.md, SPEC_v1.0.md
|   |-- TECHNICAL_REPORT_7B.md, TRAINING_REPORT.md
|   |-- prism.gbnf, prism_shell.gbnf, prism_shell_untrusted.gbnf, prism_think.gbnf
|   |-- prism-chat-template.jinja
|   `-- PROJECT_TREE_HISTORY_HANDOFF.md  # этот документ
|-- eval_kit/                           # PrismBench v0.9 протокол, harness, probes, redteam_arena, результаты
|-- examples/                           # accuracy.prism, action_notes.prism
|-- fixtures/                           # valid/, invalid/ (31), v04/ (LEL, invalid, libs)
|-- sandbox/                            # служебные файлы/отчётность verify
|-- scripts/
|   |-- prismbench_v1_generate.py       # генератор 120 unseen задач + эталонов
|   |-- prismbench_v1_runner.py         # раннер (llama-server, strict GBNF, hidden tests, repair, merge)
|   |-- train_cascade_uv_swbg.py        # каскадное обучение Spectrum UV (teacher 32B -> student 3B)
|   `-- verify.ps1                      # 22 проверки (fmt/clippy/test/0 deps/line limit/fixtures/eval_kit)
|-- src/                                # 148 Rust-файлов, все <= 300 строк, 0 внешних зависимостей
|   |-- bin/prism_mcp.rs
|   |-- main.rs, lib.rs, cli_support.rs
|   |-- lexer*.rs, parser*.rs, ast*.rs, literals.rs, diagnostics.rs
|   |-- types.rs, type_*.rs, calls.rs, loop_check.rs, taint.rs, rules.rs, security.rs
|   |-- codegen_*.rs, v10_cg_*.rs, v10_cg_runtime*.rs
|   |-- lel*.rs, catalog.rs, lib_*.rs, sha256.rs, manifest.rs
|   |-- explain*.rs, proof*.rs, vibemap*.rs, backup*.rs, interactive.rs
|   |-- gbnf.rs, v10_gbnf.rs, v10_*.rs (parser/check/expr/ops/stack/taint/profile/CLI)
|   |-- mcp_*.rs (server/json/schema/tools/run_exec/exec/exec_tool/sandbox/undo/schema)
|   |-- shell_*.rs (cli/exec/fs/gbnf/ops/parse/state/undo)
|   `-- exec_*.rs, fs_identity.rs, sandbox_guard.rs
|-- stdlib/                             # math.prism, finance.prism, visual.prism
|-- tests/                              # 29 Rust integration test файлов (~209 тестов)
|   |-- cli.rs, compiler.rs, diagnostics.rs
|   |-- v02_fs.rs ... v09_prism_shell.rs (v03..v09 regression/adversarial)
|   |-- v10_sw_gb_check.rs, v10_sw_gb_codegen.rs
|   |-- v10_gbnf_adversarial.rs         # регрессия comment-free GBNF + self-contained GBNF matcher
|   |-- v10_mcp_multistep.rs            # пошаговая сборка модуля через shell/prism_run file
|   `-- v10_adversarial_independent.rs, v10_redteam_r9/r10/r11.rs, v08_* hardening
|-- .gitattributes, .gitignore, Cargo.toml, Cargo.lock, LICENSE, README.md, SECURITY.md
```

Связанные каталоги вне репозитория:
- `C:\Users\Arsen\Desktop\Prism-IR-rnd\` — R&D-ветка/исторические тренировки, `training/`, `eval_kit/`, cloud-конфиги (не публиковать).
- `C:\Users\Arsen\Desktop\prism_outsource_sandbox\` — sandbox для внешних учителей/корпуса: `AGENT_TASK.md`, `validate_batch.py`, `bin/`, `stdlib/`, `workspace/`, `pilot/`, `corpus/`, `step2/`.
- `C:\Users\Arsen\Desktop\prism_outsource_sandbox\step2\` — контур Шага 2 (см. раздел 6).

---

## 3. История проекта (краткая хронология)

1. **v0.1–v0.4.1 (MVP → LEL → проверяемая арифметика)**  
   Лексер/парсер S-expression, JSON-диагностики с кодами/строками/подсказками, `prism check/build/explain/map/audit`, sandbox-файловые операции, LEL-библиотеки (`(lib ...)`, `(use ...)`), bounded loops, `checked_*` арифметика, `#![forbid(unsafe_code)]`, `scripts/verify.ps1`.

2. **v0.5–v0.8 (R&D, hardening, MCP, Prism shell)**  
   RFT/Think-эксперименты (7B/14B), Python backend, VibeMap, `prism-mcp` с `prism_run`/`prism_map`, whitelist `prism_exec_tool`, sandbox-границы, adversarial-раунды 5–11, `prism shell` с fuel/taint/snapshots, `prism_undo`.

3. **v0.9 (Spectrum Violet 14B v25)**  
   `eval_kit` PrismBench v0.9, red-team arena, публикация `spectrum-violet-14b-v25` и датасетов, релизный zip `Prism-IR-v0.9.0-windows-x64.zip`.

4. **v1.0-dev (S&W:GB + v10 профили, каскад UV)**  
   - Добавлены профили `v10` и `sw-gb`, `no_std` Rust codegen, массивы/`bytes`/casts/taint, статический stack budget, LEL `math/finance/visual`.
   - Каскад обучения: teacher `Qwen2.5-Coder-32B`-класса (WoU 32B) → student `Nanbeige/Nanbeige4.3-3B` (UV-A), SFT + GRPO, дистилляция; отчёт `docs/TRAINING_REPORT.md`.
   - Опубликованы private HF-репозитории: `CamoDyr/spectrum-uv-swgb-wou-32b-v1`, `CamoDyr/spectrum-uv-a-swgb-3b-v1`, датасет `CamoDyr/prism-uv-swgb-corpus-private`.
   - Исправления v1.0: `bc08614` (pad Nanbeige vocab), `335e1cd` (sanitize tied weights), `5bc4284` (llama-quantize order), `c585abc`/`cfa6b8f` (GPU cache/imatrix), `59059e2` (rustc discovery), `a6292b8` (Dataset wrap), `319281a` (relative paths verify), `2dbf626` (round 11 security).

5. **PrismBench v1.0 (2026-12-31)**  
   Создано 120 unseen-задач (4×30: sw_gb_base, sw_gb_compositional/grokking, v10_files_taint, repair_1step), Jaccard max 0.2667. Прогон на RTX 3090 24 ГБ (инстанс `0d665b98-2fba-445b-9640-3bfa80c7e529`): teacher 32B Q4_K_M, student Q8_0/Q4_K_M. Результаты в `benchmarks/prismbench_v1/PrismBench_v1_results.json`.

6. **Live OpenCode стенд и саб-агенты**  
   Поднимался `llama-server` (student-Q4_K_M, `127.0.0.1:8080`, API key `sk-local-spectrum-uv-2027`), SSH-туннель; проверены `/v1/models`, auth 401, chat completion (`enable_thinking=false`). Первый саб-агент (Snake на Rust/eframe) провалил API eframe, был отменён; MCP/prism-shell probe отдельным саб-агентом прошёл (write/read + `prism_run sw-gb/rust-nostd` 2/2 теста, 28/28 правил). GPU/инстанс зашелен по команде, порт свободен. Snake-папка удалена при чистке.

7. **Step 1 релиза v1.0.0 (коммит `b1145f6`)**  
   - GBNF: удалён неоднозначный `comment ::= ";" [^\r\n]*`; `ws ::= [ \t\r\n]*`, `ws1 ::= [ \t\r\n]+` во всех профилях; `docs/prism.gbnf` синхронизирован; регрессионные тесты `tests/v10_gbnf_adversarial.rs`.
   - `prism-mcp`: `prism_run` умеет `{"file":"module.prism"}` для пошаговой сборки/валидации файла без потери shell-состояния; путь резолвится общим `resolve_sandbox_path`; тесты `tests/v10_mcp_multistep.rs`.
   - Чистка: удалены `games/snake`, `benchmarks/prism_mcp_sandbox/agent_demo`, `benchmarks/prismbench_v1/opencode.spectrum-local.json`, `benchmarks/gen.log`; `README.md`, `docs/TRAINING_REPORT.md`, `docs/OPENCODE_MCP.md` обновлены до v1.0.0; в `~/.config/opencode/opencode.jsonc` провайдер `spectrum-local` и MCP `prism-ir` закомментированы.
   - Проверки: fmt/clippy чисто, 209 тестов, verify.ps1 22/22 PASS, release build; свежие бинарники в `prism_outsource_sandbox\bin\`.

8. **Step 2 (в работе, после `b1145f6`)**  
   Подготовлен DLP-контур в `prism_outsource_sandbox\step2` и запущены 3 учителя через PositionAPI для +2000 записей Targeted Turn Enhancement (см. раздел 6).

---

## 4. PrismBench v1.0 — итоговые метрики

120 unseen задач, `temperature=0`, `top_k=1`, `seed=42`, `enable_thinking=false`, strict comment-free GBNF, проверка `prism check -> prism build -> rustc --test` + hidden examples; один repair-заход для generation-задач.

| Модель | Syntax/GBNF Valid | Clean Pass@1 | Pass@1 + 1-Step Repair | tok/s (mean / median) |
|---|---:|---:|---:|---:|
| Spectrum UV-A S&W:GB 3B **Q4_K_M** (`student-Q4_K_M.gguf`) | 61.67% | 19.17% | 20.00% | 131.20 / 132.06 |
| Spectrum UV-A S&W:GB 3B **Q8_0** (`student-Q8_0.gguf`) | 88.33% | 26.67% | 26.67% | 95.04 / 95.50 |
| Spectrum UV S&W:GB (WoU) 32B **Q4_K_M** (`teacher-Q4_K_M.gguf`) | 96.67% | 52.50% | 58.33% | 34.84 / 34.91 |

По категориям (Clean Pass@1 / +Repair):
- `sw_gb_base` (30): Q4 6.67/10.00, Q8 33.33/33.33, 32B 50.00/56.67.
- `sw_gb_compositional` (гроккинг, 30): 0/0 у всех; у 32B repair 3.33%.
- `v10_files_taint` (30): Q4 0/0, Q8 0/0, 32B 66.67/80.00.
- `repair_1step` (30): Q4 70.00, Q8 73.33, 32B 93.33.

Гроккинг: чистого переноса на новые композиции нет (0% clean pass у всех; разрыв с base −50 п.п. у 32B, −33.3 п.п. у Q8, −6.7 п.п. у Q4).

---

## 5. Проблемы и ошибки (собранные по истории)

### 5.1 GBNF
- **Неоднозначный `comment` в `emit-gbnf`:** правило `comment ::= ";" [^\r\n]*` в llama.cpp GBNF не привязано к концу строки; `)` внутри комментария могла «закрыть» выражение для сэмплера, а Prism-лексер удалял комментарий до EOL → `E_PAREN`. Подтверждено `test-gbnf-validator` из llama.cpp.
- **Исправление (Step 1):** все профили (`v09`, `v10`, `sw-gb`) стали comment-free: `ws ::= [ \t\r\n]*`, `ws1 ::= [ \t\r\n]+`, правило `comment` удалено. Добавлены регрессионные тесты, проверяющие, что старая грамматика принимала `; )`, новая — отклоняет, а валидные модули без комментариев принимает. Для генерации запрещены `;`-комментарии.
- **Whitespace-застревание 3B:** при `temperature=0`/`top_k=1` модель могла бесконечно выбирать пробелы/переводы строк перед `)` и упираться в `max_tokens` (`finish_reason=length`); грамматика разрешала неограниченный whitespace. В бенчмарке это влияло на syntax/токены.

### 5.2 Данные/генератор и промптинг
- Off-by-one в байтовых примерах (`ord(lit[idx])` vs `lit[idx-1]`).
- Stack budget 82478 > 65536 у композиционных задач (bytes-параметр считается примерно дважды) → pad уменьшен до 17.5–27 КБ, стек 35–55 КБ.
- Нарушение `pre` в visual `keep` для массива с элементами >100 → guard `if x<=100`.
- Неверный `if ... else` в v10 (Prism `if` ровно 3 операнда).
- Repair-мутация `remove_example` не ломала `prism check` v1.0 → заменена на `wrong_return_type`; подбор фабрики под баг; `stack_budget`-мутация с обновлением примеров.
- Модели плохо придумывали сигнатуры/примеры → в текст generation-задач добавлены точные `Required exact imports/signatures` и эталонные `(example ...)`; hidden examples остались закрытыми.
- `unbalanced (` при парсинге ответа → runner ловит как syntax failure.
- `enable_thinking` у Nanbeige: без `chat_template_kwargs={"enable_thinking":false}` reasoning уходит в `reasoning_content`/content пустой; в live-сервере — `--chat-template-kwargs '{"enable_thinking":false}'`.
- `max_tokens`: 1536 → 1024 в официальном прогоне (эталоны ~320–550 токенов).

### 5.3 Облако/сервер/инструменты
- PowerShell 5.1 искажает двойные кавычки в remote SSH-командах → использовать `.sh`-файлы через `scp` + `bash script.sh`; `pkill -f pattern` может убить текущую SSH-сессию.
- `llama.cpp` CUDA: CMake не видит `nvcc` без `-DCMAKE_CUDA_COMPILER=/usr/local/cuda/bin/nvcc`; флаг `-fa` требует значения (`-fa on`).
- Загрузка моделей: оборванный `curl`, параллельный `curl -C -` → SHA-256 mismatch; удалить частичный файл и качать заново; все SHA-256 сверены.
- 24 ГБ VRAM: 32B Q4_K_M (~19.85 ГБ) помещается при `-ngl 99 -fa on -c 4096 --parallel 1`; 3B live — до `-c 32768`.
- OpenCode compaction: при контексте 8192 саб-агент падал на компакции → лимит поднят до 32768.
- saб-агент Snake: выдуманный API eframe 0.38 (`Box<dyn App>`, `WindowBuilderHook`, `vec2`, `w.render`, смешение `bool`/`()`), 10 ошибок `cargo check`; перезаписывал `main.rs` поверх правок главного агента. Урок: не работать в одной папке с активным саб-агентом; дожидаться `idle`/отмены.
- `prism shell`: `read-file`/`run-ir` ставят `tainted=true`; после этого `write-file`/`append-file` блокируются `E_SESSION_TAINT`, `reset-taint` моделью запрещён. Решение Step 1: `prism_run({"file":...})` валидирует файл модуля, не меняя taint shell; `write-file`/`append-file` позволяют пошагово собирать модуль.
- `prism_exec_tool`/`(step (exec ...))` отключены без `--tools-config`; на Windows нужен allowlist и политика OS-sandbox (`sandbox_wrapper` или явный `require_os_sandbox:false`). `prism shell` защищает `Cargo.toml` (`E_PROTECTED_PATH`) и не пускает абсолютные пути/`..`.
- `prism check` v1.0: модуль без `example` может пройти check (в отличие от ожиданий v0.9-документации) — учтено в repair-мутациях.

### 5.4 Безопасность/секреты
- На зашеленном тестовом сервере остаётся `/home/ubuntu/prism_cloud.env` (HF-токен) — удалить/перевыпустить при следующем `unshelve`.
- В `C:\Users\Arsen\.config\opencode\opencode.jsonc` мёртвые `spectrum-local` и `prism-ir` закомментированы; тестовый ключ `sk-local-spectrum-uv-2027` не является секретом, но в отчётах/бенчмарках вычищен.
- Step 2 DLP: учителям запрещено читать `.env`, `training\cloud\*`, `Prism-IR\src\*`, пути `C:\Users\...`, IP/токены; в записи не допускаются пути/IP/токены/упоминания провайдеров; распределение по моделям пишется только в локальный `corpus\private_audit_summary.json` (никогда не загружается на HF).

---

## 6. Handoff: текущее состояние и следующие шаги

### 6.1 Сделано
- [x] GBNF comment-free во всех профилях + регрессионные тесты.
- [x] `prism-mcp` версии `1.0.0`; `prism_run` с `file`-режимом; пошаговая сборка и валидация модуля через `prism_shell_step` + `prism_run` проверена тестами.
- [x] Чистка репозитория от временных игр/песочницы/секретов; документация v1.0.0 (`README.md`, `docs/TRAINING_REPORT.md`, `docs/OPENCODE_MCP.md`), PrismBench v1.0 артефакты в репозитории.
- [x] Полная проверка Step 1: `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --all-targets` (209 тестов), `scripts/verify.ps1` (22/22 PASS), `cargo build --release`; `prism.exe`/`prism-mcp.exe` обновлены в `prism_outsource_sandbox\bin\`.
- [x] Коммит Step 1: `b1145f6` в `v1.0-dev` (не запушен; `main` не тронут, мерж в `main` отложен до завершения Step 2).
- [x] Тестовый GPU-инстанс `0d665b98-2fba-445b-9640-3bfa80c7e529` (`195.209.216.48`) зашелен (`SHELVED_OFFLOADED`), туннель и `llama-server` остановлены; старый продовый `30397590-2a55-4c91-b363-6a5a29593e72` не трогался.
- [~] Step 2: подготовлен контур `prism_outsource_sandbox\step2\` (`SPEC.md`, `validate_step2.py`, `reference_tasks.json`, `finalize_step2.py`) и запущены 3 учителя PositionAPI:
  - Opus (`positionapi/claude-opus-5-5#high`) → 800 записей (450 `hybrid_compositional`, 350 `hybrid_v10_files_taint`);
  - Astra (`positionapi/gpt-6.3-astra#high`) → 800 записей (500 `student_recovery`, 300 `mcp_multistep`);
  - Fable (`positionapi/claude-fable-5.2#high`) → 400 записей (250 `boundary_contract`, 150 `anti_loop_non_thinking`).
  Ожидаемые выходы: `step2\opus\step2_opus.jsonl`, `step2\astra\step2_astra.jsonl`, `step2\fable\step2_fable.jsonl`.

### 6.2 Что осталось
- [ ] Дождаться завершения 3 учителей Step 2 и проверить, что каждый файл проходит `py -3.12 step2\validate_step2.py <file>` с 0 ошибок и нужными квотами (800/800/400, ID уникальны).
- [ ] Запустить `py -3.12 step2\finalize_step2.py --upload`:
  - повторно валидирует 2000 записей (DLP, Jaccard ≤0.45, live prism/rustc);
  - объединяет `spectrum_uv_sft_3500.jsonl` + 2000 → `corpus\spectrum_uv_sft_5500.jsonl`;
  - обновляет `corpus\corpus_manifest.json` (SHA-256, counts, step2 metadata);
  - обновляет локальный `corpus\private_audit_summary.json` (не загружается на HF);
  - проверяет private-статус `CamoDyr/prism-uv-swgb-corpus-private` и загружает `spectrum_uv_sft_5500.jsonl` + `corpus_manifest.json`.
- [ ] После успешного Step 2: запушить `v1.0-dev` в `origin`, затем (по готовности) мерж в `main`; обновить memory/notes/handoff.
- [ ] При следующем `unshelve` тестового инстанса удалить/перевыпустить `/home/ubuntu/prism_cloud.env`.
- [ ] Опционально: настроить `prism-tools.json` allowlist + Windows sandbox policy для `prism_exec_tool`/shell `exec`; проверить, что в `~/.config/opencode/opencode.jsonc` закомментированные блоки не мешают.

### 6.3 Полезные команды
```powershell
# Репозиторий Prism-IR
cd C:\Users\Arsen\Desktop\Prism-IR
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
powershell -ExecutionPolicy Bypass -File scripts\verify.ps1
cargo build --release

# Step 2 валидация / финализация
cd C:\Users\Arsen\Desktop\prism_outsource_sandbox
py -3.12 step2\validate_step2.py step2\opus\step2_opus.jsonl
py -3.12 step2\validate_step2.py step2\astra\step2_astra.jsonl
py -3.12 step2\validate_step2.py step2\fable\step2_fable.jsonl
py -3.12 step2\finalize_step2.py --upload
```

---

## 7. Notes / Tasks — что где лежит в памяти

- `C:\Users\Arsen\.memory\Prism-IR\context.md` — постоянный контекст проекта (не редактировать; предложения только в handoff).
- `C:\Users\Arsen\.memory\Prism-IR\tasks.md` — долгий список задач/экспериментов (история v0.5–v1.0, RFT/GRPO, 7B/14B, v24/v25; текущие пункты Step 1/Step 2 отражены в notes/handoff).
- `C:\Users\Arsen\.memory\Prism-IR\sessions\2026-12-26_d4dbdc798ffe\notes.md` — полный снимок текущей сессии: PrismBench v1.0, GBNF-баг, live-стенд, саб-агенты, остановка GPU, Step 1 коммит, запуск Step 2.
- `C:\Users\Arsen\.memory\Prism-IR\sessions\2026-12-26_d4dbdc798ffe\handoff.md` — handoff предыдущего этапа; актуальные детали Step 1/2 — в notes.md и этом документе.
- Документы репозитория: `README.md` (v1.0.0), `docs/TRAINING_REPORT.md` (каскад/модели/бенчмарк), `docs/OPENCODE_MCP.md` (MCP v1.0.0), `benchmarks/prismbench_v1/REPORT_full.md` (полный отчёт по прогону и проблемам).

### Краткий срез задач (актуальный)
- [x] PrismBench v1.0 (120 unseen задач, 3 модели, Jaccard ≤0.50, hidden tests, repair) — готово, результаты сохранены.
- [x] Проверка prism MCP/prism shell саб-агентом — готово (write/read + prism_run).
- [x] Остановка удалённого GPU и shelve тестового инстанса — готово.
- [x] Step 1: GBNF fix, prism-mcp multi-step, чистка, документация v1.0.0, коммит `b1145f6` — готово.
- [~] Step 2: 3 учителя PositionAPI (Opus/Astra/Fable) генерируют +2000 записей — в работе.
- [ ] Step 2: финальная валидация 2000, merge 5500, manifest, приватная загрузка HF — ожидает учителей.
- [ ] После Step 2: push `v1.0-dev`, обновление моделей/релиз, мерж в `main` (отложен).


---

## 8. ??????????: Step 2 ????????

- ??? 3 ??????? PositionAPI ????????? ?????????: Opus 800 (`step2\opus\step2_opus.jsonl`), Astra 800 (`step2\astra\step2_astra.jsonl`), Fable 400 (`step2\fable\step2_fable.jsonl`).
- ??????????? live-????????? ???? 2000 ??????? ????? ?????? `prism_outsource_sandbox\bin\prism.exe` + `rustc --edition 2021 --test -D warnings` ??????: 800/800, 800/800, 400/400, failed=0.
- `step2\finalize_step2.py --skip-validate --upload` ?????????: `corpus\spectrum_uv_sft_5500.jsonl` (5500 ???????, 12 022 790 B, sha256 `66ac1f680cd0eb239271b3bb42e45d5d42aff5add4f2f2bc76cf44bd11c9dca0`, max Jaccard 0.1972, DLP leaks 0); `corpus\corpus_manifest.json` ????????; ????????? `corpus\private_audit_summary.json` ???????? (?? HF ?? ???????????).
- ????????? HF-??????????? `CamoDyr/prism-uv-swgb-corpus-private`: ????????? `spectrum_uv_sft_5500.jsonl` ? ??????????? `corpus_manifest.json`; remote commit `62b6f34ecb6290ad8b4b6fa7e9ec6d17c57ae869`, private-?????? ??????????? ??/????? ????????. Remote files ???????? `spectrum_uv_sft_5500.jsonl`, `corpus_manifest.json`, `spectrum_uv_sft_3500.jsonl`, `distilled_sft.jsonl` ? ??.
- ????????: push `v1.0-dev` (HEAD `b1145f6`) ? ??????????? ???? ? `main` ????? ???????? ???????; ??? ????????? unshelve ????????? ???????? ???????/????????????? `/home/ubuntu/prism_cloud.env`.
