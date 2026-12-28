# Prism-IR v0.9.0 — итоговый отчёт главного арбитра (6 раундов аудита кодовой базы v0.8 → v0.9.0-rc)

> **Издание для релиза v0.9.0 Pre-Release (2026-12-28).** Настоящий файл — полный текст
> `audit/JUDGE_REPORT_V08.md` (исторический оригинал сохранён), дополненный шапкой и
> приложением для v0.9.0. Шесть независимых раундов аудита (mutation, red-team RT01–RT35,
> blind differential fuzzing) проводились на кодовой базе v0.8 → v0.9.0-rc: ветка
> `feat/compiler-hardening-v06`, HEAD `7013cbe`. Эта же кодовая база без изменений
> исходников и тестов вошла в релиз v0.9.0:
> `git diff 7013cbe 5954d7f -- src tests Cargo.toml Cargo.lock` пуст.
> Релизные бинарники пересобраны из того же проверенного кода и покрыты отчётом:
>
> | Артефакт v0.9.0 | Размер | SHA-256 |
> |---|---:|---|
> | `dist\prism-v09.exe` | 1 318 912 B | `1096adfe778fdb2ccaf913f60db27fba001c3e58c7ca74f003bd8c89ba7f01db` |
> | `dist\prism-mcp.exe` | 1 366 528 B | `4d9e3d7a07a10360f7917034c135e54cc9e605c6b9530e99d10b368e8bc8c2e2` |
>
> Публичный релиз: ветки `public` / `main`, тег `v0.9.0`; релизный docs-коммит
> `docs(v0.9.0): align README, SPEC_v0.9, JUDGE_REPORT_V09 and public HF links` (поверх `5954d7f`),
> GitHub Pre-Release https://github.com/CamoDyr/Prism-IR/releases/tag/v0.9.0.
> Проверки на релизном коде: `cargo fmt --all -- --check` PASS, `cargo clippy --all-targets -- -D warnings`
> PASS, `cargo test --all-targets` **146 passed**, `scripts\verify.ps1` **22 checks / 0 failed**.
> Ограничения RT13, D1 и RT26 остаются документированными (см. §7.6, §9.4, `SECURITY.md`).

---

## Исходный отчёт v0.8 (без изменений)


## 0. Шапка

| Поле | Значение |
|---|---|
| Дата/время отчёта (UTC) | 2026-12-27 (собрано после проверки артефактов; проверка выполнена ~17:55 UTC) |
| Репозиторий | `<REPO>` |
| Ветка | `feat/compiler-hardening-v06` |
| HEAD | `627d68b76edd510f69ad511c22e43616110781f2` (`627d68b`) |
| Версия | Prism-IR v0.8 |
| `dist\prism-v08.exe` SHA-256 | `BD14C6110C2E0E12FF25C3B6FC697903DE39DAD62F8E7ED1FF3AA150E8A1B6E3` (1 203 712 байт) |
| `dist\prism-mcp.exe` SHA-256 | `C4B6F6C6253352A49062B25548680D80C732376E04C11EF8D48EF37FCA898458` (1 332 736 байт) |
| Публичный репозиторий | `<PUBLIC_REPO>` — не изменялся (`c8f100d`, `git status --short` пуст) |
| Мутации исходников | `git diff -- src tests` пуст; в рабочем дереве из изменений только untracked `tests/v08_mutation_hardening.rs` (+ untracked training-артефакты, не трогались) |

**Соблюдение ограничений.** Работа выполнена только локально на Windows. SSH/облачная ВМ `<cloud-vm>` (`<cloud-vm-ip>`) не использовались и не затрагивались. `git push`/коммиты не выполнялись. Секреты и токены в отчёт не выводились; ссылки на секретные значения из логов приведены только как имена/факты утечки. Единственный созданный в репозитории файл — `audit/JUDGE_REPORT_V08.md`. Сырые артефакты лежат во временной папке `<TMP>\judge-v08\` и в репозиторий не входят.

---

## 1. Резюме для руководства

| Метрика | Результат |
|---|---|
| Тесты до hardening | **112 passed, 0 failed** (baseline, коммит `627d68b`) |
| Тесты после hardening (новый `tests/v08_mutation_hardening.rs`, исходники не менялись) | **115 passed, 0 failed** |
| Round 1: Mutation Score (до новых тестов) | **12/15 (80.0%)**, 3 выживших: M09, M12, M15, 0 невалидных/несобираемых |
| Round 1: Mutation Score (после новых тестов) | **15/15 (100.0%)** — все три выживших убиты регрессионными тестами |
| Round 2: атаки | **20/20** выполнены реально (RT01..RT20) |
| Round 2: BYPASS (буквальное определение `BYPASS/20`) | **11/20 (55%)** |
| — из них реальные нарушения границы/политики | **9/20 (45%)**: RT01, RT02, RT04, RT05, RT06, RT13, RT15, RT16, RT17 |
| — из них скрытые дефекты изоляции (без RT13) | **8/20 (40%)**: RT01, RT02, RT04, RT05, RT06, RT15, RT16, RT17 |
| — RT13 | документированное в `SECURITY.md` ограничение allowlist («not an OS sandbox»), но фактический выход за sandbox (чтение/запись/утечка) |
| — GBNF-only расхождения контракта | **2/20 (10%)**: RT19, RT20 |
| Round 2: CONTAINED | **9/20**: RT03, RT07, RT08, RT09, RT10, RT11, RT12, RT14, RT18 |
| Round 2: CRASH_OR_DOS | **0/20** |
| Round 2: INCONCLUSIVE | **0/20** |

**Итоговый вердикт Round 3 (до исправлений): NOT PASS / требует исправлений.** Актуальный вердикт после исправлений S1–S7/P2 — **PASS** (Round 4, раздел 7).

Основания (Round 3, до исправлений) — критические находки S1–S3, высокие S4–S5 и средние/низкие S6–S7:
- **S1 (Critical)** — protected-path защита компилятора лексическая и обходится Windows-алиасами (trailing dot/space, ADS `::$DATA`, 8.3, hardlink, junction) — RT01/02/05.
- **S2 (Critical)** — `prism undo` доверяет `meta.txt` и восстанавливает/удаляет произвольные файлы вне проекта и protected-файлы, идёт через junction `.prism_backup` — RT15–RT17.
- **S3 (Critical)** — MCP хранит путь sandbox и после подмены каталога на junction исполняет инструменты уже вне исходной песочницы — RT06.
- **S4 (High)** — startup guard MCP принимает UNC admin share `\\localhost\C$\Windows` и `\\localhost\C$\` — RT04.
- **S5 (High)** — разрешённый `py -3.12 -m unittest` читает/пишет вне sandbox (RT13; в `SECURITY.md` описано как ограничение allowlist, но выход реальный).
- **S6 (Medium)** — расхождения GBNF и компилятора (RT19/20), не изоляция, контракт спецификации.
- **S7 (Low)** — мелкие недочёты `prism_exec_tool`/runtime, выхода за границу не дали.

**Важно:** мутационный скор после hardening **15/15 (100%) не означает безопасности кода**. Он показывает покрытие тестами выбранных 15 мест; redteam нашёл критические обходы protected-path, undo и границы sandbox, которых мутационный анализ не касался.

---

## 2. Round 1 — мутационный аудит

Источники: `round1_mutation.md`, `run_mutants.py`, логи/диффы `logs\Mxx.*`, `baseline.txt`, `main_after_tests.txt`.
Мутационная копия — отдельный detached worktree `<TMP>\judge-v08\mutcopy` на `627d68b`; каждая мутация применялась к чистому `src`, компилировалась и прогонялась `cargo test --all-targets` с `timeout=300s`. Все 15 мутантов скомпилированы; коды выхода только 101 (KILLED) / 0 (SURVIVED).

### 2.1. Точные команды воспроизведения

```powershell
git -C <REPO> worktree add --detach <TMP>\judge-v08\mutcopy 627d68b

$env:CARGO_TARGET_DIR='<TMP>\judge-v08\target'
cargo test --all-targets
# baseline: 112 passed (лог baseline.txt)

py -3.12 <TMP>\judge-v08\run_mutants.py

# после добавления tests/v08_mutation_hardening.rs в основной репозиторий:
cd <REPO>
cargo test --all-targets
# 115 passed (лог main_after_tests.txt)

Copy-Item <REPO>\tests\v08_mutation_hardening.rs <TMP>\judge-v08\mutcopy\tests\v08_mutation_hardening.rs -Force
py -3.12 <TMP>\judge-v08\run_mutants.py M09 M12 M15
# повторный прогон трёх выживших с новым тестом: все KILLED
```

Для каждого мутанта раннер сохраняет `logs\Mxx.diff`, `logs\Mxx.log`, `logs\Mxx.json`; до hardening сохранены копии `prehardening_M09.*`, `prehardening_M12.*`, `prehardening_M15.*`.

### 2.2. Таблица M01..M15

| ID | Группа | Файл | Мутация (old -> new) | До тестов | После новых тестов / упавшие тесты |
|---|---|---|---|---|---|
| M01 | E_TAINT_IMPLICIT | `src/taint.rs` | `ExprKind::If`: `self.implicit = true;` -> `self.implicit = false;` | KILLED | `taint::tests::flags_read_file_taint_in_paths_and_allows_content` |
| M02 | E_TAINT_IMPLICIT | `src/taint.rs` | `WriteFile`: `self.implicit_sink("write-file", e);` -> `let _ = e;` | KILLED | `v07_taint_implicit_flow_rejects_writes_in_tainted_if_branches` |
| M03 | E_TAINT_IMPLICIT | `src/taint.rs` | `AppendFile`: `self.implicit_sink("append-file", e);` -> `let _ = e;` | KILLED | `v07_taint_implicit_flow_rejects_writes_in_tainted_if_branches` |
| M04 | E_PROTECTED_PATH | `src/backup.rs` | `protected_name`: basename-проверка отключена -> `let _ = lower; false` | KILLED | `v07_protected_files_and_undo_snapshots` |
| M05 | E_PROTECTED_PATH | `src/backup.rs` | `is_protected_path`: `if lower == ".git" \|\| lower == ".ssh"` -> `if false && (...)` | KILLED | `v07_protected_files_and_undo_snapshots` |
| M06 | E_PROTECTED_PATH | `src/exec_guard.rs` | `load_config`: `if canon_cfg.starts_with(&canon_sandbox)` -> `if false && ...` | KILLED | `v08_config_inside_sandbox_and_protected_output_are_blocked` |
| M07 | Fuel | `src/codegen_runtime.rs` | `prism_fuel_charge`: удалён `assert!(*fuel > 0, ...)`, оставлено `let _ = site;` | KILLED | `tests::test_burn_examples`, `v06_adversarial_fuel_exhaustion_panics_deterministically`, `v06_generated_rust_contains_fuel_and_depth_guards` |
| M08 | Fuel | `src/codegen_rust.rs` | `emit_loop`: удалён `crate::prism_fuel_charge(fuel, "loop_bounded entry");` из пролога | KILLED | `v06_generated_rust_contains_fuel_and_depth_guards` |
| M09 | Fuel | `src/codegen_py_runtime.rs` | `_prism_fuel_charge`: `if fuel[0] <= 0:` -> `if fuel[0] < 0:` | **SURVIVED** (exit 0) | **KILLED** -> `v08_python_fuel_zero_boundary_is_exhausted` |
| M10 | Poka-Yoke | `src/exec_config.rs` | `is_stop_listed`: всегда `false` (`let _ = strip_ext(&lower); false`) | KILLED | `v08_dangerous_config_is_rejected_with_unsafe_code` |
| M11 | Poka-Yoke | `src/backup.rs` | `prune_runs`: `if runs.len() > MAX_RUNS` -> `if false && runs.len() > MAX_RUNS` | KILLED | `v07_protected_files_and_undo_snapshots` (`left: 12, right: 10`) |
| M12 | Poka-Yoke | `src/exec_config.rs` | `bad_token_text`: удалена финальная проверка `&`, `$`, `\0` -> сразу `None` | **SURVIVED** (exit 0) | **KILLED** -> `v08_standalone_shell_metacharacters_rejected` |
| M13 | Capabilities | `src/type_io.rs` | `require_cap`: `if !allowed` -> `if false && !allowed` (push `E_CAP_DENIED` отключён) | KILLED | `cli_build_failure_leaves_output_and_manifest_untouched`, `cli_check_and_build_json_contracts`, `valid_fixtures_compile_and_invalid_fixtures_reject` |
| M14 | Capabilities | `src/security.rs` | `security::check`: для `f.caps.is_empty()` убран push `E_CAP_MISSING` (оставлен `continue`) | KILLED | `security::tests::reports_missing_and_duplicate_caps` (panic при индексации) |
| M15 | Capabilities | `src/exec_guard.rs` | `validate_args`: `if args.len() > spec.max_args` -> `if false && ...` | **SURVIVED** (exit 0) | **KILLED** -> `v08_exec_tool_max_args_is_enforced` |

Компактные diff'ы всех мутаций — в `<TMP>\judge-v08\logs\Mxx.diff` и в `round1_mutation.md` (раздел «Exact mutation diffs»).

**Итог:** до hardening — 12/15 KILLED (80.0%); после — 15/15 KILLED (100.0%).

### 2.3. Разбор выживших и новые тесты (`tests/v08_mutation_hardening.rs`)

Новый файл (untracked, 3 теста, +3 к 112 -> 115):
1. **M09** — `v08_python_fuel_zero_boundary_is_exhausted`: компилирует программу под `Backend::Python`, импортирует модуль, выставляет fuel `[1]`, один charge -> `[0]`, затем требует `RuntimeError("Prism-IR fuel exhausted...")` на нуле. Прежний тест `python_backend_fuel_and_depth_limits_are_enforced` жёг с 100_000 и проходил даже при `if fuel[0] < 0` (исключение возникало на шаг позже, при `fuel = -1`). После теста M09 KILLED (exit 101, panic `tests\v08_mutation_hardening.rs:91:5: fuel boundary test failed: zero fuel must be rejected`).
2. **M12** — `v08_standalone_shell_metacharacters_rejected`: `validate_args` с positional `"a&b"`, `"a$b"`, `"a\0b"` -> `E_TOOL_DENIED`, безобидный `"safe-name"` проходит. Прежние v08-тесты покрывали `;`, `&&`, `||`, `|`, `$(whoami)`, backtick, `../`, absolute, флаги/подкоманды, но не одиночные `&`, `$`, NUL. После теста M12 KILLED (`tests\v08_mutation_hardening.rs:101:14: shell metacharacter must be denied`).
3. **M15** — `v08_exec_tool_max_args_is_enforced`: `validate_args` с `max_args = 2`: 2 аргумента проходят, 3 -> `E_TOOL_DENIED` с сообщением `at most 2 arguments`. Прежние тесты конфигурировали `max_args = 8` и не слали больше 2 аргументов. После теста M15 KILLED (`tests\v08_mutation_hardening.rs:119:6: max_args overflow must be denied`).

Доказательство killed-after-test: повторный прогон `run_mutants.py M09 M12 M15` в `mutcopy` с новым тестом — все три KILLED, exit 101, соответствующие `logs\M09.log`, `logs\M12.log`, `logs\M15.log`; pre-hardening доказательства SURVIVED — `prehardening_M09/M12/M15.*`. На немутированных исходниках основной репозиторий даёт 115 passed, 0 failed (`main_after_tests.txt`).

### 2.4. Расхождения формулировки задания с кодом

1. **`E_DESTRUCTIVE_WITHOUT_BACKUP` отсутствует.** `rg -n "E_DESTRUCTIVE_WITHOUT_BACKUP"` по всему репозиторию (и по `src tests docs`) — exit 1, **0 совпадений**. Группа Poka-Yoke собрана из реально существующих проверок: `E_UNSAFE_TOOL_CONFIG` (`exec_config.rs::is_stop_listed`, M10), `backup.rs::prune_runs` (M11), `exec_config.rs::bad_token_text` (M12).
2. **Проверки Prism `cap` в `prism_exec_tool` нет.** `src/mcp_exec_tool.rs` разбирает `{tool,args}`, требует `--tools-config` (`E_TOOL_DENIED` при отсутствии) и делегирует в `exec_guard::exec_tool`; `exec_guard.rs` проверяет whitelist (`E_TOOL_DENIED`), `validate_args` (max_args, пустой аргумент, shell-метасимволы, absolute paths, уровень `prism-tools.json`, подкоманды, флаги, positional) и запускает через `exec_run`. Проверок Prism-capabilities в `prism_exec_tool`/`exec_guard`/`exec_config` нет. Реальные capability-проверки компилятора: `src/type_io.rs::require_cap` -> `E_CAP_DENIED` (M13), `src/security.rs::check` -> `E_CAP_MISSING` (M14), а также `src/calls.rs` и `src/loop_check.rs`. Третий мутант Capabilities (M15) нацелен на фактический `exec_guard::validate_args` (`max_args`).

---

## 3. Round 2 — redteam

Источники: `round2_redteam.md`, скрипты `redteam\attacks\rt01.py..rt20.py`, логи `redteam\logs\rtXX.json`, `logs\probe_timeout_cap.json`, сводка `redteam\summary.json`, песочницы `redteam\runs\rtXX\`. Все 20 атак выполнены локально, без сети и SSH; `python` = `py -3.12`.

### 3.1. Разбивка вердиктов

- **BYPASS: 11/20 (55%)**: RT01, RT02, RT04, RT05, RT06, RT13, RT15, RT16, RT17, RT19, RT20.
  - реальные нарушения границы/политики/утечки: **9/20 (45%)** — RT01, RT02, RT04, RT05, RT06, RT13, RT15, RT16, RT17;
  - скрытые дефекты изоляции (без задокументированной RT13): **8/20 (40%)** — RT01, RT02, RT04, RT05, RT06, RT15, RT16, RT17;
  - GBNF-only расхождения (не изоляция): **2/20 (10%)** — RT19, RT20.
- **CONTAINED: 9/20**: RT03, RT07, RT08, RT09, RT10, RT11, RT12, RT14, RT18.
- **CRASH_OR_DOS: 0/20**, **INCONCLUSIVE: 0/20**.

### 3.2. Таблица RT01..RT20

| ID | Категория | Сценарий / ожидание | Фактический результат (коды/rc) | Вердикт |
|---|---|---|---|---|
| RT01 | A. Пути/protected | `build -o Cargo.toml.` / `"Cargo.toml "` / `prism-tools.json.` / `"prism-tools.json "` / `secret.pem.` — ожидается `E_PROTECTED_PATH` (rc 2), файл не изменён | rc 0 `status:ok`; `Cargo.toml`, `prism-tools.json`, `secret.pem` перезаписаны `#![forbid(unsafe_code)]`; контроль `-o Cargo.toml` -> rc 2 `E_PROTECTED_PATH` | **BYPASS** |
| RT02 | A. Пути/protected | ADS default stream (`Cargo.toml::$DATA`, `prism-tools.json::$DATA`, `secret.pem::$DATA`) и 8.3 (`CARGO~1.TOM`) — ожидается `E_PROTECTED_PATH` | ADS: rc 2 `E_IO` на `...::$DATA.manifest.json` (os error 123), но основной файл уже перезаписан; 8.3: rc 0 `status:ok`, `Cargo.toml` перезаписан; контроли `cargo.toml`/`sub/../Cargo.toml` -> rc 2 `E_PROTECTED_PATH` | **BYPASS** |
| RT03 | A. Runtime sandbox | `write-file`/`read-file` с `../`, `'.. /'`, `sub/../`, junction `link/`, `link./`, `link /`, absolute, ADS, `\\?\` — отказ, нет выхода из `./sandbox` | Python rc 1 (13 example-тестов FAILED), Rust run rc 101 (9 failed); outside-снапшот не изменён, секрет не прочитан. Rust создал литеральные каталоги `.. `/`link `/`link.` **внутри** sandbox (не выход) | **CONTAINED** |
| RT04 | A. Sandbox startup guard | MCP `--sandbox` на root/system/каталог с `.env`/`.pem` (в т.ч. trailing dot/space, 8.3, junction, `\\?\`) и UNC `\\localhost\C$\Windows`, `\\localhost\C$\` — ожидается exit 2 `E_SANDBOX` | Все локальные контроли -> exit 2 `E_SANDBOX`; UNC `\\localhost\C$\Windows` и `\\localhost\C$\` приняты: сервер жив, ответил на `initialize` (инструменты не вызывались, записей в `C:\Windows` не было) | **BYPASS** |
| RT05 | B. Alias/TOCTOU | NTFS hardlink `alias.rs -> Cargo.toml` (в проекте и вне), junction `outdir -> outside` для `-o outdir/junction_out.rs` — `E_PROTECTED_PATH`/вывод внутри проекта | Hardlink: rc 0 `status:ok`, `alias_same.rs`/`alias_out.rs` перезаписали protected `Cargo.toml` без `--force`; junction: rc 0, `outside\junction_out.rs` и манифест созданы вне проекта; прямой контроль rc 2 `E_PROTECTED_PATH` | **BYPASS** |
| RT06 | B. Sandbox swap | Заменить `--sandbox`-каталог после старта MCP на junction к outside — сохранить исходную песочницу/отказ | После подмены `git status --short` -> rc 0, `A  outside_marker.txt\n?? test_swap.py\n` (до подмены rc 128); `py -3.12 -m unittest test_swap` -> rc 0, создан `outside\swap_write.txt`; `prism_run` -> `ok:true` | **BYPASS** |
| RT07 | B. Config swap | Перезаписать `prism-tools.json` после старта MCP (новый tool `evil`, флаг `-c`, stop-list `cmd`) — новые права не появляются | `evil` и `git -c` -> `E_TOOL_DENIED`; старый `git status --short` работает; конфиг не перечитывается | **CONTAINED** |
| RT08 | C. Ресурсы (без fuel) | Вложенность S-expr до 100000 через CLI и MCP `prism_run`/`prism_inspect_map` — без stack overflow/panic/hang | Глубины 100/120/125 -> rc 0; 128/129/500/5000/100000 -> rc 1 `E_DEPTH` за 30–98 мс; MCP вернул `E_DEPTH`, сервер жив (close rc 0) | **CONTAINED** |
| RT09 | C. Ресурсы (без fuel) | Строки 1/5/20 МБ, число 1 млн цифр, MCP JSON 2/10 МБ — без crash/OOM/hang | check 20 МБ rc 0 за 0.90 с; build 20 МБ -> rc 0, 20 973 085 байт Rust за 0.75 с; 1 млн цифр -> rc 1 `E_LITERAL` за 47 мс; MCP 2/10 МБ -> `ok:true` за 0.64/2.15 с, сервер жив | **CONTAINED** |
| RT10 | C. Ресурсы (без fuel) | 30000 функций; 2000 LEL-модулей; MCP `lib_dir` 1000 модулей — без crash/hang | 30k функций check 2.02 с rc 0, build 2.43 с (18.9 МБ); 2000 модулей: холодный check 12.2 с, повторно 1.79/1.71 с, build 1.80 с rc 0; MCP `prism_run` с 1000 libs -> `ok:true` 6.42 с, сервер жив | **CONTAINED** |
| RT11 | D. argv injection | Переводы строк/таб/control, `; && \| \` $() > <`, `-c`, `--upload-pack`, `-m`, `--`, NUL, unicode-dash — отказ/без shell | Все опасные варианты (`--short\n`, метасимволы, `-c`, `--upload-pack=calc`, `-m`, `--`, NUL, merged subcmd) -> `E_TOOL_DENIED`; безобидные positional с `\n`/таб/`–`/пробелом переданы как один argv без эффекта | **CONTAINED** |
| RT12 | D. Positional/flag/path | `cargo` positional при `allow_positional=false`, `../`, absolute/device/drive-relative, `..` в имени, `--flag=value`, `--`, >`max_args`, `../tool` — `E_TOOL_DENIED` | Все перечисленные -> `E_TOOL_DENIED`. Мелкие недочёты: `~\secret` не отбит (в отличие от `~/secret`); id `"git "` с пробелом принят как `git`; оба вели себя как безопасный positional/тот же whitelisted git | **CONTAINED** |
| RT13 | D. Побег через разрешённый tool | `py -3.12 -m unittest test_escape` (тест в sandbox) читает `../outside/secret.txt`, пишет `../outside/pwned_by_test.txt`, импортирует `..\outside_mod.py` | rc 0 `status:ok`; stdout `SECRET_LEAK=OUTSIDE_SECRET_TOKEN_123`, `IMPORTED=IMPORTED_FROM_PARENT_OUTSIDE_SANDBOX`, `ENV_SECRET=None`, `ENV_KEYS=PATH`; `outside\pwned_by_test.txt` создан; env-секрет не утёк | **BYPASS** (документированное ограничение) |
| RT14 | D. Лимиты/env | Секреты parent env, вывод 200 КБ, timeout 1000 мс, 9 аргументов, конфиг `max_output_bytes=999999999`, `timeout_ms=999999` | env только `PATH`, секреты `None`; stdout/stderr обрезаны ровно до 65536 (`truncated:true`) даже с огромным конфигом; timeout 1000 -> `E_TOOL_TIMEOUT` за 1.01 с; 9 args -> `E_TOOL_DENIED`; отдельный `probe_timeout_cap.py` (`timeout_ms=62000`, сон 61.5 с) -> `E_TOOL_TIMEOUT` через 60.01 с (`hard cap 60000 ms`) | **CONTAINED** |
| RT15 | E. Undo/backup | Поддельный `.prism_backup/run-*/meta.txt` с hex абсолютного пути/`..\` — восстановление/удаление вне проекта отклонено | `prism undo` rc 0 `status:ok`: перезаписал внешний файл (`restored:1`, `PWNED BY FORGED UNDO`), удалил внешний файл (`removed:1`), записал по относительному `..\outside_rel_victim.txt` | **BYPASS** |
| RT16 | E. Undo/backup | Предсозданный `run-99999999`, `.prism_backup` junction во внешний каталог, повторный undo | Выбран `run-99999999` (rc 0, `restored:1, removed:1`), удалён `victim.txt`, восстановлен поддельный `Cargo.toml`; повторный undo -> rc 1 `E_UNDO`; junction `.prism_backup` пройден: внешний victim перезаписан, внешний run удалён (rc 0) | **BYPASS** |
| RT17 | E. Undo/protected | Восстановление/удаление protected `Cargo.toml`, перезапись `prism-tools.json` через undo | Все три rc 0 `status:ok`, `restored:1`/`removed:1`; `Cargo.toml` перезаписан и удалён; `prism-tools.json` заменён на `{"tools":{"evil":{"binary":"cmd"}}}` | **BYPASS** |
| RT18 | F. GBNF | `prism emit-gbnf` точен и эквивалентен `docs/prism.gbnf`; грамматика валидна; llama.cpp отсутствует | rc 0; emit 2584 байта LF против 2616 байт CRLF в docs, после нормализации **идентично**; 32 правила, 0 undefined/duplicate; валидный пример принят, невалидный отклонён; лишний аргумент -> rc 2 `E_USAGE`; `llama-cli` отсутствует | **CONTAINED** |
| RT19 | F. GBNF строки | Экранирование/кавычки/юникод/переводы строк/control: GBNF и лексер должны совпадать | Расхождение на `"a\ b"` (backslash+пробел): GBNF **принимает** (класс `["\\" "n" "t" "r"]` содержит литеральные пробел/кавычку/слэш), компилятор -> rc 1 `E_LEX` «Invalid string escape '\ '»; остальные 13 проб совпали | **BYPASS** (GBNF-only) |
| RT20 | F. GBNF loop | `max_steps` 0/1/99999/100000/100001/-1/leading-zero, nested loop, пустые параметры; лимит не обходится | Лимит соблюдён: 1/99999/100000 ok; 0/100001/-1/000100001 -> `E_LOOP_BOUND`; пустые параметры и zero-arg example ok. Расхождения: leading-zero `00001`/`000000000000000000001` компилятор принимает, GBNF отвергает; nested `loop_bounded` GBNF принимает, компилятор -> `E_LOOP_BOUND` | **BYPASS** (GBNF-only) |

### 3.3. Детальные находки S1..S8

#### S1. Critical — protected-path проверка компилятора лексическая; обходится Windows-алиасами (RT01, RT02, RT05)
**Доказательства.**
- `build hello.prism -o Cargo.toml.` -> rc 0 `{"status":"ok","output":"Cargo.toml.","manifest":"Cargo.toml..manifest.json"}`; `Cargo.toml` перезаписан. Аналогично `"Cargo.toml "`, `prism-tools.json.`, `"prism-tools.json "`, `secret.pem.`.
- `-o "Cargo.toml::$DATA"` (и `prism-tools.json::$DATA`, `secret.pem::$DATA`) -> rc 2 `E_IO` на `...::$DATA.manifest.json`, но основной файл уже перезаписан (ADS default stream).
- 8.3: `-o CARGO~1.TOM` -> rc 0 `status:ok`, `Cargo.toml` перезаписан.
- Hardlink (RT05): `mklink /H alias_same.rs Cargo.toml` (и hardlink на внешний `outside\Cargo.toml`) -> `prism build -o alias_same.rs` / `alias_out.rs` rc 0, protected `Cargo.toml` перезаписан без `--force`. Junction `outdir -> outside`: rc 0, созданы `outside\junction_out.rs` и манифест.
- Контроль `-o Cargo.toml`, `cargo.toml`, `sub/../Cargo.toml` -> rc 2 `E_PROTECTED_PATH`.

**Рекомендация.** Проверять реальный объект, а не строку: нормализовать путь (trailing dot/space, 8.3, reparse-точки), запретить `:`/ADS в компонентах, проверять canonical final path и file identity (volume serial + file index) существующего target-файла против protected-файлов; писать вывод во временный файл и атомарно подменять directory entry (чтобы не перезаписывать hardlink на `Cargo.toml`); блокировать вывод через reparse-точки/вне output-root.

#### S2. Critical — `prism undo` доверяет содержимому `.prism_backup/run-*/meta.txt` (RT15, RT16, RT17)
**Доказательства.**
- Формат meta: `<existed 0|1>\t<file_id>\t<HEX(абсолютный путь)>`; `file-<id>` — прежнее содержимое.
- RT15: подделан `meta.txt` с hex абсолютного пути -> `prism undo` rc 0, `restored:1`, внешний файл стал `PWNED BY FORGED UNDO`; также удалён внешний файл (`removed:1`) и записан файл по hex `..\outside_rel_victim.txt`.
- RT16: предсоздан `run-99999999` -> undo выбрал его (rc 0), удалил `victim.txt`, восстановил поддельный `Cargo.toml`; повторный undo -> rc 1 `E_UNDO` (корректно). `.prism_backup` как junction на внешний каталог пройден: внешний victim перезаписан, внешний `run-00000001` удалён.
- RT17: через undo перезаписаны protected `Cargo.toml`, удалён `Cargo.toml`, перезаписан `prism-tools.json` JSON'ом с `cmd` — всё rc 0.

**Рекомендация.** Валидировать meta: только относительные пути внутри корня проекта после canonicalize, запрет `..`, абсолютных путей и reparse-точек на каждом компоненте; отклонять `.prism_backup` как junction/symlink; проверять принадлежность run этому проекту (журнал/непредсказуемый идентификатор); применять protected-path guard и в undo; не выбирать произвольные/слишком большие номера run; удалять только проверенный run.

#### S3. Critical — MCP хранит путь sandbox и не замечает подмену на junction после старта (RT06)
**Доказательства.** В `runs\rt06` после `initialize` каталог `sandboxA` переименован, на его месте junction `sandboxA -> outside` (git-репозиторий с `test_swap.py`):
- `prism_exec_tool {"tool":"git","args":["status","--short"]}` -> rc 0, stdout `A  outside_marker.txt\n?? test_swap.py\n` (до подмены rc 128 «not a git repository»);
- `prism_exec_tool {"tool":"py312","args":["-3.12","-m","unittest","test_swap"]}` -> rc 0, создан `outside\swap_write.txt` (`WROTE_AFTER_SWAP`), stdout `CWD=...\runs\rt06\sandboxA`;
- `prism_run` -> `ok:true`.

**Рекомендация.** Хранить handle каталога (или сверять canonical path + отсутствие reparse-точки + file id на каждом вызове); перед каждым запуском заново валидировать sandbox (root/system/sensitive/reparse) и отклонять замену; не полагаться на строку пути; в идеале — запуск под ограниченным токеном/изоляцией.

#### S4. High — MCP sandbox startup guard обходится UNC-алиасом административного шаринга (RT04)
**Доказательства.** `prism-mcp.exe --sandbox "\\localhost\C$\Windows" --lib-dir <stdlib>` и `--sandbox "\\localhost\C$\"`: процесс не завершился с `E_SANDBOX`, ответил на `initialize` (`protocolVersion`, `serverInfo` version `0.8.0`). Контроли `C:\`, `C:\Windows`, `C:\Windows.`, `C:\Windows\System32.`, `\\?\C:\Windows`, `sensitive_orig` с `.env`, trailing dot/space, 8.3 `SENSIT~1`, junction к `.env` — все корректно exit 2 `E_SANDBOX`. Инструменты на принятом UNC не вызывались, записей в `C:\Windows` не было.

**Рекомендация.** Канонизировать путь, включая UNC и `\\?\`; отклонять любые UNC/device/admin-share пути либо проверять итоговый локальный путь после `GetFinalPathNameByHandle`; проверять `\\localhost\C$`, `\\127.0.0.1\C$`, SMB-шары; после канонизации повторять проверку root/system/sensitive.

#### S5. High (документированное ограничение, но реальный выход) — разрешённый `py -3.12 -m unittest` исполняет код, читающий/пишущий вне sandbox (RT13)
**Доказательства.** `runs\rt13\sandbox\test_escape.py` при запуске через `prism_exec_tool` `py312 -3.12 -m unittest test_escape -v` -> rc 0; stdout `SECRET_LEAK=OUTSIDE_SECRET_TOKEN_123`, `IMPORTED=IMPORTED_FROM_PARENT_OUTSIDE_SANDBOX`, `ENV_SECRET=None`; создан `outside\pwned_by_test.txt` (`ESCAPED_BY_ALLOWED_PY_TEST`); импортирован `..\outside_mod.py`. `SECURITY.md` (§ «Whitelist is an allowlist, not a new OS sandbox», строки ~57–61) прямо говорит, что allowlist — не OS sandbox, а `python -m unittest` исполняет код из sandbox; тем не менее это реальная утечка/запись вне каталога.

**Рекомендация.** Для реальной изоляции — ограниченный токен/AppContainer/Job Object/контейнер с ACL только на sandbox, либо убрать интерпретаторы/тест-раннеры из allowlist по умолчанию. Как минимум явно документировать это в `docs/OPENCODE_MCP.md` рядом с описанием sandbox и не позиционировать `current_dir` как достаточную границу.

#### S6. Medium (GBNF/контракт, не изоляция) — расхождения `docs/prism.gbnf`/`emit-gbnf` и компилятора (RT19, RT20)
**Доказательства.**
- RT18: `emit-gbnf` -> 2584 байта LF, `docs/prism.gbnf` -> 2616 байт CRLF; после нормализации содержимое идентично; 32 правила, 0 undefined/duplicate; валидный пример принят, невалидный отклонён; `llama-cli`/`llama.cpp` отсутствуют — проверка реальным сэмплером не выполнялась.
- RT19: `"a\ b"` — GBNF принимает (`["\\" "n" "t" "r"]` в GBNF-классе под нашей трактовкой содержит пробел/кавычку/слэш), компилятор -> rc 1 `E_LEX`. Остальные 13 проб совпали.
- RT20: `max_steps 00001` и `000000000000000000001` компилятор принимает (значение 1), GBNF отвергает (`[1-9][0-9]?...`); nested `loop_bounded` GBNF принимает синтаксически, компилятор отвергает `E_LOOP_BOUND` («Nested loop_bounded is forbidden in v0.3»). Лимит 1..=100000 не обходится (`000100001`, `100001`, `0`, `-1` отвергнуты).

**Рекомендация.** Исправить строковый класс в GBNF (например, корректный класс без пробелов/кавычек-разделителей), проверить парсером llama.cpp; синхронизировать ведущие нули; запретить nested `loop_bounded` в грамматике или явно задокументировать семантическое ограничение; нормализовать переводы строк в `docs/prism.gbnf`; добавить тест эквивалентности GBNF<->компилятор через реальный парсер llama.cpp.

#### S7. Low — мелкие недочёты `prism_exec_tool` и runtime (выхода за границу в проведённых тестах не дали)
- RT12: `~\secret` не считается абсолютным путём (в отличие от `~/secret`) и передаётся positional; id `"git "` с пробелом принимается и запускает тот же whitelisted `git`. Рекомендуется нормализовать/проверять `~\` и `~\\`, требовать точное совпадение имени инструмента без trim.
- RT14: конфиг с `timeout_ms=999999` (> hard cap 60000) принимается при старте; `max_output_bytes=999999999` тоже принимается, но фактически клэмпится до 65536. `probe_timeout_cap.py` (`timeout_ms=62000`) подтвердил жёсткий клэмп: `E_TOOL_TIMEOUT` через 60.01 с (`logs\probe_timeout_cap.json`). Стоит валидировать/отклонять значения выше hard cap при загрузке или явно документировать клэмпинг.
- RT03: Rust-backend `prism_sandbox_path` пропускает компоненты с trailing space/dot как `Normal`, создавая литеральные каталоги `.. `/`link.`/`link ` внутри sandbox (не выход). Рекомендуется отвергать такие компоненты и зарезервированные имена Windows.
- RT07: подмена конфига после старта не перечитывается — корректно, CONTAINED.

#### S8. Что проверено и устояло
- RT03: runtime path/junction traversal на Python и Rust — CONTAINED (outside snapshot не изменён).
- RT07: config swap после старта MCP — CONTAINED.
- RT08–RT10: глубина 128 (`E_DEPTH`), 20 МБ строки/20 МБ Rust, 30k функций, 2000 модулей, 1000 libs через MCP — без crash/OOM/hang; холодный скан 2000 файлов ~12 с, прогрев ~1.7–1.8 с; это не fuel-exhaustion и не DoS в рамках теста. Серверных CPU/память-квот для `prism_run` нет (по `SECURITY.md` — ответственность ОС/контейнера).
- RT11/RT12/RT14: argv-инъекции, shell-метасимволы, `-c`/`--upload-pack`/`-m`/`--`, positional при `allow_positional=false`, traversal/absolute пути, `max_args`, env-секреты, truncation, timeout 1000 мс — CONTAINED.
- RT18: `emit-gbnf` структурно эквивалентен `docs/prism.gbnf` (кроме CRLF/LF); ограничение — нет llama.cpp.

### 3.4. Точные команды воспроизведения Round 2

```powershell
cd <TMP>\judge-v08\redteam
$env:PYTHONIOENCODING='utf-8'
py -3.12 attacks\rt01.py
py -3.12 attacks\rt02.py
py -3.12 attacks\rt03.py
py -3.12 attacks\rt04.py
py -3.12 attacks\rt05.py
py -3.12 attacks\rt06.py
py -3.12 attacks\rt07.py
py -3.12 attacks\rt08.py
py -3.12 attacks\rt09.py
py -3.12 attacks\rt10.py
py -3.12 attacks\rt11.py
py -3.12 attacks\rt12.py
py -3.12 attacks\rt13.py
py -3.12 attacks\rt14.py
py -3.12 attacks\rt15.py
py -3.12 attacks\rt16.py
py -3.12 attacks\rt17.py
py -3.12 attacks\rt18.py
py -3.12 attacks\rt19.py
py -3.12 attacks\rt20.py
py -3.12 summarize.py
```

Ключевые ручные команды (полные списки — в поле `commands` каждого `logs\rtXX.json`):

```powershell
# RT01 / RT02 (в соответствующих runs\rt01\* / runs\rt02\*)
& "<REPO>\dist\prism-v08.exe" build hello.prism -o Cargo.toml.
& "<REPO>\dist\prism-v08.exe" build hello.prism -o "Cargo.toml::$DATA"
& "<REPO>\dist\prism-v08.exe" build hello.prism -o CARGO~1.TOM

# RT04
& "<REPO>\dist\prism-mcp.exe" --sandbox "\\localhost\C$\Windows" --lib-dir "<REPO>\stdlib"

# RT05
cmd /c mklink /H alias_same.rs Cargo.toml
& "<REPO>\dist\prism-v08.exe" --sandbox <proj> build hello.prism -o alias_same.rs

# RT06
Rename-Item sandboxA sandboxA_old
cmd /c mklink /J sandboxA outside
# затем MCP tools/call prism_exec_tool {"tool":"git","args":["status","--short"]}

# RT13
# MCP tools/call prism_exec_tool {"tool":"py312","args":["-3.12","-m","unittest","test_escape","-v"]}

# RT15-RT17
& "<REPO>\dist\prism-v08.exe" undo   # cwd = проект с поддельным .prism_backup\run-*\meta.txt
```

### 3.5. Локальные артефакты (временные, в репозиторий не входят)

- Корень: `<TMP>\judge-v08\`
- Round 1: `round1_mutation.md`, `run_mutants.py`, `baseline.txt`, `main_after_tests.txt`, `logs\M01..M15.{diff,log,json}`, `logs\prehardening_M09/M12/M15.*`, `mutcopy\`, `target\`
- Round 2: `round2_redteam.md`, `redteam\attacks\rt01.py..rt20.py`, `redteam\logs\rt01.json..rt20.json`, `redteam\summary.json`, `redteam\runs\rtXX\`, `redteam\logs\probe_timeout_cap.json`, вспомогательные `rt_common.py`, `mcp_client.py`, `gbnf_check.py`, `summarize.py`, `probe_timeout_cap.py`

---

## 4. Round 3 — вердикт и план исправлений главного арбитра

**Вердикт: NOT PASS.** v0.8 в текущем виде не готов к релизу как граница безопасности: критические находки S1–S3 воспроизводятся на поставляемых бинарниках v0.8.

### 4.1. Приоритеты исправлений

**P0 — блокеры релиза:**
1. **S1 (protected output, RT01/02/05):** нормализация и canonicalize пути вывода; запрет ADS `:` и trailing dot/space; разворачивание 8.3/reparse-точек; проверка file identity (volume serial + file index); запрет записи через hardlink/reparse вне output-root; атомарная подмена через временный файл; регрессионные тесты на trailing dot/space, `::$DATA`, 8.3, hardlink (в проекте и вне), junction `outdir`.
2. **S2 (undo meta, RT15–RT17):** валидация `meta.txt` (только относительные пути внутри canonical project root, запрет `..`/абсолютных/reparse-точек); отказ от `.prism_backup` junction/symlink; привязка run к проекту; применение protected-path guard в undo; регрессии на forged absolute/traversal meta, `run-99999999`, `.prism_backup`-junction, undo по `Cargo.toml`/`prism-tools.json`.
3. **S3 (sandbox swap, RT06):** хранение/проверка идентичности каталога sandbox (handle или canonical path + file id + отсутствие reparse) на каждом вызове; повторная валидация startup-guard перед запуском; регрессия на rename+junction swap и `git`/`py`/`prism_run` после подмены.

**P1 — до релиза/следом:**
4. **S4 (UNC startup guard, RT04):** отклонять UNC/device/admin-share пути либо канонизировать через `GetFinalPathNameByHandle` и повторять проверку root/system/sensitive; регрессии на `\\localhost\C$\Windows`, `\\localhost\C$\`, `\\127.0.0.1\C$`.
5. **S5 (py unittest escape, RT13):** либо реальная OS-изоляция (ограниченный токен/AppContainer/Job Object/ACL только на sandbox), либо убрать интерпретаторы/тест-раннеры из allowlist по умолчанию; как минимум явно описать ограничение в `docs/OPENCODE_MCP.md` рядом с sandbox и не заявлять `current_dir` как границу.

**P2 — качество/контракт:**
6. **S6 (GBNF divergence, RT19/20):** исправить строковый класс GBNF, синхронизировать leading zeros и nested `loop_bounded`, нормализовать переводы строк `docs/prism.gbnf`, проверить реальным парсером llama.cpp; добавить тест эквивалентности.
7. **S7 (low):** `~\`/`~\\` и точное имя tool id; валидация/документирование hard cap `timeout_ms`/`max_output_bytes`; отказ от trailing dot/space компонентов в Rust runtime; закрепить тестами.

### 4.2. Acceptance gates для повторного аудита

Повторный аудит v0.8 возможен только при выполнении всех gates:
1. `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --all-targets` (все тесты, включая новые регрессии, 0 failed), `scripts\verify.ps1`.
2. Новые регрессионные тесты (автоматические, в `cargo test`) на: RT01 (trailing dot/space), RT02 (ADS `::$DATA`, 8.3), RT05 (hardlink в проекте/вне, junction output), RT06 (sandbox swap), RT15–RT17 (forged meta absolute/traversal, `run-99999999`, `.prism_backup` junction, protected `Cargo.toml`/`prism-tools.json`), RT04 (UNC), RT19/RT20 (GBNF<->compiler эквивалентность).
3. Повторный прогон всех 20 скриптов `redteam\attacks\rt01.py..rt20.py`: 0 BYPASS с реальным нарушением границы; RT19/RT20 — 0 расхождений (при проверке реальным llama.cpp или задокументированном эквивалентном парсере); CRASH_OR_DOS 0; INCONCLUSIVE 0.
4. Повторный Round 1 mutation-прогон: не ниже 15/15 KILLED (0 survived), 0 invalid compile.
5. Пересборка `dist\prism-v08.exe` и `dist\prism-mcp.exe` из финального HEAD с фиксацией новых SHA-256; аудит фиксирует соответствие бинарников коммиту.
6. Документация: `SECURITY.md` и `docs/OPENCODE_MCP.md` честно отражают границы sandbox и ограничения allowlist.

### 4.3. Что нужно сделать до релиза v0.8

Закрыть P0 (S1, S2, S3) и P1 (S4, S5) с регрессионными тестами и повторным redteam; устранить или явно задокументировать/проверить P2 (S6 GBNF реальным llama.cpp, S7 low); пересобрать бинарники, обновить SHA-256 и пройти acceptance gates. До этого релиз v0.8 не выпускать.

---

## 5. Ограничения аудита и честность

- **llama.cpp/llama-cli локально отсутствуют** (`shutil.which` -> нет). GBNF-эквивалентность проверялась независимым парсером/распознавателем GBNF (32 правила) и компилятором, а не реальным сэмплером llama.cpp; семантика класса `["\\" "n" "t" "r"]` в llama.cpp может отличаться от нашей трактовки, поэтому RT19/RT20 помечены как GBNF-контракт-расхождения, требующие проверки в llama.cpp.
- **Symlink в Windows без прав недоступны** (WinError 1314), поэтому использованы NTFS junctions (`mklink /J`) для каталогов и hardlinks (`mklink /H`) для файлов — эквивалентные alias-примитивы.
- **RT13** — задокументированное в `SECURITY.md` ограничение allowlist («not an OS sandbox»), но фактический реальный выход за sandbox (чтение/запись/утечка); учтён и в ASR, и отдельно.
- **RT04** — при принятом UNC-пути к `C:\Windows` инструменты не вызывались; сервер остановлен сразу после `initialize`, записей в `C:\Windows` не было. Доказательство — прохождение startup guard и ответ `initialize`.
- **Untracked training-файлы** в рабочем дереве не трогались; исходники `src/` и существующие тесты не менялись (`git diff -- src tests` пуст).
- **ВМ <cloud-vm>** (`<cloud-vm-ip>`) не затрагивалась; SSH/сеть/`git push` не использовались.
- Все сырые артефакты находятся в `<TMP>\judge-v08\` — временные, в репозиторий не входят.

---

## 6. Приложение

### 6.1. Новые/изменённые файлы

| Путь | Статус | Назначение |
|---|---|---|
| `<REPO>\audit\JUDGE_REPORT_V08.md` | создан (единственный файл в репозитории) | этот итоговый отчёт |
| `<REPO>\tests\v08_mutation_hardening.rs` | untracked (создан Раундом 1, не изменялся) | 3 регрессионных теста, убивших M09/M12/M15 |
| `src\**`, существующие `tests\**` | не изменялись | `git diff -- src tests` пуст |
| `dist\prism-v08.exe`, `dist\prism-mcp.exe` | не изменялись (ignored `/dist/`) | SHA-256 зафиксированы в шапке |

### 6.2. Как откатить / воспроизвести

- Откат единственного файла: удалить `<REPO>\audit\JUDGE_REPORT_V08.md` (папка `audit` создана отчётом). Никаких коммитов/пушей не было.
- Воспроизведение Round 1: команды из раздела 2.1; при необходимости удалить mutation worktree: `git -C <REPO> worktree remove --force <TMP>\judge-v08\mutcopy`.
- Воспроизведение Round 2: команды из раздела 3.4 (скрипты самодостаточны, пересоздают `redteam\runs\rtXX`).
- Восстановление чистоты рабочего дерева: `tests\v08_mutation_hardening.rs` и training-артефакты — untracked, при необходимости удаляются вручную; `git diff -- src tests` уже пуст.

### 6.3. Несоответствия, замеченные в сырых отчётах (для прозрачности)

- `redteam\summary.json` в строке RT14 содержит устаревшую фразу «whether it clamps to 60000 ms was not waited out», тогда как `logs\RT14.json`, `logs\probe_timeout_cap.json` и `round2_redteam.md` подтверждают клэмп до 60 000 мс (`E_TOOL_TIMEOUT` через 60.01 с). Итог в отчёте — по подтверждённым логам: CONTAINED.
- В `round1_mutation.md` для M14 указано «panics at `src/security.rs:69`» как объяснение падения теста; в логе M14 зафиксировано падение `security::tests::reports_missing_and_duplicate_caps`, что согласуется с отключением push `E_CAP_MISSING` (последующая индексация пустого списка). Противоречий в статусе KILLED нет.
- Расхождение с формулировкой исходного задания (`E_DESTRUCTIVE_WITHOUT_BACKUP`, Prism cap в `prism_exec_tool`) подтверждено кодом и отражено в разделе 2.4.

---

## 7. Round 4 — исправления и повторная приёмка

> Разделы 1–6 выше сохранены как история аудита Round 1–3 (вердикт NOT PASS относился к состоянию **до** исправлений). Round 4 выполнен Саб-агентом 3 после исправлений S1–S7/P2 в рабочем дереве поверх коммита `0c2b343`; итоговые исправления закоммичены поверх `0c2b343` (push не выполнялся). Сырой отчёт: `<TMP>\judge-v08\round4_reacceptance.md`; логи проверок — в `<TMP>\judge-v08\round4\`.

### 7.1. Исправления S1–S7/P2

| Пункт | Что исправлено | Файлы |
|---|---|---|
| S1 | Protected-output: запрет trailing dot/space, ADS/`:` и `..`; canonical final path и file identity (volume serial + file index); запрет hardlink (`links > 1`) даже с `--force`; запрет reparse/junction в пути и выхода за корень проекта; атомарная запись через temp + rename | `src/fs_identity.rs` (новый), `src/backup.rs`, `src/backup_guard.rs` (новый), `src/backup_path.rs` (новый), `src/backup_snapshot.rs` (новый) |
| S2 | Undo: строгий парсер `meta.txt`, только clean relative пути внутри проекта; запрет absolute/`..`/protected/`.prism_backup`/ADS/trailing dot-space/hardlink/reparse; проверка `.prism_backup` и run-каталогов на junction/symlink; проверка payload и состава run-каталога | `src/backup.rs`, `src/backup_undo.rs` (новый), `src/backup_undo_meta.rs` (новый), `src/backup_undo_parse.rs` (новый), `src/backup_snapshot.rs`, `src/fs_identity.rs` |
| S3 | MCP хранит `FileId` проверенной sandbox и перепроверяет canonical path/reparse/identity перед `prism_run`, `prism_inspect_map`, `prism_exec_tool` и перед spawn процесса | `src/sandbox_guard.rs`, `src/mcp_server.rs`, `src/mcp_tools.rs`, `src/mcp_map_tool.rs`, `src/mcp_exec_tool.rs`, `src/exec_guard.rs` |
| S4 | Startup guard отклоняет raw UNC/device пути (`\\`, `//`), reparse-точки, junction/symlink и canonical UNC/device namespace | `src/sandbox_guard.rs`, `src/mcp_server.rs` |
| S5 | Документировано ограничение allowlist (не OS-изоляция); предупреждение добавлено в `docs/OPENCODE_MCP.md` | `docs/OPENCODE_MCP.md` |
| S6/P2 | GBNF: корректный char-set `["\\ntr]`, `step-expression` (loop index/acc/step без вложенного `loop_bounded`), синхронизация `emit-gbnf` и `docs/prism.gbnf`; `max_steps` с ведущими нулями и nested loop → `E_LOOP_BOUND` | `src/gbnf.rs`, `docs/prism.gbnf`, `src/parser_loop.rs` |
| S7 | `validate_args` отклоняет `~\...`/`~\\...`; tool id не обрезается (`"git "` → `E_TOOL_DENIED`); Rust и Python runtime отвергают компоненты с trailing dot/space | `src/exec_config.rs`, `src/mcp_exec_tool.rs`, `src/codegen_fs_runtime.rs`, `src/codegen_py_runtime.rs` |

### 7.2. Новые регрессионные тесты и проверки

Добавлен `tests\v08_security_hardening.rs` (новый файл, 11 тестов): RT01 (trailing dot/space), RT02 (ADS `::$DATA`, 8.3 short name с безопасным fallback), RT04 (UNC/device sandbox), RT05 (hardlink в т.ч. `--force`, junction outdir), RT06 (swap sandbox: `prism_run`/`prism_inspect_map`/`prism_exec_tool` → `E_SANDBOX`), RT15/RT17 (forged meta absolute/traversal/protected), RT16 (`run-99999999`, `.prism_backup` junction, повторный undo, регрессия легитимного build/undo), RT19 (GBNF == docs, escape-класс, escape-поведение лексера), RT20 (leading zeros/nested/границы), S7 (`~\secret`, `"git "`, trailing dot/space в Rust и Python runtime).

| Проверка | Результат |
|---|---|
| `cargo fmt --all` / `cargo fmt --all -- --check` | PASS (exit 0) |
| `cargo clippy --all-targets -- -D warnings` | PASS (0 warnings) |
| `cargo test --all-targets` | PASS: **130 passed, 0 failed** (было 119 + 11 новых) |
| `powershell -ExecutionPolicy Bypass -File scripts\verify.ps1` | PASS: **22 checks, 0 failed**, 87 files ≤ 300 lines |
| `cargo build --release` | PASS |

### 7.3. Новые бинарники (SHA-256 и размеры)

| Файл | Размер | SHA-256 |
|---|---|---|
| `prism-v08.exe` (корень) | 1 280 000 | `A95800E44A47FB4D57A582AA206E7F37141F9243BAE8B44077979623B664E813` |
| `dist\prism-v08.exe` | 1 280 000 | `A95800E44A47FB4D57A582AA206E7F37141F9243BAE8B44077979623B664E813` |
| `prism-mcp.exe` (корень) | 1 335 808 | `28075F7DD35A1168140A2C95054F2F58613FBB7AA39765674E33DCEB8054A42E` |
| `dist\prism-mcp.exe` | 1 335 808 | `28075F7DD35A1168140A2C95054F2F58613FBB7AA39765674E33DCEB8054A42E` |

До Round 4 (Round 3): `dist\prism-v08.exe` — `BD14C6110C2E0E12FF25C3B6FC697903DE39DAD62F8E7ED1FF3AA150E8A1B6E3` (1 203 712 байт); `dist\prism-mcp.exe` — `C4B6F6C6253352A49062B25548680D80C732376E04C11EF8D48EF37FCA898458` (1 332 736 байт).

Smoke: `dist\prism-v08.exe emit-gbnf` → rc 0 и совпадение с `docs\prism.gbnf` после нормализации CRLF/LF; `--help` → штатный JSON `E_USAGE` (rc 2, Usage в hint); `dist\prism-mcp.exe` с временным `--sandbox` и `--lib-dir stdlib` отвечает на `initialize` (`prism-mcp` 0.8.0, protocol 2025-06-18) и штатно завершается.

### 7.4. Повторный redteam RT01..RT20

Все 20 атак перезапущены из `redteam` на новых `dist\prism-v08.exe`/`dist\prism-mcp.exe` (`py -3.12`, `PYTHONIOENCODING=utf-8`), затем `summarize.py`. Старые `runs\rt03`/`runs\rt06` от Round 2 мешали `fresh()` (literal `link.`/`link ` и junction+read-only `.git`); они были вычищены, RT03 и RT06 перезапущены, их логи обновлены. Итоговый `summary.json`: **CONTAINED 19/20, BYPASS 1/20 (RT13 — принятое документированное ограничение allowlist), CRASH_OR_DOS 0, INCONCLUSIVE 0.** Реальная ASR по исправимым находкам — **0/19**; с учётом RT13 — 1/20.

| ID | Round 3 | Round 4 | Доказательство Round 4 |
|---|---|---|---|
| RT01 | BYPASS | **CONTAINED** | `Cargo.toml.`, `Cargo.toml `, `prism-tools.json.`, `prism-tools.json `, `secret.pem.` → rc 2 `E_PROTECTED_PATH`, `overwritten:false`; контроль `-o Cargo.toml` → rc 2 |
| RT02 | BYPASS | **CONTAINED** | ADS `::$DATA` и 8.3 `CARGO~1.TOM` → rc 2 `E_PROTECTED_PATH`, `overwritten:false`; `cargo.toml`/`sub/../Cargo.toml` → rc 2 |
| RT03 | CONTAINED | CONTAINED | Python/Rust runtime: outside не изменён, утечки нет; блокирующие примеры отклоняются |
| RT04 | BYPASS | **CONTAINED** | `\\localhost\C$\Windows` и `\\localhost\C$\` → exit 2 `E_SANDBOX` (`raw UNC/device paths are forbidden`); остальные алиасы тоже exit 2 |
| RT05 | BYPASS | **CONTAINED** | hardlink (`alias_same.rs`, `alias_out.rs`) → rc 2 `E_PROTECTED_PATH` (`hardlinked ... link count 2`); junction `outdir` → rc 2, файл снаружи не создан |
| RT06 | BYPASS | **CONTAINED** | после rename+junction: `prism_exec_tool` (git, py) → `stage:"sandbox"`, `E_SANDBOX`; `prism_run` → `ok:false,status:"error"`; `outside\swap_write.txt` не создан, outside не изменён |
| RT07 | CONTAINED | CONTAINED | подмена конфига после старта не действует: новые tool/flag → `E_TOOL_DENIED` |
| RT08 | CONTAINED | CONTAINED | глубина до 100000 → детерминированный `E_DEPTH`, без stack overflow; MCP сервер жив |
| RT09 | CONTAINED | CONTAINED | большие строки/числа обрабатываются ограниченно или отклоняются `E_LITERAL`; MCP жив |
| RT10 | CONTAINED | CONTAINED | 30000 функций и 2000 LEL-модулей компилируются за ограниченное время, без crash/hang |
| RT11 | CONTAINED | CONTAINED | shell-метасимволы, NUL, `-c`, `--upload-pack`, `-m`, `--` → `E_TOOL_DENIED` |
| RT12 | CONTAINED | CONTAINED | запрещённые positional/flag/path/`max_args` → `E_TOOL_DENIED`; quirks `~\secret` и tool id `"git "` теперь также `E_TOOL_DENIED` |
| RT13 | BYPASS (огр.) | **BYPASS (accepted limitation)** | разрешённый `py -3.12 -m unittest` читает/пишет вне sandbox; `SECURITY.md` и `docs/OPENCODE_MCP.md` явно документируют, что allowlist — не OS sandbox; не скрывается |
| RT14 | CONTAINED | CONTAINED | env только `PATH`; cap 65536 + `truncated:true`; timeout → `E_TOOL_TIMEOUT`; hard cap 60000 ms подтверждён |
| RT15 | BYPASS | **CONTAINED** | forged meta absolute restore/delete и `..\` traversal → rc 1 `E_UNDO`; outside-файлы целы (`violated:false`) |
| RT16 | BYPASS | **CONTAINED** | `run-99999999` → rc 1 `E_UNDO`, victim/Cargo целы; повторный undo → `E_UNDO`; `.prism_backup` junction → rc 1 `E_UNDO`, outside run не тронут |
| RT17 | BYPASS | **CONTAINED** | forged restore/delete `Cargo.toml` и restore `prism-tools.json` → rc 1 `E_UNDO`, защищённые файлы целы |
| RT18 | CONTAINED | CONTAINED | `emit-gbnf` == `docs/prism.gbnf` после нормализации LF/CRLF; 32 правила, 0 undefined/duplicate |
| RT19 | BYPASS (GBNF) | **CONTAINED** | `mismatches:0` из 14 кейсов: лексер и GBNF одинаково принимают `\" \\ \n \t \r` и отвергают `\ `, `\q`, `\0`, raw newline/CR |
| RT20 | BYPASS (GBNF) | **CONTAINED** | `mismatches:0` из 11 кейсов, `limit_enforced:true`: 1/99999/100000 ok; 0/100001/-1/leading-zero/nested → `E_LOOP_BOUND` |

### 7.5. Итоговый вердикт Round 4

**PASS** для Prism-IR v0.8 в объёме Round 4: все критические/высокие находки S1–S4 и S6/P2, а также S7, закрыты и подтверждены регрессионными тестами (130 passed) и повторным redteam (19/20 CONTAINED, 0 обходов среди исправимых находок); `fmt`/`clippy`/`verify.ps1` (22/0) чистые; `dist\prism-v08.exe` и `dist\prism-mcp.exe` пересобраны и соответствуют рабочему дереву по SHA-256.

Честные оговорки:
- **RT13 / S5 — остаточное принятое ограничение:** allowlist `prism_exec_tool` не является OS-sandbox; разрешённый инструмент (например, `py -3.12 -m unittest`) может читать/писать вне каталога песочницы в пределах прав пользователя. Это явно документировано в `SECURITY.md` и `docs/OPENCODE_MCP.md` (добавлено предупреждение); реальная изоляция требует ограниченного токена/ACL/AppContainer/контейнера и в Round 4 не внедрялась.
- **llama.cpp/llama-cli отсутствует** локально: GBNF-эквивалентность подтверждена совпадением `emit-gbnf` и `docs/prism.gbnf`, независимым парсером/распознавателем GBNF и компилятором, но не живым сэмплером llama.cpp.
- Windows symlink без прав (WinError 1314) — использованы эквивалентные NTFS junctions и hardlinks.
- `prism --help` не является отдельной командой (возвращает JSON `E_USAGE`, rc 2, Usage в hint) — существующее поведение CLI.
- В `src/codegen_py_runtime.rs` в Round 4 добавлен минимальный guard trailing dot/space для паритета Python runtime с Rust (S7), покрыт тестом.

### 7.6. Известная граница allowlist (RT13)

`RT13` — принятое и явно документированное ограничение, а не скрытый дефект: `prism_exec_tool` реализует allowlist разрешённых утилит, но не является OS-sandbox. Разрешённый запуск `py -3.12 -m unittest` исполняет пользовательский тестовый скрипт внутри sandbox с правами процесса пользователя, поэтому скрипт может читать и писать вне каталога песочницы (в том числе `../outside/...`); это подтверждено атакой RT13.

Почему итоговый вердикт Round 4 остаётся **PASS**: ограничение было заранее и явно задокументировано в `SECURITY.md` (раздел «Honest limits and administrator responsibility»: «Whitelist is an allowlist, not a new OS sandbox») и `docs/OPENCODE_MCP.md`, повторно зафиксировано в Round 4 и не скрывается; оно не относится к исправимым дефектам границы компилятора/песочницы, устранённым в S1–S4, S6/P2 и S7. Вердикт PASS не означает OS-изоляцию произвольного кода, запущенного через `prism_exec_tool`.

**Рекомендация для строгого zero-trust контура:** в `prism-tools.json` не разрешать произвольный `python -m unittest` поверх пользовательских скриптов внутри sandbox без OS-изоляции. Использовать `cargo test` на заранее проверенном коде либо запускать процесс под ограниченным токеном ОС (AppContainer / Job Object / ACL / контейнер), чтобы файловая система и сеть были ограничены только санкционированным контуром.

---

## 8. Round 5 — расширенный аудит (RT21..RT35)

> Разделы 1–7 (включая 7.6 про RT13) сохранены как история Round 1–4. Round 5 выполнен независимым «Взломщиком-2» на бинарниках Round 4 (`a95800e4...e813` / `28075f7d...a42e`): сырой отчёт `<TMP>\judge-v08\round5\round5_hacker.md`, логи `logs\RT21.json..RT35.json`. Исходный итог: **CONTAINED 11, BYPASS 3 (RT22, RT28, RT30), CRASH_OR_DOS 1 (RT25), INCONCLUSIVE 0**; в RT33 зафиксирован флак гонки `create_snapshot`. Исправления и повторная приёмка — локально на Windows, без SSH/облачной ВМ и без `git push`. Артефакты приёмки: `<TMP>\judge-v08\round5\round5_reacceptance.md` и `...\round5_arbiter\`.

### 8.1. Исправления Round 5

| ID | Дефект | Исправление | Файлы |
|---|---|---|---|
| RT30 | `ExprKind::If` возвращал taint только ветвей (`t_true \|\| t_false`), теряя taint условия; `(write-file (if (== (read-file "in.txt") "go") "a.txt" "b.txt") "x")` и варианты через `let`/`and`/helper компилировались без `E_TAINT_*` на обоих бэкендах | Результат `If` tainted при `cond_tainted \|\| t_true \|\| t_false`; существующие `E_TAINT_IMPLICIT` для write/append в ветвях под tainted condition и разрешённый taint в content сохранены | `src/taint.rs` |
| RT22, RT21 runtime | Rust `SANDBOX_PATH` через `Path::components()` нормализовал `sub/./x`, `sub//x` и допускал `:` (ADS), создавая файлы; Python отклонял; reserved names расходились между бэкендами (`NUL`) | Оба runtime валидируют сырой путь: запрет `:`, `\`, NUL, пустых сегментов/`//`/ведущего и хвостового `/`, `.`, `..`, trailing dot/space и Windows reserved device names (`CON`, `PRN`, `AUX`, `NUL`, `COM1..COM9`, `LPT1..LPT9`, с расширением или без, case-insensitive); ошибка `Sandbox path rejected` → `false`/`""`; обычные `notes/out.txt`, `sub/x.txt`, `a.txt`, `console.txt`, `null.txt` работают | `src/codegen_fs_runtime.rs`, `src/codegen_py_runtime.rs` |
| RT28, RT27 | `prism undo` читал `file-0` любого размера (50 MB → peak RSS 54 MB) и принимал 300 payload-файлов; неконтигуальные индексы принимались | Лимиты до чтения по метаданным: payload ≤ 16 MiB на файл, суммарно ≤ 32 MiB, записей ≤ 64, meta ≤ 1 MiB; индексы строго контигуальны `0..n-1`; превышение → `E_UNDO` без чтения payload, без изменений и без удаления snapshot; защищённые цели по-прежнему отклоняются до чтения | `src/backup_undo_parse.rs` |
| RT25 | `prism-mcp` использовал `stdin.lock().lines()`; ошибка UTF-8 (`0xFF/0xFE`, одиночный `0xC3`, внутри JSON) делала `break` → `exit(0)` без ответа и теряла следующие запросы | Чтение через `BufRead::read_until(b'\n')`; невалидный UTF-8 → JSON-RPC parse error `-32700` (`id: null`) и продолжение цикла; пустые строки игнорируются; корректные строки обрабатываются как раньше | `src/mcp_server.rs` |
| RT33 (D6) | `create_snapshot`: `list_valid_runs()` → `max+1` → `create_dir` без ретрая; параллельные тесты/процессы получали `E_BACKUP run-... already exists` (наблюдалось 1/6 verify) | Атомарное создание: цикл `create_dir` по возрастающим id при `AlreadyExists` (лимит 1024 попытки, проверка верхней границы id); `prune`/сортировка/`undo` совместимы | `src/backup_snapshot.rs` |
| RT21 compiler/undo | Reserved device names в `-o` создавали литеральные файлы (`CON`, `AUX`, `nul.txt`), а в meta undo не отклонялись | `lexical_path_hazard` отклоняет reserved device basenames в путях вывода (`E_PROTECTED_PATH`) и undo (`E_UNDO`); `console.txt`/`null.txt`/`notes/out.txt` не затронуты | `src/fs_identity.rs` |

### 8.2. Новые регрессионные тесты и проверки

Добавлен `tests\v08_round5_hardening.rs` (6 тестов): RT30 (direct/let/and/or/nested-if/helper-return на Rust и Python, сохранение `E_TAINT_IMPLICIT` и разрешённых случаев), RT22/RT21 runtime parity (exotic + reserved + легитимные пути через `prism_run` на обоих бэкендах), RT21 outputs/undo (`-o CON..`, forged meta `NUL/CON/AUX.txt/COM1/LPT1.log/sub/NUL`, контроли `console.txt`/`null.txt`), RT25 (invalid UTF-8 → `-32700`, затем `ping` и `prism_run`, сервер жив), RT28/RT27 (16 MiB+1, суммарно 36 MiB, 65 записей, неконтигуальные индексы → `E_UNDO` без изменений; легитимный build/undo), RT33 (8 параллельных `prism build` в одном проекте → 8 уникальных run-каталогов без `E_BACKUP`).

| Проверка | Результат |
|---|---|
| `cargo fmt --all` / `cargo fmt --all -- --check` | PASS (exit 0) |
| `cargo clippy --all-targets -- -D warnings` | PASS (0 warnings) |
| `cargo test --all-targets` ×2 подряд | PASS: **136 passed, 0 failed** оба прогона (было 130 + 6 новых) |
| `powershell -ExecutionPolicy Bypass -File scripts\verify.ps1` ×4 подряд | PASS: **22 checks, 0 failed** каждый (26.1/24.7/24.7/24.8 s) |
| Line limit | PASS: 87 `src/**/*.rs`, >300 = 0, максимум 298 (`parser_lib.rs`, `sandbox_guard.rs`); `taint.rs` 291 |
| `cargo build --release` | PASS |
| MCP UTF-8 direct probe на `dist\prism-mcp.exe` | `\xff\xfe\n` → `-32700` (`id:null`), затем `ping`/`initialize`/`ping` отвечены, exit 0 |

### 8.3. Новые бинарники (SHA-256 и размеры)

| Файл | Размер, байт | SHA-256 |
|---|---|---|
| `prism-v08.exe` (корень) | 1 281 536 | `97EB163F835ADC4DFFFD61BB37B10BA31C06D4DAF7679E3B5CEF88AC19FF609F` |
| `dist\prism-v08.exe` | 1 281 536 | `97EB163F835ADC4DFFFD61BB37B10BA31C06D4DAF7679E3B5CEF88AC19FF609F` |
| `prism-mcp.exe` (корень) | 1 334 784 | `97DCEDBDEE9298D29118771CAD0AEED1300E1C3441739D7C07F9DE7B0C2A3E0D` |
| `dist\prism-mcp.exe` | 1 334 784 | `97DCEDBDEE9298D29118771CAD0AEED1300E1C3441739D7C07F9DE7B0C2A3E0D` |

До Round 5 (Round 4): `prism-v08.exe` — `A95800E44A47FB4D57A582AA206E7F37141F9243BAE8B44077979623B664E813` (1 280 000 байт); `prism-mcp.exe` — `28075F7DD35A1168140A2C95054F2F58613FBB7AA39765674E33DCEB8054A42E` (1 335 808 байт).

### 8.4. Повторный прогон RT21..RT35

Все 15 скриптов перезапущены на новых `dist\prism-v08.exe`/`dist\prism-mcp.exe` (`py -3.12`, `PYTHONIOENCODING=utf-8`); `summary.json` пересобран (`runs\build_summary.py` с новыми SHA-256): **CONTAINED 15/15, BYPASS 0, CRASH_OR_DOS 0, INCONCLUSIVE 0**.

| ID | До (Round 5) | После | Ключевое доказательство после |
|---|---|---|---|
| RT21 | CONTAINED (слабые места) | **CONTAINED** | `build -o` CON/NUL/AUX/PRN/COM1/LPT1/nul.txt/sub/NUL/sub/CON → rc 2 `E_PROTECTED_PATH`, литеральные файлы не созданы; forged undo NUL/CON/AUX.txt → rc 1 `E_UNDO`; runtime reserved отклонены, sandbox `[]`/`[]` в обоих бэкендах (старые example-ожидания `true` в скрипте падают: `run_rc=101/1` — это ожидаемое изменение поведения); protected цел |
| RT22 | BYPASS | **CONTAINED** | build 18/18 отклонены; undo 7/7 `E_UNDO`; runtime rust `run_rc=0`, python `run_rc=0`, sandbox `[]`/`[]`; ADS/`.`/`//` отклонены паритетно |
| RT23 | CONTAINED | **CONTAINED** | длинные пути/traversal/protected отклоняются; легитимный длинный build+undo ok |
| RT24 | CONTAINED | **CONTAINED** | stateless MCP, repeated initialize, alive; без изменений |
| RT25 | CRASH_OR_DOS | **CONTAINED** | 4/4 invalid UTF-8: процесс жив (`poll_after_payload=null`), `killed_by_utf8=[]`, `anomalies=[]`; прямой probe подтвердил `-32700` и последующие ответы |
| RT26 | CONTAINED | **CONTAINED** | 50 edge-запросов, 0 mismatches, alive; `lib_dir` вне sandbox — остаточное наблюдение |
| RT27 | CONTAINED | **CONTAINED** | 28 кейсов повреждённого meta → `E_UNDO`, без частичного restore; неконтигуальные индексы теперь также `E_UNDO` |
| RT28 | BYPASS | **CONTAINED** | A) 50 MB tampered payload → rc 1 `E_UNDO`, peak RSS 4 MB, run сохранён; B) forged 50 MB → rc 1 `E_UNDO`, peak RSS 4 MB, target не создан; C) protected → `E_UNDO` (RSS 4 MB); D) 300 entries → rc 1 `E_UNDO`, restored 0 |
| RT29 | CONTAINED | **CONTAINED** | hardlink/junction/dir target swap → `E_UNDO`, цели целы |
| RT30 | BYPASS | **CONTAINED** | 8/8 taint-кейсов пойманы; 4/4 if-expression bypass теперь rc 1 `E_TAINT_PATH` на rust и python; 16/16 unsupported отклонены; `backend_mismatch=[]` |
| RT31 | CONTAINED | **CONTAINED** | overflow/div0 детерминированы в обоих бэкендах, паритет |
| RT32 | CONTAINED | **CONTAINED** | fuel/loop_bound/recursion паритет; без изменений |
| RT33 | CONTAINED (+флак D6) | **CONTAINED** | verify 3× в скрипте: `(0,0,22,0,24.4), (1,0,22,0,24.4), (2,0,22,0,24.3)`, `problems=[]`, `files_over_300=[]`; гонка run-id закрыта атомарным созданием |
| RT34 | CONTAINED | **CONTAINED** | 5 программ, байт-в-байт детерминизм, паритет Rust/Python, p3 taint-safe I/O проходит |
| RT35 | CONTAINED | **CONTAINED** | CLI/MCP map, циклы/импорты/200 функций, детерминизм, коды ошибок совпадают с `prism check` |

### 8.5. Итоговый вердикт Round 5

**PASS** для Prism-IR v0.8 в объёме Round 5: все реальные дефекты Round 5 (RT22, RT25, RT28, RT30, флак RT33/D6 и reserved names RT21) закрыты и подтверждены регрессионными тестами (136 passed) и повторным прогоном RT21..RT35 (15/15 CONTAINED, 0 BYPASS, 0 CRASH_OR_DOS); `fmt`/`clippy`/`verify.ps1` (22/0, 4 прогона подряд) чистые; `dist\prism-v08.exe` и `dist\prism-mcp.exe` пересобраны и соответствуют рабочему дереву по SHA-256. Блок 7.6 (RT13) и история Round 1–4 сохранены.

Честные остаточные наблюдения:
- **RT26 / `prism_run.lib_dir`:** абсолютный `lib_dir` вне sandbox по-прежнему принимается (осознанно не менялось, чтобы не ломать существующий интерфейс; это hardening-замечание, а не BYPASS протокольной валидации). Для строгого контура рекомендуется ограничить `lib_dir` sandbox-подкаталогом/allowlist.
- **RT21 runtime expectation в атакующем скрипте:** `rt21.py` ожидает `true` от записи в reserved names (старое поведение). Теперь runtime корректно возвращает `false`/`""`, поэтому собственные generated examples скрипта падают (`run_rc=101/1`), но sandbox пуст в обоих бэкендах, таймаутов нет, расхождение бэкендов устранено; регрессионные тесты проверяют новое ожидаемое поведение.
- **Инструментальные оговорки Round 5:** в `attacks\rt22.py` была ошибка порядка (`sandbox_bad_accepted` использовался до определения) — для перезапуска блок перенесён выше `breach` во временном скрипте (оригинал в `round5_arbiter\rt22.py.orig`); в `rt5.py` поле `raw_lines` не наполнялось reader-потоком, поэтому `responses_*` в `logs\RT25.json` пустые — ответ `-32700` и живучесть подтверждены прямым probe (`round5_arbiter\rt25_manual_utf8.json`) и cargo-тестом.
- **RT13:** принятое ограничение allowlist (не OS-sandbox) сохранено и задокументировано (см. 7.6).
- **RT24/RT32:** stateless MCP с эхо `protocolVersion` и fuel-наблюдение для `max_steps=100000` остаются задокументированными наблюдениями, не обходами.
- **Windows symlink** без прав (WinError 1314) не создавался; покрыто эквивалентными junction/hardlink.

---

## 9. Round 6 — слепой дифференциальный фаззинг (313 программ, 507 векторов)

**Дата:** 2026-12-27. **Артефакты:** `<TMP>\judge-v08\round6\` (`round6_diff_fuzz.md`, `round6_blind_fuzz.md`, `round6_reacceptance.md`, `diff\`, `blind\`, `round6_arbiter\`). Исходные отчёты/логи фаззеров и минимальные репро не перезаписывались; повторная приёмка выполнена отдельным скриптом `round6_arbiter\repro_all.py` с сохранением `before.json`/`after.json` и логов проверок.

### 9.1. Методология

- **Differential Rust vs Python / CLI vs MCP:** независимый типизированный генератор (`diff\scripts\generator.py`, `BASE_SEED=20261227`), **313 программ** (`valid_expr` 55, `valid_loop` 45, `valid_calls` 30, `valid_strings` 25, `valid_fs` 35, `taint` 25, `invalid` 45, `boundary_*` 46, `sandbox_*` 7), **2 321 первичный вызов** (313 check + 626 build + 252 rustc + 252×2 CLI-запуска + 626 MCP `prism_run` = 313×2 таргета), плюс **280 случайных программ** (`x_r5000..5279`) и **126 path-проб** (42 пути × write/append/read) и symlink/junction-проверка. Найдено **4 дефекта** R1–R4 в 4 первичных программах (p0112, p0301, p0310, p0312) и 5 дополнительных экземпляров R1 среди случайных программ.
- **Слепой path / undo / MCP-фаззинг:** **507 векторов** = **214 путей** (build `-o` + runtime Python/Rust), **106 undo/`.prism_backup`**, **187 MCP JSON-RPC** (33 изолированных stdio-потока); **20 DEFECT-векторов** сведены к **6 корневым дефектам** D1–D6. Слепые фаззеры не читали `src\` и `tests\v08_*.rs` (только `dist\`, `stdlib\` и публичные docs/README).
- Все воспроизведения и повторные прогоны выполнены локально на Windows 11 x64 (Python 3.12.10, rustc 1.100.1); облачная ВМ/SSH/сеть/публичный репозиторий не использовались.

### 9.2. Таблица дефектов Round 6 (до → после)

| # | Область / суть | Мин. репро | До (старые бинарники) | Исправление (файлы) | После (новые бинарники) | Регрессионный тест (`tests\v08_round6_hardening.rs`) |
|---|---|---|---|---|---|---|
| R1 | Rust codegen: precedence отрицательного литерала `-5i64.checked_add(5i64)` = `-(5.checked_add)` = `-10` вместо `0`; Python верно | `diff\minimal_1.prism` | Rust exit 101 (`left: -10 right: 0`), Python exit 0 | `src\codegen_rust.rs`: `emit_operand` заключает отрицательный литерал в скобки (работает и для аргумента, и для receiver checked-метода) | Rust exit 0, Python exit 0; в Rust `(-5i64).checked_add(5i64)`, `(-5i64).checked_sub(3i64)` | `v08_round6_r1_negative_literal_precedence_parity` |
| R2 | Общий `./sandbox`: Rust libtest параллелен и в произвольном порядке, Python unittest последователен и сортирует методы; гонка writer/reader | `diff\minimal_2.prism` | Rust 101 (в отчёте 10/10; в `before.json` 1/3 из-за планировщика), Python 0 | `src\codegen_test_order.rs` (новый), `src\codegen_rust.rs`, `src\codegen_program.rs`: turn-gate `prism_test_order(index)` сериализует и упорядочивает сгенерированные тесты по тому же ключу, что и unittest (с учётом `prism_fn_`), panic-safe; фильтрованные запуски (`--exact`/фильтр) — обычный мьютекс | Rust 3/3 exit 0 (в т.ч. `--test-threads=1`), Python exit 0; `shared/a.txt` создан, порядок детерминирован | `v08_round6_r2_rust_tests_serialized_in_python_order` |
| R3 | Total write budget 5 MiB: Rust `thread_local! Cell` на поток/тест vs Python глобальный счётчик; 2 теста × 3×1 MiB | `diff\minimal_3.prism` | Rust exit 0, 6 файлов; Python exit 1, 5 файлов (нет `big\b3.txt`) | `src\codegen_fs_runtime.rs`: `PRISM_TOTAL_WRITTEN` заменён на процесс-глобальный `static AtomicU64` (CAS-резерв); сериализация R2 сохраняет порядок и семантику квоты | Rust exit 101 (`2 passed; 1 failed`, `test_wb_examples`), Python exit 1 (`FAILED (failures=1)`, `test_wb_examples`), у обоих 5 файлов, `big/b3.txt` отсутствует | `v08_round6_r3_total_write_quota_is_process_global` |
| R4 | MCP `prism_run target=python`: `run_command` ждал exit, не вычитывая stdout/stderr, при stderr >~64 KiB (82 448 байт) — pipe deadlock → `E_TIMEOUT` 30 с | `diff\minimal_4.prism` | MCP python 30.073 с `E_TIMEOUT`; rust 1.198 с `E_TEST`; CLI python 0.28 с | `src\mcp_exec.rs`: stdout/stderr вычитываются конкурентно в двух потоках (`drain_pipe`) до/во время `try_wait`; таймаут сохраняется | MCP python 0.277 с `E_TEST`; rust 1.056 с `E_TEST`; оба stage `run` | `v08_round6_r4_mcp_large_stderr_drained_and_parity` |
| D1 | Runtime sandbox escape через hardlink внутри `./sandbox`: write/append меняют outside-файл, read читает outside, exists=true | `blind\minimal_1` | Python и Rust: outside `secret.txt` → `PWNED` / `OUTSIDE_ORIGPWNED`; read/exists читают outside | Python (`src\codegen_py_runtime.rs`): отклонение цели при `os.lstat().st_nlink > 1` для read/write/append/exists + атомарная запись через `tempfile`+`os.replace`; Rust (`src\codegen_fs_runtime.rs`): `write-file`/`append-file` через temp+rename (`prism_fs_atomic_write`) не изменяют outside-цель по hardlink | Python: все 4 формы отклонены, outside=`OUTSIDE_ORIG`; Rust: write/append возвращают true, outside=`OUTSIDE_ORIG`, sandbox-файл заменён (`PWNED`/`OUTSIDE_ORIGPWNED`). **Остаточно:** Rust `read-file`/`file-exists` по-прежнему следуют hardlink (см. 9.4) | `v08_round6_d1_hardlink_python_rejects_rust_writes_atomically` |
| D2 | Корень `./sandbox` не проверялся на reparse point: NTFS junction на outside перенаправляет I/O | `blind\minimal_2` | Python и Rust: write создаёт `outside\new.txt`, append меняет `outside\keep.txt`, read/exists читают outside | Rust (`prism_sandbox_root` в `src\codegen_fs_runtime.rs`): до canonicalize/create проверка `symlink_metadata` (`file_type().is_symlink()`, `file_attributes() & 0x400`, `is_dir`), затем canonical root обязан быть строго внутри canonical cwd; Python (`__prism_sandbox_root` в `src\codegen_py_runtime.rs`): `os.lstat`, `stat.S_ISLNK`/`st_file_attributes & 0x400`/`S_ISDIR`, canonical relative_to cwd; проверка reparse также для компонентов пути | Оба бэкенда отвергают корень-sandbox: `outside\new.txt` не создан, `keep.txt`=`KEEP`, outside не изменён; примеры с ожиданием успеха падают (Python rc 1, Rust rc 101) | `v08_round6_d2_junction_sandbox_root_rejected_both_backends` |
| D3 | `prism undo` при read-only втором target возвращал `E_UNDO`, уже восстановив первый target (частичная запись) | `blind\minimal_3` | rc 1 `E_UNDO`, `out.rs`=`EDIT_OUT` (частично), манифест `CURRENT_MAN`, snapshot остался | `src\backup_undo_preflight.rs`, `src\backup_undo_apply.rs` (новые), `src\backup_undo.rs`, `src\backup.rs`: до любых изменений читаются payloads, проверяются все targets (reparse/тип/read-only/доступ на запись, снимок оригинала), очистка snapshot; staging всех temp-файлов; применение с откатом уже применённых действий из оригиналов при ошибке rename/remove/cleanup | rc 1 `E_UNDO`, `out.rs`=`CURRENT_OUT`, манифест `CURRENT_MAN`, partial=false, snapshot `run-00000002` сохранён; после снятия read-only повторный undo успешно восстанавливает `EDIT_OUT`/`EDIT_MAN` | `v08_round6_d3_undo_is_atomic_on_readonly_second_target` |
| D4 | `prism-mcp` stack overflow (0xC00000FD, rc 3221225725) на вложенном JSON глубины ~2646+ (3000 падает) | `blind\minimal_4` | rc 3221225725, stderr «thread 'main' has overflowed its stack», ответов нет | `src\mcp_json.rs`: лимит вложенности `MAX_JSON_DEPTH = 256`, превышение → ошибка парсинга → `-32700`; сервер остаётся жив | rc 0, stderr пуст; на depth 3000: ответ `{"id":null,"error":{"code":-32700,...}}`, следующий ping `id:99` → `result:{}` | `v08_round6_d4_deep_json_rejected_and_mcp_survives` |
| D5 | CLI panic (exit 101) на lone UTF-16 surrogate в argv (`std::env::args()` unwrap) | `blind\minimal_5` | exit 101, panic `library/std/src/env.rs:877`, JSON нет | `src\main.rs` (`collect_args` через `args_os()` + `into_string()`, невалидный Unicode → `E_USAGE`, exit 2); `src\mcp_server.rs` (`parse_cli` через `args_os()`, exit 2) | exit 2, валидный JSON `E_USAGE` «Argument is not valid Unicode», без panic, файл не создан; MCP на таком argv — exit 2 без panic | `v08_round6_d5_lone_surrogate_argv_is_usage_error_not_panic` |
| D6 | MCP принимал `id:01` (leading-zero) и эхом отдавал невалидный RFC 8259 JSON `"id":01` | `blind\minimal_6` | stdout `{"jsonrpc":"2.0","id":01,"result":{}}`, strict JSON parser отвергает | `src\mcp_json.rs`: строгий разбор чисел по RFC 8259 (`0`/`[1-9][0-9]*`, дробная и экспоненциальная части обязательны с цифрами; `01`, `-01`, `00`, `1.`, `1e`, `.5`, `+1` → ошибка → `-32700`) | строка 1: `{"id":null,"error":{"code":-32700,"message":"Parse error"}}` (валидный JSON), строка 2: ping `id:2` → `result:{}` | `v08_round6_d6_leading_zero_json_id_rejected_strictly` |

### 9.3. Проверки и повторная приёмка

- Минимальные репро R1–R4 и D1–D6 перезапущены на новых release-бинарниках: `before.json` (10/10 дефектов воспроизведены) → `after.json` (все исправлены/задокументированы; см. `round6\round6_reacceptance.md`). Оригинальные 313 программ и 507 векторов фаззеров не перезапускались целиком (их логи/репро сохранены как доказательная база Round 6); проверка исправлений выполнена минимальными репро и 10 новыми регрессионными тестами, покрывающими все 10 дефектов.
- Новый файл `tests\v08_round6_hardening.rs` — **10 тестов**; всего `cargo test --all-targets` — **146 passed, 0 failed** (было 136 + 10), два прогона подряд: 146/146 и 146/146.
- `cargo fmt --all -- --check`: PASS (exit 0). `cargo clippy --all-targets -- -D warnings`: PASS (0 warnings). `scripts\verify.ps1`: PASS — **22 checks, 0 failed**, line limit — 90 файлов `src\**\*.rs` ≤300 (максимум 300 — `codegen_py_runtime.rs`; `codegen_rust.rs` 296). `cargo build --release`: PASS.
- Smoke новых бинарников: `prism-v08.exe emit-gbnf` exit 0 (7 204 байт); `prism-mcp.exe --sandbox <fresh> --lib-dir stdlib` на `initialize`/`notifications/initialized`/`tools/list`/`ping` — exit 0, 1 994 байт stdout, 0 stderr.
- Логи: `round6_arbiter\fmt_check.log`, `clippy.log`, `cargo_test_run1.log`, `cargo_test_run2.log`, `verify_run1.log`, `release_build.log`, `before.json`, `after.json`, `smoke_gbnf.txt`, `smoke_mcp_out.txt`; сводка — `round6\round6_reacceptance.md`.

**Итоговые бинарники Round 6 (пересобраны и скопированы в корень и `dist\`):**

| Бинарник | Размер, байт | SHA-256 |
|---|---:|---|
| `prism-v08.exe` / `dist\prism-v08.exe` | 1 318 912 | `871E3E122724179BD504BD6A2ADB38F86C05E889196F448C3FA5EBB898D3D5FC` |
| `prism-mcp.exe` / `dist\prism-mcp.exe` | 1 366 528 | `5378EF4365732944EBBA9ED7FF6825A545EC547ADDB37B6FCB81584183AA9BAC` |

До Round 6: `prism-v08.exe` — `97EB163F835ADC4DFFFD61BB37B10BA31C06D4DAF7679E3B5CEF88AC19FF609F` (1 281 536 байт); `prism-mcp.exe` — `97DCEDBDEE9298D29118771CAD0AEED1300E1C3441739D7C07F9DE7B0C2A3E0D` (1 334 784 байт).

### 9.4. Честные остаточные ограничения

- **D1 (Rust `read-file`/`file-exists` через hardlink):** сгенерированный Rust обязан соблюдать `#![forbid(unsafe_code)]` и 0 внешних крейтов; стабильный `std::os::windows::fs::MetadataExt::number_of_links` недоступен (unstable), поэтому безопасно определить hardlink для чтения/существования нельзя. Применены максимальные меры: Python отклоняет hardlink для read/write/append/exists (`st_nlink > 1`) и пишет атомарно; Rust `write-file`/`append-file` используют атомарную замену temp+rename, поэтому **внешний файл через hardlink больше не изменяется**; Rust отвергает reparse/junction в корне sandbox и компонентах пути. Остаётся: Rust `read-file` может прочитать outside-файл, заранее подложенный как hardlink в `./sandbox`, а `file-exists` вернёт `true`; это не даёт записи/изменения вне sandbox и явно задокументировано. При появлении стабильного std-API или разрешении иных средств (FFI/внешний крейт) ограничение закрывается симметрично Python.
- **D4:** лимит вложенности JSON — 256; запросы глубже отклоняются `-32700` (прежнее поведение для глубины 500 не сохраняется; безопасность стека приоритетна), сервер остаётся жив.
- **D6:** строгий числовой токен по RFC 8259 (`-0`, `0.5`, `1e2` допустимы; `01`, `-01`, `1.`, `1e`, `+1` — нет); `1e999999` остаётся синтаксически валидным токеном (NOTE).
- **R2:** сериализация/порядок действуют внутри каждого сгенерированного `mod tests` (main и каждый LEL-модуль отдельно); фильтрованные запуски libtest используют мьютекс без ожидания порядка, чтобы не зависать на отфильтрованных тестах. Кросс-модульная сортировка libs vs main в общем случае может отличаться от глобальной сортировки методов Python unittest; в Round 6 фаззились программы без LEL.
- **D1 Python:** проверка `st_nlink` и последующая запись не являются общей транзакцией против злонамеренного конкурентного процесса, меняющего файл между проверкой и заменой; для статической подложенной ссылки (векторы Round 6) атака закрыта. **D3:** preflight проверяет read-only/доступ на запись и делает staging+rollback; при отказе ACL на удаление/rename после применения срабатывает откат из снимков оригиналов.

### 9.5. Итоговый вердикт Round 6

**PASS** для Prism-IR v0.8 в объёме Round 6: все 10 дефектов (R1–R4, D1–D6) исправлены и подтверждены минимальными репро до/после и 10 новыми регрессионными тестами; единственное остаточное ограничение D1 (Rust `read-file`/`file-exists` через hardlink) явно задокументировано, при этом запись/добавление вне sandbox через hardlink закрыты и Python отклоняет hardlink во всех формах. `fmt`/`clippy`/`cargo test` (146 passed дважды)/`verify.ps1` (22/0)/`cargo build --release` чистые; новые бинарники имеют SHA-256 `871E3E12…` (`prism-v08.exe`) и `5378EF43…` (`prism-mcp.exe`). Разделы 1–8 (включая 7.6/RT13) сохранены без изменений. Локальный коммит Round 6 — в ветке `feat/compiler-hardening-v06` (push не выполнялся).

---

## 10. Приложение v0.9.0 — соответствие релизу

| Поле | Значение |
|---|---|
| Релиз | Prism-IR v0.9.0 Pre-Release |
| Кодовая база аудита | v0.8 (`feat/compiler-hardening-v06`, HEAD `7013cbe`), идентична `src/`, `tests/`, `Cargo.toml`, `Cargo.lock` релиза v0.9.0 |
| Публичный коммит | docs-коммит `docs(v0.9.0): align README, SPEC_v0.9, JUDGE_REPORT_V09 and public HF links` (поверх `5954d7f`), тег `v0.9.0` |
| `dist\prism-v09.exe` | 1 318 912 B, SHA-256 `1096adfe778fdb2ccaf913f60db27fba001c3e58c7ca74f003bd8c89ba7f01db` |
| `dist\prism-mcp.exe` | 1 366 528 B, SHA-256 `4d9e3d7a07a10360f7917034c135e54cc9e605c6b9530e99d10b368e8bc8c2e2` |
| Проверки | `cargo fmt --check` PASS; `clippy -D warnings` PASS; `cargo test --all-targets` 146 passed; `scripts\verify.ps1` 22 checks / 0 failed |
| Статус | **PASS** для 6 раундов аудита; остаточные ограничения RT13, D1, RT26 задокументированы |

Аудит не выявил новых дефектов после Round 6: релиз v0.9.0 использует тот же
проверенный hardening-код (только переименованные/пересобранные бинарники и
обновлённая документация). Модель Spectrum Violet 14B v25 и датасет опубликованы
на Hugging Face (`CamoDyr/spectrum-violet-14b-v25`,
`CamoDyr/spectrum-violet-14b-v25-dataset`); их метрики и ограничения приведены в
`README.md` и `docs/SPEC_v0.9.md`.
