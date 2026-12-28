# Prism-IR: технический отчёт по ветке 7B (v0.5-rnd)

> Статус: финальный отчёт по ветке Qwen2.5-Coder-7B (v7 c1500) на ветке `v0.5-rnd`.
> Дата: 2026-12-26. Коммиты: `a5bbd04` (baseline holdout) → `7d35199` (GRPO probe) →
> `bcbb45c` (детерминизм + `--diag-mode`) → `5185c75` (RFT-пул и пилот) →
> `25efcd5` (Variant 1) → `06c75eb` (малый микс + Think) → финальный commit этого отчёта.
> Public-ветка `<PUBLIC_REPO>` (`c8f100d`) не изменялась; вся работа —
> в worktree `<REPO>`, ветка `v0.5-rnd`.

## 1. Executive summary

- **Канонический результат 7B v7 c1500 на исправленном harness:** dev-18 = **8/18 (44.4%)**
  при T=0, repair=2, v0.4.1 (`--diag-mode off`). Старые 9/18 получены до детерминизации
  harness и несопоставимы напрямую (см. §4). На holdout v0.5 (26 задач): legacy harness
  **8/26 (30.8%)**, fixed harness — **9/26 (34.6%)**; adversarial 3/3
  в обоих режимах.
- **Найден и устранён скрытый источник недетерминизма T=0:** temp-пути, Rust thread id,
  длительность libtest (`finished in Xs`), порядок параллельных тестов и `cache_prompt`.
  После исправлений два прогона 2×3 попыток побайтово совпадают (`det-v041-run{1,2}.json`).
- **Онлайн-GRPO 7B на 8 ГБ — NO-GO.** Реальные LEL-модули требуют `max_completion_length=1024`
  (p90=952); G=4 даёт 64–70 с/шаг и 7.43 GiB reserved при пороге 35–45 с и 7.6 GiB;
  G=2 — 36–50 с/шаг и почти всегда zero-variance. Выбран fallback на офлайн-RFT.
- **Офлайн-RFT:** собран пул из 500 задач с **13 536** скрытыми `assert_eq!` из эталонов
  (0 dropped, 0 overlap с holdout). Пилот N=8 T=0.75: 140.8 tok/s (parallel) против
  130.4 tok/s (n-batch; llama-server режет `n <= --parallel`), но yield 3.1% (5/160) и
  **0 на freeform/long**.
- **Repair и Think без переобучения не спасают:** repair=1 (0/93), Variant 1
  T=0.45 + selective repair=2 (4/96 → 4/96, 174 ремонта, 0 успешных),
  Direct 4/96 vs Think 5/96 (весь прирост — +1 кандидат на одной arith-задаче;
  freeform/long 0/32 в обоих плечах).
- **Рекомендация:** закрыть попытки «дожать» c1500 без изменения весов и переходить к
  Варианту A — SFT/дистилляции на эталонных данных (включая `freeform_v04`, `long_lel`,
  компактные диагностики и ` Think`-планы) с последующим повторным RFT. 14B отложена до
  feasibility-пробника (§11).

## 2. Условия и инфраструктура

| Компонент | Значение |
|---|---|
| Базовая модель | `Qwen2.5-Coder-7B-Instruct-bnb-4bit` (4-bit QLoRA) |
| Адаптер-эталон | `adapter-7b-qlora-v7/checkpoint-1500` (GGUF LoRA `prism-qwen7b-v7-c1500-lora-f16.gguf`) |
| Обучение (SFT) | Unsloth QLoRA, r=16, `target_modules` 7 проекций, seq ≤1792, lr 2e-4 (v7) |
| Inference/eval | llama-server (`llama.cpp`), GGUF Q4_K_M + LoRA F16, GBNF v0.4, ctx 8192 (eval) / 16384 parallel=4 (RFT) |
| Стек remote | Python 3.12.16, torch 2.14.1+cu132, transformers 5.18.0, trl 1.19.0, peft 0.22.0, bitsandbytes 0.51.0, unsloth 2026.12.8 |
| Железо | RTX 3060 Ti 8 ГБ (8191.5 MiB), 32 ГБ RAM, Windows; `<USER_HOME>\AppData\Local\Programs\w64devkit` rustc-линкер |
| Компилятор | Prism-IR 0.4.1 (`#![forbid(unsafe_code)]`, `--lib-dir stdlib`, 3 библиотеки: math/finance/visual), без внешних крейтов |
| Датасеты | v18: 12 345 записей (token max 1789 ≤1792); v19: 1 625; v20 micro: 3 000 |
| Коммиты ветки | `7d35199`, `bcbb45c`, `5185c75`, `25efcd5`, `06c75eb` + финальный commit |

Remote-хост: `prism-train@<train-host>` (<train-host>, Tailscale), рабочая папка
`D:\Prism-Train`. Все eval/RFT-прогоны выполнялись на нём; локальный ноутбук для
обучения не использовался.

## 3. Методология и метрики

- **Dev-18** (`training/v6_holdout_tasks.jsonl`): 18 задач — 8 `lel_hidden`, 4 `hidden`,
  3 `freeform`, 3 `adversarial`. Используется как быстрый dev-набор для выбора
  чекпоинтов/гипотез; **не** является независимым тестом.
- **Holdout v0.5** (`training/v05_holdout_tasks.jsonl`): 26 замороженных задач —
  16 `lel_hidden`, 4 `hidden`, 3 `freeform`, 3 `adversarial`; gate `eval_gate_v05.py`
  (порог combined 0.8, lel 0.8, legacy 0.75, flex 0.75, adversarial all).
- **Полный судья** для RFT: анти-вырожденность контрактов → `prism check` → `prism build`
  → `rustc --edition 2021 --test -D warnings` → встроенные `(example ...)` →
  `expected_reports`/подстроки → скрытые Rust-проверки из эталона → запрет
  `unsafe/std::net/std::process/std::fs` в исходнике/сгенерированном Rust.
- **Токен-бюджет:** все SFT/RFT записи проверяются токенизатором Qwen: prompt+completion
  ≤1792 (v18 max 1789; RFT verified ≤1792).
- **Режим генерации eval:** T=0.0, `repeat_penalty=1.08`, `n_predict=3200`, repair до 2
  попыток (`--diag-mode off` для v0.4.1; `compact` для v0.5 compact A/B).
- **Режим RFT:** llama-server `--parallel 4 --ctx-size 16384` (по 4096 токенов на слот),
  GBNF v0.4, T=0.75 (пилоты) / T=0.45 (Variant 1 и Think), `top_p=0.95/0.9`,
  `repeat_penalty=1.05`, N=8, `--n-predict 3200/1400`.

## 4. Детерминизация harness (Этап 0)

### 4.1 Найденные источники шума при T=0
1. **Временные пути в диагностике** (`C:\...\Temp\prism_eval_XXXX\module.rs`) попадали в
   `semantic_tests.message` и меняли repair-промпт между прогонами.
2. **Rust thread id** в `thread 'tests::...' (NNNNN) panicked at ...` менялся при каждом
   запуске тестового бинарника.
3. **Время libtest** в `test result: FAILED. ... finished in 0.01s` (то 0.00s, то 0.01s).
4. **Порядок вывода libtest** при параллельном запуске тестов (по умолчанию) плавал.
5. **`cache_prompt`/KV-кэш** llama-server мог влиять на генерацию при повторных запросах.
6. **Срез `[-600:]`/`[:500]` до санитизации:** разная длина temp-пути/TID сдвигала границу
   среза и снова делала текст разным.

### 4.2 Исправления
- `training/llama_client.py`: `sanitize_detail(text, td)` заменяет td (все варианты слэшей),
  temp-dir паттерны, `thread '...' (NNN) panicked` → `thread '...' panicked`,
  hex-адреса, `finished in <t>s`; применяется **до** обрезки detail во всех ветках
  (`semantic_tests`, `hidden_compile`, `hidden_tests`, `rustc`, `build`).
- `--test-threads=1` для тестовых бинарников (встроенные тесты и hidden-тесты).
- `cache_prompt: false` в запросах llama-server; `seed` пробрасывается в `query_completion`.
- `eval_lel_v04.py`: те же `--test-threads=1` и санитизация `stage_detail`.
- Компилятор: `--diag-mode compact|full` (default `full` для человека/MCP; `compact` для
  LLM-ремонта в `llama_client`). `DiagMode` проброшен через `lib.rs` → `lel_loader` →
  `type_ctx`/`type_call`/`lib_hints`; compact-подсказки короткие и канонические,
  `full` сохраняет развёрнутые подсказки MCP.

### 4.3 Проверка
- `training/test_harness_determinism.py`: 5 тестов (санитайзер путей/TID/времени/адресов,
  `diag_args`) — PASS.
- `tests/v05_diagnostics.rs`: 8 тестов (full/compact hints, CLI `--diag-mode`, повтор
  `to_f64`, битый индекс) — PASS; всего `cargo test` 77; `verify.ps1` 22/0.
- **Байтовое совпадение T=0:** 2 задачи (`hold-natural-museum-902`,
  `lel-education-1007`) × 2 прогона v0.4.1 (`--repair-attempts 2`,
  `--diag-mode off`) — JSON идентичны, кроме `elapsed_s`/`summary`:
  `training/judge_results/det-v041-run1.json` и `det-v041-run2.json`.

### 4.4 Пере-базлайн dev-18 на исправленном harness
| Конфигурация (T=0, repair=2, c1500) | Pass | first | repaired | by_kind |
|---|---|---|---|---|
| v0.4.1, `--diag-mode off` (fixed) | **8/18 (44.4%)** | 1 | 5 | hidden 1/4, lel_hidden 4/8, freeform 0/3, adversarial 3/3 |
| v0.5 compact (`--diag-mode compact`, fixed) | **7/18 (38.9%)** | 1 | 4 | hidden 1/4, lel_hidden 3/8, freeform 0/3, adversarial 3/3 |
| Старые 9/18 (legacy harness, до санитайзера) | 9/18 | 0 | 7 | hidden 2/4, lel_hidden 4/8, freeform 0/3, adversarial 3/3 |

**Вывод:** старый 9/18 был частично артефактом недетерминированного промпта; канонический
baseline c1500 — 8/18. Compact-подсказки без переобучения не улучшают c1500
(education-1007 по-прежнему FAIL на обоих стилях; museum-902 детерминированно FAIL).

## 5. SFT-линия 7B: путь к c1500 и окрестность

### 5.1 Dev-18 по чекпоинтам (T=0, repair=2, legacy harness)
| Линия/чекпоинт | Pass /18 | Примечание |
|---|---|---|
| baseline2 / v6.1 | 5 | отправная точка |
| 3B v13 (c1000) | 3 | 3B-ветка приостановлена (нет свободного цикла) |
| 7B v7 c1000 | 6 | |
| **7B v7 c1500** | **9 (legacy) / 8 (fixed)** | лучший чекпоинт; хрупкий локальный оптимум |
| 7B v7 c2000 / c2500 / c3000 / final | 5 / 8 / 6 / 7 | догоны не лучше c1500 |
| 7B v8 (resume c1500 на v19, lr 5e-5, 800 шагов) | c200 6, c400 7, c600 5, c800 6 | v19-догон ухудшил |
| 7B v20 micro (85% v18 + 15% v19, lr 1e-5, 200 шагов) | c50 6, c100 6, c150 5, c200 5 | микродоза не дала прироста |
| c1500 + repair=3 (legacy old) | 9 | новых проходов нет |
| c1500 + repair=3 + hints (legacy) | 7 | регрессия из-за раздутого промпта; откатано |

Вывод: c1500 — лучшая точка SFT-линии, но любые «догоны» без изменения данных/формата
ухудшают или не дают прироста.

### 5.2 Holdout v0.5 (заморожен, 26 задач, T=0, repair=2)
| Условие | Pass | Rate | first | repaired | by_kind |
|---|---|---|---|---|---|
| Legacy harness, v0.4.1 (`judge-v05-c1500-t0.json`) | **8/26** | 30.8% | 2 | 4 | lel_hidden 3/16, hidden 1/4, freeform 1/3, adversarial 3/3 |
| Fixed harness, v0.4.1 `--diag-mode off` (`judge-v05-c1500-fixed-t0.json`) | **9/26** | 34.6% | 2 | 5 | lel_hidden 3/16, hidden 2/4, freeform 1/3, adversarial 3/3 |

Gate `eval_gate_v05.py` (legacy): combined/lel_hidden/legacy_hidden/freeform_adversarial —
FAIL; adversarial 3/3 — PASS. Основные потери legacy: E_CHECK 9 PRIMARY, E_TEST 7,
E_HIDDEN_TEST 2; диагностические коды: E_TEST 23, E_UNKNOWN_FN 22, E_TYPE 18, E_IMPORT 4.
Fixed-анализ: primary PASS 9, E_CHECK 8, E_TEST 6, E_HIDDEN_TEST 3; коды попыток: E_TEST 24, E_UNKNOWN_FN 22, E_TYPE 18, E_HIDDEN_TEST 5, E_IMPORT 4, E_CAP_DENIED 4, E_LITERAL 3, E_CALL_ARITY 2 (`analyze-v05-c1500-fixed.json`); gate — FAIL (adversarial PASS).

## 6. Онлайн-GRPO на 8 ГБ — NO-GO

Условия: `7B v7 c1500` 4-bit, `beta=0.0` (в TRL 1.19/Unsloth 2026.12 при `beta==0`
`ref_model=None` — подтверждено в `UnslothGRPOTrainer.py`), `gradient_checkpointing=true`,
reward `full` (check+build+rustc+test) либо `shaped`. Реальные длины (train_v18):
prompt 451–706 ток.; completion p50=711, p90=952, max=1011 → `c=512` обрезает 68%,
`c=768` — 42%; нужен `c=1024`.

| Probe | c / seq | G / batch | Reward / задачи | Шаги, с | Peak alloc/reserved, GiB | Исход |
|---|---|---|---|---|---|---|
| A | 512 / 1536 | 2 / 2 | full, 8 длинных probe-задач | 65.0 (warmup), 21.6 | 6.16 / 6.35 | 100% truncated, reward 0 |
| B | 768 / 1792 | 2 / 2 | full, те же | 38.5, 89.2 | 6.58 / 6.69 | 100% truncated, reward 0 |
| C | 1024 / 1792 | 2 / 2 | full, 3 шага | 43.2, 49.7, 36.5 | 6.61 / 6.90 | 0% truncated; оба completion pass → zero_std, loss=0; reward ≈2.5 с/шаг |
| D | 1024 / 1792 | 4 / 4 | full, 2 шага | 64.4, 70.2 | 6.63 / 7.43 | все 4 pass → zero_std; reward ≈5 с/шаг |
| E | 1024 / 1792 | 2 / 2 | full, 8 dev-задач (v6) | 35.8, 5.5, 42.4 | 6.56 / 6.71 | reward 0 у обоих → loss 0 |
| F | 1024 / 1792 | 2 / 2 | shaped, те же | 35.6, **5.1**, 40.2 | 6.56 / 6.71 | шаг 2: loss −0.0797, grad_norm 1.50 (реальный градиент) |

Порог плана: 1 шаг >35–45 с или peak >7.6 ГБ → fallback. G=4: 64–70 с/шаг (>45) и
7.43 GiB reserved (впритык к 7.6). G=2 проходит по памяти (6.90 GiB), но на грани по
времени (36–50 с) и почти всегда даёт zero-variance (одна группа либо вся проходит, либо
вся падает). Реальный backward на длинных LEL ни разу не наблюдался (нулевая дисперсия);
F с shaped reward показал, что при ненулевой дисперсии backward влезает в 8 ГБ, но это
была короткая задача. **Вывод: онлайн-GRPO 7B на 8 ГБ — NO-GO; fallback — офлайн-RFT.**

Артефакты: `training/grpo_probes/grpo-probe-{a..f}.json`, `probe_{a..f}.cmd`,
`grpo_probe_tasks.jsonl`; инструментарий `training/train_grpo.py` (`--probe-json`,
per-step время/reward_seconds/пик VRAM; в probe-режиме адаптер не сохраняется).

## 7. Офлайн-RFT: пул, судья и пилоты

### 7.1 Пул и судья
- `training/rft/rft_tasks_v1.jsonl`: **500 задач** — 200 `freeform_v04` (LEL+reports),
  180 `long_lel` (4–6 функций), 120 `arith` (`generate_boundary`). Новые seed’ы
  генераторов; пересечение с train_v18/v19 по точному task исключено, overlap с
  holdout v0.5/v6 = 0.
- **13 536 скрытых `assert_eq!`** (min 8 / median 24 / max 40 на задачу; 1 692 функции,
  min 1 / median 3 / max 5 на задачу). `rft_oracle.py` парсит эталон, мутирует примеры
  (single-param мутации + grid), компилирует эталон в Rust-пробник с `catch_unwind`,
  отбрасывает panic-входы и формирует проверки, предпочитая не-example значения.
- `expected_reports`/подстроки берутся из эталона; все эталоны проходят `rft_judge`
  (0 dropped; 209 с на сборку при jobs=12).
- **Анти-вырожденность:** отклоняется функция с `(pre true)` и `(post true)` одновременно,
  а также модуль без единого нетривиального контракта; скрытые `assert_eq!` исключают
  заглушки с вырожденной логикой.
- Судья `rft_judge.py`: анти-вырожденность → `prism check/build` (compact diag) →
  `rustc --test --test-threads=1` → `expected_reports` (проверяются до hidden compile) →
  hidden Rust checks → safe-Rust проверки; возвращает structured `diagnostic` для repair.
- **Оговорка:** пул — не независимый бенчмарк; это новые seed’ы тех же семейств.

### 7.2 Пилот 20 задач (8 ff / 7 long / 5 arith, N=8, T=0.75, судья 13 536 проверок)
| Режим | Wall, с | Gen, с | tok/s | Pass /160 | Verified | By family |
|---|---|---|---|---|---|---|
| `parallel` (4 слота) | 812.7 | 727.8 | **140.8** | 5 (3.1%) | 4 (0.20/задача) | ff 0/64, long 0/56, arith 5/40 |
| `n-batch` (4+4 через `/v1/completions`) | 874.2 | 788.6 | 130.4 | 5 (3.1%) | 3 (0.15/задача) | ff 0/64, long 0/56, arith 5/40 |

- llama-server ограничивает `n <= --parallel`: запрос `n=8` при `--parallel 4` даёт
  HTTP 400 (`Field 'n': Value must be between 1 <= value <= 4`). `n-batch(4+4)` поделил
  батч на две волны; выигрыша по tok/s нет (параллельный режим даже немного быстрее за
  счёт независимых запросов). Дальше использовался `parallel`.
- Ошибки raw (parallel): E_REPORT_MISSING 78, E_CHECK 45, E_TEST 29,
  E_HIDDEN_COMPILE 3, OK 5. `--n-predict 3200` давал редкие 130–220 с выбросы на длинных
  ответах; в следующих прогонах — `--n-predict 1400`.
- Pass на arith: `rft-arith-0055` (4/8 → verified 3), `rft-arith-0103` (1/8 → 1).

### 7.3 Repair-пилоты
- **Repair=1** (12 задач: 4 ff / 4 long / 4 arith, T=0.75, `--n-predict 1400`,
  compact-диагностика, T_repair=0): initial 3/96 (3.1%) → final 3/96;
  **93 repair, 0 успешных**; wall 917 с (judge 532 с; значительная часть — компиляция
  Rust-судьёй). 55 из 96 кандидатов падали в E_REPORT_MISSING (не добавляли нужные
  файлы отчётов), 26 — E_CHECK, 12 — E_TEST.
- **Variant 1** (12 задач, **T=0.45, top_p=0.9**, `--n-predict 1400`, selective repair=2
  только для `E_CHECK` без синтаксических кодов, `E_TEST`, `E_REPORT_MISSING`,
  T_repair=0): initial **4/96 (4.2%)** → final **4/96**; **174 repair, 0 успешных**;
  verified 3 (0.25/задача); **ff 0/32, long 0/32, arith 4/32** (все проходы — arith-0055).
  Wall 1313 с (gen 382 с, repair gen 843 с, judge 931 с). Ошибки initial: E_CHECK 25,
  E_REPORT_MISSING 56, E_TEST 11, OK 4; final: E_CHECK 21, E_REPORT_MISSING 58,
  E_TEST 13, OK 4.
- **Вывод:** ни понижение температуры, ни селективный repair до 2 шагов не дают сдвига с
  нуля на freeform/long; 0 успешных ремонтов из 174 — c1500 не использует диагностику
  для починки сложных многомодульных программ без изменения весов.

## 8. Direct vs Think (плановая абляция)

Постановка (изолированная): те же 12 задач, N=8, T=0.45, top_p=0.9,
`--n-predict 1400`, один сервер; менялся только путь промпта.
- **Direct:** обычный prompt + GBNF v0.4, seed `base+i` (результат из Variant 1 initial:
  **4/96**).
- **Think (двухфазный):** фаза 1 — план ≤200 токенов с GBNF `root ::= [^()]{1,700}`
  (скобки запрещены, чтобы модель не писала Prism-код; без этой маски первый пробный
  запуск дал 100% code-like «планов» — методологическая ловушка, исправлена);
  фаза 2 — модуль с GBNF по промпту `...Return only the Prism-IR module.\nPlan:\n
  {plan}\n### Prism-IR module:\n`, тот же seed `base+i` (пары Direct/Think по seed).
- Результат Think: **5/96 (5.2%)**; все 5 проходов — `rft-arith-0055` (5/8 против 4/8
  Direct), **freeform 0/32, long 0/32**; 0/96 code-like планов (59 упёрлись в 200-токенный
  предел, 37 остановились сами); токены Think total: median 1406, max 2235, over_budget
  2/96, все 5 pass ≤1792; ошибки: E_REPORT_MISSING 32, E_CHECK 24, E_TEST 24,
  E_DEGENERATE 11, OK 5; wall 626 с (план 166 с, модуль 428 с, судья 33 с).
- **Вывод:** «тихий черновик» без обучения даёт +1 кандидат на одной задаче — в пределах
  шума; сложным freeform/long нужен либо реальный обучающий сигнал на reasoning-трейсах,
  либо более сильная/обученная модель.

## 9. Малый RFT-микс (smoke) и SFT v21

- Объединение всех verified из пилотов (parallel, n-batch, repair, Variant 1):
  **8 уникальных записей**, только `rft-arith-0055` и `rft-arith-0103` (cap 2/задача →
  4 записи).
- `training/train_rft_v21.jsonl`: **27 записей** (23 v18 replay + 4 RFT, 14.8% RFT;
  стратификация по source/family, seed 20261228).
- Token audit (`training/rft/audit_rft_v21.json`): 0 over 1792, max 1712, mean 1196.3,
  p50 1270, p95 1613.
- **SFT-свип не проводился:** 27 записей (и 4 RFT) недостаточны для содержательного
  вывода; запуск 10–20 шагов не имеет научной ценности. Пайплайн микса и аудита проверен.

## 10. Ограничения и угрозы валидности

- **Малые выборки:** dev-18 (1 задача ≈ 5.6 п.п.), holdout-26, пилоты 12–20 задач;
  один seed на прогон; выводы о freeform/long (0/64, 0/32) — бинарные при n=4–8
  задач на семейство, но согласуются между T=0.45/0.75, repair=0/1/2 и Think.
- **Legacy vs fixed harness:** старые 9/18, 8/26 и часть repair-экспериментов (repair=3,
  v8/v20) измерены до санитайзера; в таблицах они помечены отдельно.
- **GRPO:** длинный шаг с ненулевым градиентом не наблюдался (zero-variance); время
  шага в основном отражает генерацию + reward, а не полный цикл с backward.
- **RFT-пул:** сгенерирован из тех же семейств генераторов, что v18/v19, новые seed’ы;
  это не независимый тест обобщения.
- **Repair/Think:** repair-судья тяжёлый по времени (Rust-компиляция на каждого
  кандидата); Think-фаза плана ограничена GBNF `[^()]` (формат плана), токен-бюджет
  Think нарушен в 2/96 (2235 max), хотя все прошедшие ≤1792.
- **Квантование:** 7B в 4-bit NF4 и GGUF Q4_K_M; выводы относятся к этой конфигурации,
  а не к 7B в FP16.

## 11. Рекомендации следующего витка

### Вариант A (основной): SFT/дистилляция на эталонных данных + повторный RFT
1. Собрать учебный датасет: эталонные решения `freeform_v04`, `long_lel`, `arith`
   (v18/v19-генераторы с новыми seed’ами) + **компактные диагностики** (v0.5
   `--diag-mode compact`) + двухфазные `Think`-траектории (план ≤150–200 токенов + модуль),
   с токен-аудитом ≤1792 и гигиеной против holdout.
2. Провести SFT-раунд на 7B (controllable: сначала resumе c1500 vs свежий LoRA, короткий
   свип 50–200 шагов, lr 1.5e-5; dev-18/fixed + holdout/fixed как gate).
3. Повторить RFT (N=8, T=0.45–0.75, selective repair) уже на обновлённой модели; цель —
   ≥0.4–0.5 verified/задача и ненулевой проход на freeform/long. Только после этого
   включать Think-обучение (`--include-reasoning`).
4. Критерии остановки: если SFT-раунд не улучшает fixed holdout и RFT не даёт сдвига
   freeform/long — переходить к варианту B/C, не тратить GPU на повторы.

### Вариант B (отложено): 14B QLoRA — только через feasibility-пробник
- 14B 4-bit ≈8.5–9.5 ГБ только весов; на 8 ГБ VRAM база не помещается → потребуется
  CPU offload (32 ГБ RAM) и seq ≤512–1024, что ломает Prism (prompt 600–700 + модуль
  800–1100). Ночной прогон на 3060 Ti **не обещать**.
- Если рассматривать: сначала 1–2 шага QLoRA (seq 1536/1792 или 1024), замерить peak VRAM
  и с/шаг; go/no-go пороги (ориентир: peak ≤7.6 ГБ и шаг ≤ 2–3× от 7B; иначе — аренда
  GPU ≥16–24 ГБ или отказ).

### Вариант C (отложено): 14B GGUF-инференс как teacher/zero-shot
- 14B Q4_K_M GGUF ~8.8–9.0 ГБ: llama.cpp с частичным offload (`--n-gpu-layers`), 32 ГБ RAM.
  Прогнать 6–12 задач (2 ff / 2 long / 2 arith) при T=0, repair=2, замерить tok/s и pass.
- Go, если 14B zero-shot даёт ≥2× pass c1500 или первые проходы на freeform/long → тогда
  использовать как teacher для RFT-дистилляции 7B или как основную модель; иначе не
  тратить ресурсы.

## 12. Приложения

### 12.1 Индекс артефактов
- Детерминизм и пере-базлайн: `training/judge_results/det-v041-run{1,2}.json`,
  `judge-7b-v7-c1500-fixed-v041-t0.json`, `judge-7b-v7-c1500-v05compact-t0.json`,
  `analyze-7b-v7-c1500-{fixed-v041,v05compact}.json`,
  `compare-7b-v7-c1500-fixed-v041-vs-v05compact.txt`, `training/test_harness_determinism.py`.
- Holdout v0.5: `training/judge_results/judge-v05-c1500-t0.json`,
  `judge-v05-c1500-fixed-t0.json`, `analyze-v05-c1500*.json`,
  `gate-v05-c1500*.json`, `training/v05_holdout_tasks.jsonl`.
- Dev-18 матрица: `training/judge_results/judge-7b-v7-*.json`, `judge-7b-v8-*.json`,
  `judge-7b-v20-*.json`, `judge-3b-v13*.json`, `baseline2-v61-t0.json`.
- GRPO: `training/grpo_probes/grpo-probe-{a..f}.json`, `probe_{a..f}.cmd`,
  `grpo_probe_tasks.jsonl`; `training/train_grpo.py --probe-json`.
- RFT: `training/rft/rft_tasks_v1.jsonl`, `rft_pool_summary_v1.json`,
  `pilot_{parallel,n,repair}_*`, `exp_t045_repair2_*`, `think_*`,
  `rft_verified_small.jsonl`, `audit_rft_v21.json`, `README.md`;
  `training/train_rft_v21.jsonl`, `train_rft_v21_summary.json`.
- Код RFT/Think: `training/make_rft_pool.py`, `rft_oracle.py`, `rft_judge.py`,
  `rft_generate.py`, `rft_mix_v21.py`, `think_pilot.py`, `test_rft_judge.py`.

### 12.2 Команды воспроизведения (remote)
```powershell
# SFT dev/holdout eval (fixed harness, server start-7b-v7-c1500.cmd on 127.0.0.1:8080)
D:\Prism-Train\venv\Scripts\python.exe -u D:\Prism-Train\training\eval_lel_v04.py `
  --tasks D:\Prism-Train\training\v05_holdout_tasks.jsonl `
  --endpoint http://127.0.0.1:8080/completion --prism D:\Prism-Train\prism-v041.exe `
  --lib-dir D:\Prism-Train\stdlib --grammar-file D:\Prism-Train\release\prism_v0.4.gbnf `
  --out D:\Prism-Train\logs\judge-v05-c1500-fixed-t0.json --temperature 0.0 `
  --repeat-penalty 1.08 --repair-attempts 2 --n-predict 3200 --diag-mode off

# RFT pilot (server start-7b-v7-c1500-rft.cmd: --parallel 4 --ctx-size 16384)
D:\Prism-Train\venv\Scripts\python.exe -u D:\Prism-Train\training\rft_generate.py `
  --tasks D:\Prism-Train\training\rft\rft_repair_pilot_tasks.jsonl `
  --prism D:\Prism-Train\prism-v05.exe --lib-dir D:\Prism-Train\stdlib `
  --grammar-file D:\Prism-Train\release\prism_v0.4.gbnf --tokenizer <...\tokenizer.json> `
  --n 8 --temperature 0.45 --top-p 0.9 --n-predict 1400 --repair-attempts 2 `
  --repair-error-codes E_CHECK,E_TEST,E_REPORT_MISSING --request-mode parallel --concurrency 4

# Think pilot (same server)
...\python.exe -u D:\Prism-Train\training\think_pilot.py --tasks <...\rft_repair_pilot_tasks.jsonl> `
  --prism D:\Prism-Train\prism-v05.exe --lib-dir D:\Prism-Train\stdlib `
  --grammar-file D:\Prism-Train\release\prism_v0.4.gbnf --tokenizer <...\tokenizer.json> `
  --n 8 --temperature 0.45 --top-p 0.9 --plan-max-tokens 200 --module-max-tokens 1400
```

### 12.3 Глоссарий
- **LEL** — Library Embedding Layer (`(use ...)`), **GBNF** — грамматика llama.cpp.
- **E_CHECK/E_TEST/E_HIDDEN_TEST/E_REPORT_MISSING/E_DEGENERATE** — коды судьи RFT;
  **fixed harness** — после санитайзера и `--test-threads=1`; **legacy harness** — до него.
- **RFT** — rejection-sampling fine-tuning (отбор прошедших `rft_judge` кандидатов);
  **RLVR** — RL с проверяемой награду; **Think** — двухфазный план → модуль.
