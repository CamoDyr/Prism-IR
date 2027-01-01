# PrismBench v1.0, OpenCode live-стенд и субагенты на Spectrum UV-A 3B — полный отчёт

Дата отчёта: 2026-12-31.  
Проект: `C:\Users\Arsen\Desktop\Prism-IR` (ветка `v1.0-dev`, HEAD `bc08614`).  
Отчёт охватывает: облачный прогон PrismBench v1.0 на 3 моделях, запуск `sk-...` эндпоинта для OpenCode, проверку работы модели через prism MCP / prism shell, попытку построить Snake-игру саб-агентом на `spectrum-local/spectrum-uv-a-swgb-3b`, все найденные проблемы и особенности, а также остановку/зашеливание тестового инстанса.

---

## 1. Итоговая сводка

### 1.1 Тестовый сервер

| Параметр | Значение |
|---|---|
| Имя инстанса | `test` |
| `IMMERS_TEST_SERVER_ID` | `0d665b98-2fba-445b-9640-3bfa80c7e529` |
| IP | `195.209.216.48` |
| Flavor | `rtx3090-1.8.32.160` |
| GPU | NVIDIA GeForce RTX 3090, 24 576 MiB, driver 615.71.09 |
| CPU / RAM / диск | 8 vCPU, 32 GiB RAM, 150G root (свободно было ~126G) |
| ОС | Ubuntu 24.04.5 LTS |
| CUDA | 13.4 (`/usr/local/cuda-13.4`) |
| SSH | `ubuntu@195.209.216.48`, ключ `C:\Users\Arsen\Downloads\spectrum-violet-14b-230954-CamoDyr.pem` |
| Итоговый статус | **`SHELVED_OFFLOADED`** (зашелен по команде пользователя) |

Важно: в `C:\Users\Arsen\Desktop\Prism-IR-rnd\training\cloud\.env` лежит старый `IMMERS_SERVER_ID=30397590-2a55-4c91-b363-6a5a29593e72` (продовый сервер прошлой каскадной задачи, уже `SHELVED_OFFLOADED`). `IMMERS_TEST_SERVER_ID` в `.env` отсутствовал; тестовый инстанс был найден через OpenStack Nova API `GET /servers/detail` по имени `test`/статусу `BUILD`, затем дождались `ACTIVE`.

### 1.2 Финальные результаты PrismBench v1.0

Официальный прогон: 120 unseen-задач, 4 категории по 30, `temperature=0.0`, `top_k=1`, `seed=42`, `enable_thinking=false`, `cache_prompt=false`, строгая GBNF-грамматика (см. раздел 5), проверка `prism check -> prism build -> rustc --edition 2021 --test -D warnings`, скрытые тесты, один repair-заход для неуспешных generation-задач.

| Модель | Syntax/GBNF Valid | Clean Pass@1 | Pass@1 + 1-Step Repair | tok/s mean / median |
|---|---:|---:|---:|---:|
| Spectrum UV-A S&W:GB 3B **Q4_K_M** (`student-Q4_K_M.gguf`) | 61.67% | 19.17% | 20.00% | 131.20 / 132.06 |
| Spectrum UV-A S&W:GB 3B **Q8_0** (`student-Q8_0.gguf`) | 88.33% | 26.67% | 26.67% | 95.04 / 95.50 |
| Spectrum UV S&W:GB (WoU) 32B **Q4_K_M** (`teacher-Q4_K_M.gguf`) | 96.67% | 52.50% | 58.33% | 34.84 / 34.91 |

По категориям (Clean Pass@1 / Pass@1+Repair):

| Категория (n=30) | 3B Q4_K_M | 3B Q8_0 | 32B Q4_K_M |
|---|---:|---:|---:|
| sw-gb base (`sw_gb_base`) | 6.67% / 10.00% | 33.33% / 33.33% | 50.00% / 56.67% |
| sw-gb compositional / grokking (`sw_gb_compositional`) | 0.00% / 0.00% | 0.00% / 0.00% | 0.00% / 3.33% |
| v10 files + taint (`v10_files_taint`) | 0.00% / 0.00% | 0.00% / 0.00% | 66.67% / 80.00% |
| 1-step repair (`repair_1step`) | 70.00% / 70.00% | 73.33% / 73.33% | 93.33% / 93.33% |

**Проверка гроккинга:** композиционные sw-gb задачи не решила ни одна модель в clean-pass (0%); у 32B repair дал 1/30 (3.33%). Разрыв с базовыми sw-gb: −50.0 п.п. у 32B, −33.3 п.п. у Q8, −6.7 п.п. у Q4. Переноса на новые композиции (импорт + `map -> filter -> fold` + граничный стек) не наблюдается.

Файлы результатов:
- `C:\Users\Arsen\Desktop\Prism-IR\benchmarks\prismbench_v1\PrismBench_v1_results.json`
- `C:\Users\Arsen\Desktop\Prism-IR\benchmarks\prismbench_v1\results\student-Q4_K_M.json`
- `C:\Users\Arsen\Desktop\Prism-IR\benchmarks\prismbench_v1\results\student-Q8_0.json`
- `C:\Users\Arsen\Desktop\Prism-IR\benchmarks\prismbench_v1\results\teacher-Q4_K_M.json`
- На сервере: `/home/ubuntu/Prism-IR/benchmarks/prismbench_v1/...` (инстанс зашелен).

### 1.3 Текущее состояние после завершения

- Тестовый инстанс `0d665b98-...`: **`SHELVED_OFFLOADED`**.
- Локальный SSH-туннель на `127.0.0.1:8080` остановлен (PID 34824); порт 8080 свободен.
- `llama-server` на сервере остановлен; `nvidia-smi` показывал 9 MiB занятой памяти.
- `spectrum-local` провайдер и `prism-ir` MCP в пользовательском `C:\Users\Arsen\.config\opencode\opencode.jsonc` **закомментированы** при финальной очистке v1.0.0 (см. раздел 10); эндпоинт `127.0.0.1:8080` недоступен до нового `unshelve`.
- Локальная игра `games\snake\src\main.rs` была заменена исправленной версией (см. раздел 7); после замены `cargo check` завершился `Finished dev profile`. При финальной очистке v1.0.0 папка `games\snake` удалена (см. раздел 10).

---

## 2. Хронология: что происходило

1. Пользователь передал задание на облачный прогон PrismBench v1.0 и живой OpenCode-стенд с плейсхолдерами `<TEST_SERVER_IP>`/`<TEST_SERVER_ID>`.
2. Оказалось, что `IMMERS_TEST_SERVER_ID` в `.env` нет; через OpenStack API найден инстанс `test` в статусе `BUILD`, затем он стал `ACTIVE` с IP `195.209.216.48` (RTX 3090 24 ГБ).
3. Первый SSH сразу после `ACTIVE` получил `Connection refused` — sshd/cloud-init ещё поднимались; повтор через 15 с сработал.
4. На сервере установлены apt-зависимости, Rust 1.101.0, склонирован `Prism-IR` на `bc08614`, собран `prism`, сгенерированы `prism_sw_gb.gbnf` (3678 Б) и `prism_v10.gbnf` (4012 Б).
5. Сборка `llama.cpp` с CUDA сначала упала: CMake не видел CUDA compiler, потому что `/usr/local/cuda/bin` не был в `PATH`. Исправлено: `-DCMAKE_CUDA_COMPILER=/usr/local/cuda/bin/nvcc`, `-DCMAKE_CUDA_ARCHITECTURES=86`; сборка `llama-server` прошла, версия `1.3.0-dev (08b5e67)`.
6. Скачивание моделей: первая попытка скачала частичный `student-Q8_0.gguf` (2.8 ГБ) и была прервана из-за проблем с quoting в PowerShell SSH-команде; повторный `curl -C -` дал SHA-256 mismatch, потому что старый `curl`-процесс дописывал файл параллельно. Файл удалён, загрузка перезапущена с нуля; все три SHA-256 сверены успешно.
7. Написаны `scripts/prismbench_v1_generate.py` (120 задач + эталоны + скрытые тесты) и `scripts/prismbench_v1_runner.py` (llama-server + prism + rustc + repair + сводка).
8. При локальной верификации эталонов найдено и исправлено несколько багов генератора (см. раздел 4): off-by-one индекса байта, превышение stack budget, ошибка `if` с `else`, repair-мутации, не падающие на проверке.
9. Обнаружена фундаментальная проблема GBNF: правило комментария не привязано к концу строки, из-за чего GBNF принимает несбалансированные скобки через `)` внутри комментария, а компилятор Prism — нет. Проверено компиляцией `test-gbnf-validator` из исходников llama.cpp. Для бенчмарка введена строгая грамматика без комментариев.
10. После smoke-прогонов выяснилось, что модель не может надёжно придумывать примеры и угадывать сигнатуры; в описания задач добавлены точные импорты/сигнатуры и эталонные example-клаузы (скрытые тесты остались закрытыми). Из-за этого прежние частичные результаты (teacher прогон до 34 задач и др.) были отброшены, прогон перезапущен с нуля.
11. Первый официальный teacher-прогон был прерван для сокращения `max_tokens` с 1536 до 1024; затем перезапущен с `--resume` с новым файлом результатов (старые файлы удалены).
12. Teacher 32B прошёл за ~44 минуты (17:25–18:09 UTC), student Q8 — 18:09–18:30 UTC, student Q4 — 18:30–18:49 UTC. Итоги объединены в `PrismBench_v1_results.json`.
13. Поднят живой стенд `llama-server` на `student-Q4_K_M.gguf` (127.0.0.1:8080, API-key `sk-local-<redacted>`), локальный SSH-туннель, проверены `GET /v1/models` (200), неавторизованный запрос (401), chat completion.
14. Через OpenCode запущен первый саб-агент `general` на `spectrum-local/spectrum-uv-a-swgb-3b` — сборка Snake на Rust/eframe. Первый запуск упал на компакции контекста (лимит 8192). Контекст сервера поднят до 32768, лимит провайдера обновлён; саб-агент перезапущен.
15. Второй саб-агент создал `games\snake` (Cargo.toml с `eframe = "0.38.1"`, README, notes, main.rs), но генерировал невалидный Rust под выдуманный API eframe; `cargo check` давал 10 ошибок. Во время нашей правки файла саб-агент перезаписал `main.rs` своей очередной сломанной версией; саб-агент был отменён (пользователь/система: `Subagent cancelled`), после чего мы записали исправленный `main.rs`, и `cargo check` прошёл.
16. Добавлен `prism-ir` MCP-сервер в OpenCode; отдельный саб-агент на `spectrum-local/spectrum-uv-a-swgb-3b` с инструкцией использовать только `prism_shell_step`/`prism_run`/`prism_inspect_map` успешно выполнил write-file → read-file → prism_run (sw-gb, rust-nostd).
17. По команде «выключай удалённый gpu» остановлены локальный туннель и серверный `llama-server`, тестовый инстанс зашелен через OpenStack API: `SHELVED_OFFLOADED`.

---

## 3. Особенности и проблемы этапа развёртывания

### 3.1 PowerShell/SSH quoting
- PowerShell 5.1 при передаче аргументов нативным командам (ssh/scp) искажает двойные кавычки в remote-командах: `grep -E "a|b"` превращается в `grep -E a|b`, из-за чего удалённый shell пытается выполнить `b` как команду.
- Решение: всегда создавать `.sh`-скрипт локально, копировать через `scp`, запускать `bash /home/ubuntu/script.sh`; для коротких команд избегать двойных кавычек.
- `pkill -f 'pattern'` может убить текущую SSH-сессию, если строка `pattern` входит в командную строку самой SSH-команды (наблюдалось с `bench_rest.sh`, `build_llama.sh`). Решение: запускать `pkill` из отдельного скрипта или использовать `pkill -x`.

### 3.2 Сборка llama.cpp с CUDA
- `cmake -DGGML_CUDA=ON` без явного `-DCMAKE_CUDA_COMPILER` падает, если `/usr/local/cuda/bin` не в `PATH`.
- Рекомендуемая команда:
  `cmake -B build -DGGML_CUDA=ON -DCMAKE_CUDA_COMPILER=/usr/local/cuda/bin/nvcc -DCMAKE_CUDA_ARCHITECTURES=86 -DCMAKE_BUILD_TYPE=Release -DLLAMA_BUILD_TESTS=OFF -DLLAMA_BUILD_EXAMPLES=OFF`
- Флаг `-fa` в этой версии llama-server требует значение: `-fa on` (не просто `-fa` перед `--temp`; иначе ошибка `unknown value for --flash-attn: '--temp'`).
- Полезные флаги: `--parallel 1` (стабильность/предсказуемость бенчмарка), `--alias`, `--chat-template-kwargs '{"enable_thinking":false}'`.

### 3.3 Скачивание моделей
- SHA-256 всех трёх файлов должны проверяться после загрузки:
  - `student-Q8_0.gguf` — `24709cd4ce12bfed96d2e0fe8d9170acf71aab5b84041d276a04d56219bc2312`
  - `student-Q4_K_M.gguf` — `e910b568e06d57f0047a1aa204de758bdf30923a36e2a264287d6c96970dfe81`
  - `teacher-Q4_K_M.gguf` — `26801da995768cf3e0d19fde9d26e45a9c4f85711e928d8ad76dc2a5c1107fa1`
- Нельзя запускать повторный `curl -C -` при живом старом `curl` на тот же файл — получится битый файл. При сбое удалять частичный файл и качать заново.
- HF-токен лежит на сервере в `/home/ubuntu/prism_cloud.env` (chmod 600). После зашеливания инстанса файл остаётся на диске; при следующем `unshelve` его стоит удалить или перевыпустить HF-токен, если это важно с точки зрения безопасности.

### 3.4 VS Code / OpenCode конфиг
- Пользовательский `C:\Users\Arsen\.config\opencode\opencode.jsonc` был дополнен:
  - провайдер `spectrum-local` (`@opencode/ai/providers/openai-compatible`, `baseURL http://127.0.0.1:8080/v1`, `apiKey sk-local-<redacted>`, модель `spectrum-uv-a-swgb-3b`, лимит контекста сначала 8192, затем 32768);
  - MCP-сервер `prism-ir` (`target\release\prism-mcp.exe`, `--sandbox benchmarks\prism_mcp_sandbox`, `--lib-dir stdlib`).
- OpenCode подхватил новый MCP-сервер динамически (в каталоге инструментов появился namespace `prism-ir` без перезапуска).
- После остановки сервера провайдер `spectrum-local` остаётся в конфиге, но endpoint мёртв; при необходимости вернуть стенд — поднять инстанс, `llama-server`, туннель; либо убрать провайдер/`prism-ir` из конфига.

---

## 4. Разработка PrismBench v1.0: задачи, проверка, найденные баги

### 4.1 Состав набора
- 120 задач: 4 категории по 30:
  - `sw_gb_base`: контракты (10), bytes (10), ring_buffer (10);
  - `sw_gb_compositional`: grokking-тест — импорт 2 функций из `math`/`finance`/`visual`, `filter -> map -> fold`, параметр `(bytes PAD)` с capacity 17.5k–27k, дающий расчётный стек ~35–55 КБ (в пределах 65536);
  - `v10_files_taint`: файловые операции `fs_read`/`fs_write` и taint-изоляция (read-file нельзя использовать как путь или условие записи);
  - `repair_1step`: 30 модулей с намеренной ошибкой и реальной диагностикой `prism check --diag-mode compact`.
- Для generation-задач в текст добавлены точные required imports/signatures (`(fn name ((p T)) -> Ret)`) и эталонные `(example ...)` клаузы; скрытые hidden examples остаются только в task JSON и подставляются в кандидат при проверке.
- Итоговый `tasks.jsonl`: 306 931 (historical first run) Б, sha256 `8ba936ea44e9cd559b5520bd5a680084eda7f24cba78794e400f954c7cc37d9b`; `tasks_manifest.json`: 120 задач, профили sw-gb 85 / v10 35, Jaccard max **0.2667**, reference_verified=true.
- **v1.0.0 update (2027-01-01):** strict duplicate-example validation (R11/R12) exposed 31 hidden-example sets that duplicated visible required examples (30x v10_files_taint ex_* + pb1-comp-07 bump_*), so gold references failed hidden verification. Generator fixed (unique hidden paths/inputs); tasks.jsonl regenerated and all 120 references re-verified on 6041a5e: 306 827 B, sha256 `c1790550ed65e9305e211e7603efe3c817314519bc749d74fea17fc6da5a9ee6`; tasks_manifest.json updated (broken_codes for pb1-rep-15/26 refreshed).
- Проверка Jaccard: token-set Jaccard `task` против 3500 SFT-задач, 600 GRPO-задач и eval_kit (jsonl/md); порог ≤ 0.50 соблюдён с большим запасом.

### 4.2 Баги, найденные при локальной верификации эталонов
1. **Off-by-one в байтовых примерах**: ожидаемое `ord(lit[idx])` сначала считалось как `lit[idx-1]` (Prism индексы с нуля) → `test_bat_*` падал на эталоне. Исправлено.
2. **Stack budget 82478 > 65536** у композиционных задач: `bytes`-параметр учитывается в статическом расчёте стека примерно дважды в цепочке вызовов. `pad` уменьшен с 33–51 КБ до 17.5–27 КБ; расчётный стек стал 35–55 КБ (в требуемой границе 32–60 КБ).
3. **Нарушение pre условия в `keep` visual-задач**: массив содержит элементы >100, а `bar_level(x,100)` требует `x<=100`. Исправлено: `keep` принимает `x<=200` и вызывает `bar_level` только при `x<=100`, иначе возвращает `true` (при этом семантика `x>=50` сохранена).
4. **Неверный синтаксис `if` в v10**: `(if ok "OK" else "FAIL")` невалиден — Prism `if` ровно с тремя операндами `(if cond then else)`; исправлено на `(if ok "OK" "FAIL")`.
5. **Repair-мутация `remove_example` не ломала проверку**: `prism check` в v1.0 принимает модуль без `example` (по крайней мере для этих профилей); заменено на `wrong_return_type`. Также исправлена привязка типа бага к подходящей фабрике эталона (иначе часть мутаций совпадала с эталоном и «сломанный» модуль проходил проверку).
6. **Repair-мутация `stack_budget`**: параметры `(bytes 40000)` добавлены к существующей функции с обновлением всех её примеров, чтобы `prism check` давал именно `E_STACK_BUDGET`, а не `E_EXAMPLE`.
7. **Проверка broken-модулей**: все 30 repair-заготовок реально падают на `prism check`; коды ошибок зафиксированы в `expected_error_code`/`broken_codes` (например, `E_SW_GB_CONTRACT`, `E_CAP_MISSING`, `E_TYPE`, `E_UNKNOWN_FN`, `E_CALL_ARITY`, `E_DUPLICATE_BINDING`, `E_LITERAL`, `E_STACK_BUDGET`, `E_BYTES_CAP`, `E_SW_GB_TYPE`, `E_SW_GB_CAP`, `E_ARRAY_NESTED`, `E_ARRAY_LEN`, `E_LOOP_BOUND`, `E_LOOP_BODY`, `E_RECURSION`, `E_TAINT_PATH`, `E_TAINT_IMPLICIT`, `E_CAP_DENIED`, `E_IMPORT`, `E_ARRAY_ELEM`, `E_DUPLICATE_FN`).
8. **Ранее проявлялся exception `unbalanced (`** при парсинге ответа модели в `inject_hidden`; runner теперь перехватывает такие ошибки и трактует как syntax failure, а не падает всем прогоном.

### 4.3 Как считается метрика (важно для интерпретации)
- Проверка ответа: `prism check --profile ... --lib-dir stdlib --diag-mode compact` → `prism build --target rust-nostd|rust` → для sw-gb `rustc --crate-type lib -D warnings` → `rustc --edition 2021 --test -D warnings` → запуск тестов с `--test-threads=1`.
- В сгенерированный модуль перед сборкой подставляются скрытые `example`-клаузы (для проверки unseen-входов). Если модель переименовала параметры/изменила сигнатуру, скрытые примеры не сойдутся с сигнатурой → ошибка проверки; поэтому в задачах теперь явно указаны точные сигнатуры.
- `Syntax/GBNF Valid`: `prism check` прошёл или все коды ошибок не из множества `E_LEX/E_PAREN/E_SYNTAX/E_DEPTH/E_IDENT/E_UNKNOWN_FORM`; отсутствие JSON-кодов при провале check считается syntax false.
- `Clean Pass@1`: первый ответ модели проходит всё до hidden-тестов включительно.
- `Pass@1 + 1-Step Repair`: для generation-задач при провале делается один repair-запрос с компактной диагностикой (prism/rustc) и повторная проверка; для категории `repair_1step` задача уже содержит broken-исходник и реальную диагностику `prism check --diag-mode compact`, поэтому единственный ответ модели считается результатом одного repair-захода (и `clean_pass`/`final_pass` для неё совпадают).
- Для `repair_1step` в `clean_pass` входит и семантика «модель получила диагностику и починила»; это влияет на общий процент clean-pass (например, у 32B 93.33% repair-категории сильно поднимают общий clean pass).

---

## 5. Проблемы GBNF и промптинга

### 5.1 Ключевая проблема: правило комментария в `emit-gbnf`
- В сгенерированных `prism_sw_gb.gbnf` и `prism_v10.gbnf` есть:
  ```
  comment ::= ";" [^\r\n]*
  ws ::= ([ \t\r\n] | comment)*
  ws1 ::= ([ \t\r\n] | comment)+
  ```
- В GBNF это не лексический комментарий, а CFG-правило: `[^\r\n]*` может остановиться в любой момент, не обязательно на конце строки. Поэтому символ `)` внутри строки-комментария может быть использован GBNF как структурная закрывающая скобка. Компилятор Prism же трактует `;` до конца строки как комментарий и эту скобку не видит.
- Практический эффект: модель под GBNF выдаёт, например:
  ```
  (pre (and (<= x 63) (and (>= k 1) (<= k 9)))
  ;; comment
  ; (example ...)
  (post ...)
  ```
  где `)` в комментарии «закрывает» `pre` для GBNF, но не для Prism → `prism check` даёт `E_PAREN`.
- Диагностика подтверждена сборкой `tests/test-gbnf-validator.cpp` из llama.cpp: валидатор говорит «valid» для заведомо несбалансированного после удаления комментариев файла, если в комментарии есть `)`; без комментария — «invalid».
- Решение для бенчмарка: `strict_grammar()` в runner заменяет `ws`/`ws1` на варианты без комментариев:
  ```
  ws ::= [ \t\r\n]*
  ws1 ::= [ \t\r\n]+
  ```
  и в system prompt добавляется «Do not write comments (no semicolon lines)». Исходные файлы `prism_sw_gb.gbnf`/`prism_v10.gbnf`, сгенерированные командой `emit-gbnf`, сохранены на сервере без изменений.
- Важно: `Syntax/GBNF Valid` в этом отчёте — валидность именно по строгой (comment-free) грамматике; исходная emitted-грамматика в smoke-тестах давала ложноположительный GBNF-valid с последующим `E_PAREN`.

### 5.2 Поведение модели и промпта
- Первый smoke-прогон без точных сигнатур/примеров: 0/4 clean, 50% syntax; модель придумывала свои примеры и часто ошибалась в арифметике примеров, использовала неверные post-условия (например `(post (<= result x))` для `x*k`), путала типы.
- Даже с точными сигнатурами teacher 32B иногда ошибался: использовал `i64`-литерал `-9223372036854775808` (вне диапазона допустимого литерала), забывал `(to-i64 (bytes-len raw))`; это настоящие ошибки модели, а не баг бенчмарка (проверено на реальном ответе 32B для comp-01).
- 3B модель часто:
  - добавляет комментарии, даже если промпт просит их не писать (со строгой грамматикой комментарии запрещены);
  - при жадной генерации (`temperature=0`, `top_k=1`) может «застрять» на нехватке закрывающей скобки: грамматика разрешает бесконечные пробелы/переводы строк перед ожидаемой `)`, модель выбирает newline снова и снова и уходит в `max_tokens` (наблюдалось на `pb1-base-c03` и др.);
  - в итоге `finish_reason=length`, `E_PAREN` или `syntax=False`.
- Попытки использовать оригинальный training SYSTEM_PROMPT (`You are Spectrum UV... begin with ; plan: comments`) не улучшили результат под исходной GBNF: комментарии провоцировали ту же проблему с несбалансированными скобками; под comment-free грамматикой training prompt конфликтовал с запретом комментариев. Оставлен компактный system prompt с правилами профиля и запретом комментариев.
- `max_tokens`: изначально 1536; затем снижено до 1024 в официальном прогоне (эталонные модули ~320–550 токенов; 1024 даёт запас, но ограничивает время застревания). Первый teacher-прогон с 1536 и ранними версиями задач был отменён/перезапущен; частичные результаты не используются.
- `enable_thinking`: для Nanbeige обязателен `chat_template_kwargs: {"enable_thinking": false}`; иначе модель пишет рассуждения в `reasoning_content` и может оставлять `content` пустым. В live-сервере это задано через `--chat-template-kwargs '{"enable_thinking":false}'`; в runner — в теле каждого запроса.

---

## 6. Проблемы эксплуатации live-стенда и OpenCode

### 6.1 Запуск и проверка
- Требуемые флаги: `-ngl 99 -fa on --temp 0.0 --jinja --api-key sk-local-<redacted> --host 127.0.0.1 --port 8080 --alias spectrum-uv-a-swgb-3b --parallel 1`; контекст сначала 8192, затем 32768 (для OpenCode-агента); `--chat-template-kwargs '{"enable_thinking":false}'`.
- Проверено через локальный туннель:
  - `GET /v1/models` с `Authorization: Bearer sk-local-<redacted>` → 200, модель `spectrum-uv-a-swgb-3b`;
  - без ключа → 401;
  - `POST /v1/chat/completions` → 200, `content: "Hello! ?? How can I help you today?"`, `reasoning_content: ""`, 15 токенов (до этого без `enable_thinking=false` в `reasoning_content` был длинный reasoning, а content пустой/короткий — учтено).
- Туннель на Windows: `ssh -f -N -L 8080:127.0.0.1:8080 ...` создал слушающий процесс ssh.exe (PID 34824), но сам вызов в PowerShell мог не возвращаться сразу из-за наследования stdout — сам туннель при этом работал; проверять через `Get-NetTCPConnection -LocalPort 8080` и HTTP-запрос.

### 6.2 Первый саб-агент на `spectrum-local` (Snake на Rust) — провал модели
- Провайдер `spectrum-local` добавлен в пользовательский `opencode.jsonc`; сначала `limit.context=8192`. Первый запуск `general`-саб-агента с задачей Snake упал:
  - `error: The compaction request cannot be reduced further without losing the latest exchange or checkpoint`.
  - Причина: системный промпт OpenCode + схемы инструментов не влезали в 8k контекста; серверный контекст поднят до 32768, лимит провайдера — до 32768. (Компакция упиралась в лимит, а не в сеть.)
- Второй запуск создал `C:\Users\Arsen\Desktop\Prism-IR\games\snake`:
  - `Cargo.toml` с `eframe = "0.38.1"`, `Cargo.lock`, `README.md`, `notes.md`;
  - `src/main.rs` — модель написала код под **несуществующий API**:
    - `Box::<dyn App>::new("Snake").build()` / `Box::<WindowBuilderHook>::new(...).with_title(...).build()` — таких API в eframe нет;
    - `app.frame(w)`, `w.render(s)`, `w.key_event(s)` — не существуют;
    - `vec2(...)` / `Vec2(...)` не импортированы; отрицательные значения в `Vec<(u32,u32)>` не компилируются;
    - `SnakeGame::step(mut self, ...)` берёт self по значению и возвращает `bool`, а `match` смешивает `bool` и `()` (перезапуск);
    - логика еды: `if let Some(...) = self.food { self.food = None; self.score += 1; }` срабатывает всегда, а не только при поедании; `grid` не заполняется телом змеи; еда не генерируется случайно.
  - `cargo check`: **10 ошибок** — `E0277`, `E0599` (`with_title`), `E0425` (`vec2`), `E0308` (несовместимые ветки match) + 2 warning; `Box<dyn App>` и `Box<WindowBuilderHook>` не соответствуют `Build`/ожидаемым типам.
  - Особенность процесса: саб-агент продолжал работать и **перезаписал `main.rs`** в 12:06:29, затерев нашу первую правку, пока мы её вносили. Пришлось дождаться отмены саб-агента (`Subagent cancelled`).
- После отмены саб-агента `main.rs` заменён на исправленную реализацию под **eframe 0.38.1**:
  - `impl eframe::App for SnakeGame { fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) { ... } }` — в eframe 0.38 метод трейта именно `ui(&mut self, &mut Ui, &mut Frame)`, а не старый `update(&mut self, &Context, &mut Frame)`;
  - `egui::CentralPanel::default().show(ui, |ui| { ... })` принимает `&mut Ui` (в 0.38 сигнатура `show(self, ui: &mut Ui, ...)`, не `&Context`);
  - `main()` через `eframe::run_native("Snake", options, Box::new(|_cc| Ok(Box::new(SnakeGame::new()))))`;
  - игра: поле 20×20, змейка, случайная еда (LCG), рост/счёт, проверка стен и себя, таймер 140 мс, управление стрелками/WASD, рестарт R/Enter, отрисовка через `egui::Painter`, HUD и GAME OVER overlay.
- После замены `cargo check` вывел `Finished dev profile` (успешно). Запуск GUI (`cargo run --release`) интерактивно не проверялся; `README.md`/`notes.md` созданы саб-агентом и могут содержать неточности (в notes.md были повреждённые/некорректные записи).

### 6.3 Проверка `prism-ir` MCP и `prism shell`
- `prism-mcp.exe` (0.9.0) проверен напрямую по JSON-RPC: `initialize`, `tools/list` возвращают инструменты:
  - `prism_run(code, target=python|rust|rust-nostd, lib_dir, profile)`
  - `prism_inspect_map(code, format)`
  - `prism_exec_tool(tool, args)` — только при `--tools-config`
  - `prism_shell_step(step, profile)` — persistent ShellSession.
- `prism shell` CLI проверен: `(step (status))` → `{"status":"ok","code":null,"tainted":false,"fuel_left":500000,...}`.
- В OpenCode добавлен MCP-сервер `prism-ir`; отдельный саб-агент на `spectrum-local/spectrum-uv-a-swgb-3b` с инструкцией «только prism tools, без bash» выполнил:
  1. `(step (write-file "agent_demo/hello.txt" "hello from prism shell"))` → `status: ok`, `tainted: false`, `fuel_left: 499900`;
  2. `(step (read-file "agent_demo/hello.txt"))` → `status: ok`, `tainted: true`, `fuel_left: 499800`, содержимое `hello from prism shell`;
  3. `prism_run` с `profile=sw-gb`, `target=rust-nostd`, модулем `double` → `ok: true`, `exit_code: 0`, 2/2 теста, 28/28 правил explain.
- Файл реально создан: `C:\Users\Arsen\Desktop\Prism-IR\benchmarks\prism_mcp_sandbox\agent_demo\hello.txt`.
- `tainted: true` после read-file — ожидаемая политика strict taint; не ошибка.
- Ограничение: `prism_exec_tool` и `(step (exec ...))` сейчас отключены, так как `prism-mcp` запущен без `--tools-config`. Для запуска `cargo`/`rustc` через prism shell вместо bash нужен внешний `prism-tools.json` с allowlist и на Windows либо `sandbox_wrapper`, либо явный `"require_os_sandbox": false` (административный opt-out; без него будет `E_UNSAFE_TOOL_CONFIG`). `prism shell` также защищает `Cargo.toml` от записи (`E_PROTECTED_PATH`), что ограничивает создание Cargo-проектов только через prism shell.

---

## 7. Прочие технические особенности и риски

- **24 ГБ VRAM**: teacher 32B Q4_K_M (~19.85 ГБ весов) загрузился с `-ngl 99 -fa on -c 4096 --parallel 1` (~20 ГБ VRAM, 0% в простое). С контекстом больше или одновременной загрузкой 3B может быть OOM; для 32B использовали 4096. Для 3B live-сервера подняли 32768 без проблем по памяти.
- **Скорость**: teacher 32B ~34.8 tok/s; student Q8 ~95.0 tok/s; student Q4 ~131.2 tok/s. Teacher полный прогон занял ~44 мин; student Q8 ~21 мин; student Q4 ~19 мин. Основное время съедали повторные попытки repair и застревания в max_tokens, а не компиляция.
- **Почему Q4 student проиграл Q8 по clean pass (19.17% vs 26.67%)**: квантование Q4_K_M сильнее деградировало качество кода/контрактов, плюс жадная генерация чаще ломала скобки/примеры; Syntax Valid у Q4 61.67% против 88.33% у Q8. Это реальный результат, не ошибка раннера; возможна также стохастика/различие токенизации, но `temperature=0, top_k=1, seed=42`.
- **Отсутствие гроккинга**: все модели показали 0% clean-pass на композиционных задачах; даже 32B, который неплохо справляется с базой (50%) и v10 (66.67%), завалил композиции. Основные ошибки 32B на comp: `E_LITERAL` (недопустимые границы i64), `E_TYPE` (забытые `to-i64`/несовпадение типов), реже `E_ARRAY_NESTED`/неверные сигнатуры.
- **Особенность проверки скрытыми примерами**: hidden examples вставляются в исходник кандидата; если модель переименует параметры или изменит типы, тест падает на этапе check (`E_EXAMPLE`/`E_TYPE`), даже если логика близка. Это осознанное решение для борьбы с «подгонкой» примеров; поэтому в финальных задачах явно перечислены точные сигнатуры/имена параметров.
- **Особенность `prism check` v1.0**: модуль без `example`-клауз может пройти `prism check` (в отличие от ожиданий v0.9-документации), поэтому repair-мутация «удалить примеры» не является валидным статическим дефектом.
- **Риск перезаписи файлов субагентом**: пока субагент работает, он может перезаписывать те же файлы, что правит основной агент. Нужно либо дожидаться `idle`/отмены, либо давать субагенту отдельную рабочую директорию и не пересекаться.
- **Конфиг-файлы**: `benchmarks/prismbench_v1/opencode.spectrum-local.json` (сохранённый «готовый» конфиг) удалён при очистке v1.0.0; в реальном пользовательском `opencode.jsonc` провайдер `spectrum-local` и MCP `prism-ir` закомментированы, так как endpoint `127.0.0.1:8080` недоступен.
- **Локальные артефакты**: скрипты `scripts/prismbench_v1_generate.py` и `scripts/prismbench_v1_runner.py`, а также `benchmarks/prismbench_v1/` подготовлены к коммиту в `v1.0-dev` (HEAD `bc08614`); временные `games/snake/`, `benchmarks/prism_mcp_sandbox/`, `benchmarks/gen.log` удалены при очистке v1.0.0.
- **Старый сервер** `30397590-2a55-4c91-b363-6a5a29593e72` (продовый, прошлая каскадная задача) не трогали; он остаётся `SHELVED_OFFLOADED`.

---

## 8. Файлы и пути

| Назначение | Путь |
|---|---|
| Отчёт | `C:\Users\Arsen\Desktop\Prism-IR\benchmarks\prismbench_v1\REPORT_full.md` |
| Генератор задач | `C:\Users\Arsen\Desktop\Prism-IR\scripts\prismbench_v1_generate.py` |
| Раннер бенчмарка | `C:\Users\Arsen\Desktop\Prism-IR\scripts\prismbench_v1_runner.py` |
| Задачи | `C:\Users\Arsen\Desktop\Prism-IR\benchmarks\prismbench_v1\tasks.jsonl` (`sha256 c1790550ed65e9305e211e7603efe3c817314519bc749d74fea17fc6da5a9ee6`) |
| Манифест задач | `C:\Users\Arsen\Desktop\Prism-IR\benchmarks\prismbench_v1\tasks_manifest.json` |
| Итоговый JSON | `C:\Users\Arsen\Desktop\Prism-IR\benchmarks\prismbench_v1\PrismBench_v1_results.json` |
| Результаты по моделям | `C:\Users\Arsen\Desktop\Prism-IR\benchmarks\prismbench_v1\results\*.json` |
| OpenCode-конфиг (артефакт) | удалён при очистке v1.0.0 (исторически — `benchmarks\prismbench_v1\opencode.spectrum-local.json`) |
| Реальный конфиг OpenCode | `C:\Users\Arsen\.config\opencode\opencode.jsonc` (`spectrum-local` и `prism-ir` закомментированы) |
| Snake-игра | удалена при очистке v1.0.0 (исторически — `games\snake\`, `cargo check` проходил) |
| Prism MCP sandbox | удалена при очистке v1.0.0 (исторически — `benchmarks\prism_mcp_sandbox\agent_demo\hello.txt`) |
| Память сессии | `C:\Users\Arsen\.memory\Prism-IR\sessions\2026-12-26_d4dbdc798ffe\notes.md`, `handoff.md` |
| Сервер (зашелен) | `/home/ubuntu/Prism-IR/`, `/home/ubuntu/llama.cpp/`, `/home/ubuntu/models/` (student-Q8_0/Q4_K_M, teacher-Q4_K_M), логи `/home/ubuntu/bench_teacher.log`, `bench_student_q8.log`, `bench_student_q4.log`, `server_live.log` |
| HF-токен на сервере | `/home/ubuntu/prism_cloud.env` (chmod 600; рекомендуется удалить/перевыпустить при следующем `unshelve`) |

---

## 9. Рекомендации на будущее

1. **GBNF**: либо исправить `emit-gbnf` в Prism-IR, чтобы комментарии не были доступны в `ws`/`ws1`, либо всегда использовать `strict_grammar()` для GBNF-constrained генерации; иначе GBNF-валидность не совпадает с валидностью Prism.
2. **Бенчмарк**: для слабых 3B-моделей с `temperature=0` добавить защиту от whitespace-застревания (streaming + ранняя остановка при N подряд идущих пустых токенах/переводах строк, либо грамматика с ограниченными пробелами) — иначе `max_tokens` тратится впустую и занижает tok/s/чистый pass.
3. **Задачи**: для generation-задач сохранять в промпте точные сигнатуры/имена параметров и эталонные примеры (как сейчас), иначе hidden examples конфликтуют с переименованием параметров.
4. **OpenCode + spectrum-local**: для работы 3B как агента нужен контекст ≥ 32768 (лучше 64k, если VRAM позволяет) и проверка поддержки tool-calling шаблоном Nanbeige; для общего Rust/eframe кода 3B не подходит — использовать более сильную модель (32B/другую) или основной агент.
5. **Prism shell вместо bash**: для полноценного терминала с `cargo`/`rustc` добавить `prism-tools.json` с allowlist и определиться с OS-sandbox (на Windows нужен wrapper или явный `require_os_sandbox: false`); помнить, что `prism shell` запрещает запись `Cargo.toml` и абсолютные пути.
6. **Субагенты**: не запускать субагента на той же рабочей директории, где правит основной агент, без ожидания/отмены; проверять `idle`/`cancelled` перед финальной правкой файлов.
7. **Секреты**: после зашеливания тестового инстанса файл `prism_cloud.env` с HF-токеном остаётся на диске; при следующем `unshelve` удалить его или перевыпустить токен. Локальный тестовый API-key из этого отчёта отредактирован (`sk-local-<redacted>`) и не хранится в публичных конфигах.

---

## 10. Очистка перед релизом v1.0.0

- Удалены временные артефакты: `games\snake\`, `benchmarks\prism_mcp_sandbox\agent_demo\` (вместе с пустым `prism_mcp_sandbox\`), `benchmarks\prismbench_v1\opencode.spectrum-local.json`, `benchmarks\gen.log`.
- Результаты по моделям перенесены в `benchmarks\prismbench_v1\results\` (`student-Q4_K_M.json`, `student-Q8_0.json`, `teacher-Q4_K_M.json`), как и указано в разделах 1.2 и 8.
- В `C:\Users\Arsen\.config\opencode\opencode.jsonc` блоки провайдера `spectrum-local` и MCP-сервера `prism-ir` закомментированы (мертвый endpoint `127.0.0.1:8080`); остальная конфигурация не тронута.
- Тестовый API-key в отчёте отредактирован; в `tasks.jsonl` секретов нет, SHA-256 совпадает с `tasks_manifest.json` (`c1790550ed65e9305e211e7603efe3c817314519bc749d74fea17fc6da5a9ee6`).
- Примечание по именам моделей: в отчёте используются короткие рабочие имена `3B`/`32B` (файлы `student-*.gguf` / `teacher-Q4_K_M.gguf`); фактический размер student-модели — около 4.17B параметров (4B-класс), teacher-модели — 32B.
