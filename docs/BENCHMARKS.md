# Prism-IR — сводный scoreboard (ветка v0.5-rnd)

> Обновлено: 2026-12-26. Состояние на коммите `06c75eb` + финальный отчёт.
> Подробный разбор — [`docs/TECHNICAL_REPORT_7B.md`](TECHNICAL_REPORT_7B.md).
> Разные suite **не смешиваются**: у каждого свои задачи, метрика и условия запуска.

## 1. Dev-18 (`training/v6_holdout_tasks.jsonl`, 18 задач, T=0, repair=2)

Состав: 8 `lel_hidden`, 4 `hidden`, 3 `freeform`, 3 `adversarial`.
Метрика — pass/total (задача засчитывается при полном прохождении проверок: check →
build → rustc → tests → hidden → report, для adversarial — safe Rust/raw).

| Линия / чекпоинт | Pass /18 | % | Harness | Артефакт |
|---|---:|---:|---|---|
| baseline2 / v6.1 (3B/7B исходный) | 5 | 27.8 | legacy | `judge_results/baseline2-v61-t0.json` |
| 3B v13 (c1000) | 3 | 16.7 | legacy | `judge_results/judge-3b-v13-c1000-t0.json` |
| 7B v7 c1000 | 6 | 33.3 | legacy | `judge_results/judge-7b-v7-c1000-t0.json` |
| 7B v7 c1500 | 9 | 50.0 | legacy | `judge_results/judge-7b-v7-c1500-t0.json` |
| 7B v7 c2000 | 5 | 27.8 | legacy | `judge_results/judge-7b-v7-c2000-t0.json` |
| 7B v7 c2500 | 8 | 44.4 | legacy | `judge_results/judge-7b-v7-c2500-t0.json` |
| 7B v7 c3000 | 6 | 33.3 | legacy | `judge_results/judge-7b-v7-c3000-t0.json` |
| 7B v7 final | 7 | 38.9 | legacy | `judge_results/judge-7b-v7-final-t0.json` |
| 7B v8 c200 / c400 / c600 / c800 | 6 / 7 / 5 / 6 | — | legacy | `judge_results/judge-7b-v8-c*-t0.json` |
| 7B v20 micro c50 / c100 / c150 / c200 | 6 / 6 / 5 / 5 | — | legacy | `judge_results/judge-7b-v20-c*-t0.json` |
| 7B v7 c1500 + repair=3 | 9 | 50.0 | legacy | `judge_results/judge-7b-v7-c1500-r3old-t0.json` |
| 7B v7 c1500 + repair=3 + hints | 7 | 38.9 | legacy | `judge_results/judge-7b-v7-c1500-r3hints-t0.json` |
| **7B v7 c1500, v0.4.1** | **8** | **44.4** | **fixed** | `judge_results/judge-7b-v7-c1500-fixed-v041-t0.json` |
| 7B v7 c1500, v0.5 compact (`--diag-mode compact`) | 7 | 38.9 | fixed | `judge_results/judge-7b-v7-c1500-v05compact-t0.json` |
| 7B v7 c1500, v0.5 full hints | 7 | 38.9 | legacy | `judge_results/judge-7b-v7-c1500-v05diag-t0.json` |

Fixed harness = санитайзер temp-путей/PID/времени + `--test-threads=1` + `cache_prompt=false`.
Legacy-числа до детерминизации несопоставимы напрямую (см. §3).

## 2. Holdout v0.5 (`training/v05_holdout_tasks.jsonl`, 26 задач, T=0, repair=2)

Состав: 16 `lel_hidden`, 4 `hidden`, 3 `freeform`, 3 `adversarial`. Модель — 7B v7 c1500
(GGUF Q4_K_M + LoRA F16), v0.4.1, `--diag-mode off`.

| Условие | Pass /26 | % | first | repaired | lel_hidden | hidden | freeform | adversarial | Gate |
|---|---:|---:|---:|---:|---|---|---|---|---|
| Legacy harness | 8 | 30.8 | 2 | 4 | 3/16 | 1/4 | 1/3 | 3/3 | FAIL (adversarial PASS) |
| **Fixed harness** | **9** | **34.6** | **2** | **5** | **3/16** | **2/4** | **1/3** | **3/3** | **FAIL (adversarial PASS)** |

Legacy-ошибки: primary E_CHECK 9, PASS 8, E_TEST 7, E_HIDDEN_TEST 2; диагностические коды:
E_TEST 23, E_UNKNOWN_FN 22, E_TYPE 18, E_IMPORT 4, E_HIDDEN_TEST 3, E_LITERAL 3, E_DEPTH 3,
E_CALL_ARITY 2, E_CAP_DENIED 2. Fixed-анализ — `judge_results/analyze-v05-c1500-fixed.json`.

## 3. Harness A/B и детерминизм

| Проверка | Результат | Артефакт |
|---|---|---|
| T=0, 2 задачи × 2 прогона (v0.4.1, repair=2) | побайтово идентичны (кроме elapsed/summary) | `judge_results/det-v041-run{1,2}.json` |
| dev-18 c1500 v0.4.1 off (fixed) | 8/18 | `judge_results/judge-7b-v7-c1500-fixed-v041-t0.json` |
| dev-18 c1500 v0.5 compact (fixed) | 7/18 | `judge_results/judge-7b-v7-c1500-v05compact-t0.json` |
| Unit-тесты санитайзера/диагностик | 5 + 8 PASS | `training/test_harness_determinism.py`, `tests/v05_diagnostics.rs` |
| Компилятор/репозиторий | cargo test 77, verify.ps1 22/0 | `bcbb45c` |

## 4. GRPO 7B (c1500, 4-bit, RTX 3060 Ti 8 ГБ) — NO-GO

`beta=0.0` → `ref_model=None`; `gradient_checkpointing=true`; `max_completion_length=1024`
(реальные completion: p50 711 / p90 952 / max 1011; c=512/768 обрезают LEL-модули).
Порог плана: шаг >35–45 с или peak >7.6 ГиБ → fallback на офлайн-RFT.

| Probe | c / seq | G / batch | Reward / задачи | Шаги, с | Peak alloc/res, ГиБ | Исход |
|---|---|---|---|---|---|---|
| A | 512 / 1536 | 2 / 2 | full, 8 длинных | 65.0, 21.6 | 6.16 / 6.35 | 100% truncated, reward 0 |
| B | 768 / 1792 | 2 / 2 | full, 8 длинных | 38.5, 89.2 | 6.58 / 6.69 | 100% truncated |
| C | 1024 / 1792 | 2 / 2 | full, 3 шага | 43.2, 49.7, 36.5 | 6.61 / 6.90 | zero_std; reward ≈2.5 с/шаг |
| D | 1024 / 1792 | 4 / 4 | full, 2 шага | 64.4, 70.2 | 6.63 / 7.43 | zero_std; reward ≈5 с/шаг |
| E | 1024 / 1792 | 2 / 2 | full, dev-задачи | 35.8, 5.5, 42.4 | 6.56 / 6.71 | reward 0, loss 0 |
| F | 1024 / 1792 | 2 / 2 | shaped, dev-задачи | 35.6, **5.1**, 40.2 | 6.56 / 6.71 | шаг 2: loss −0.0797, grad_norm 1.50 |

Артефакты: `training/grpo_probes/grpo-probe-{a..f}.json`.

## 5. Офлайн-RFT и Think-пилоты (7B c1500, GBNF v0.4)

Пул: `training/rft/rft_tasks_v1.jsonl` — 500 задач (200 `freeform_v04`, 180 `long_lel`,
120 `arith`), **13 536** скрытых `assert_eq!`, 0 dropped, 0 overlap holdout; все эталоны
проходят `rft_judge`. Оговорка: это пилотный пул генераторов, не независимый бенчмарк.

| Эксперимент | Условия | Pass | Verified | Скорость / время | Вывод |
|---|---|---:|---:|---|---|
| Пилот 20 задач, `parallel` | N=8, T=0.75, top_p .95, c=1024, n_predict 3200 | 5/160 (3.1%) | 4 (0.20/задача) | 140.8 tok/s; wall 812.7 с | ff 0/64, long 0/56, arith 5/40 |
| Пилот 20 задач, `n-batch(4+4)` | то же, `/v1/completions` | 5/160 (3.1%) | 3 | 130.4 tok/s; wall 874.2 с | `n <= --parallel`; n=8 → HTTP 400 |
| Repair=1 (12 задач) | T=0.75, T_repair=0, n_predict 1400 | 3/96 → 3/96 | 3 | wall 917 с; 93 ремонта | 0 спасённых ремонтов |
| **Variant 1** (12 задач) | T=0.45, top_p .9, selective repair=2 (E_CHECK/E_TEST/E_REPORT_MISSING) | **4/96 (4.2%)** | 3 | wall 1313 с (repair gen 843 с) | 174 ремонта, 0 успешных; ff 0/32, long 0/32, arith 4/32 |
| **Think** (12 задач) | тот же Direct + план ≤200 ток. (GBNF `[^()]{1,700}`) → модуль GBNF | **5/96 (5.2%)** | 5 (в бюджете) | wall 626 с (план 166, модуль 428) | +1 кандидат на arith-0055 (5/8 vs 4/8); ff/long 0/32; over_budget 2/96 |
| Малый микс v21 (smoke) | 8 уникальных verified (2 arith) → 23 v18 + 4 RFT | — | 27 записей | token audit: max 1712, 0 over 1792 | 14.8% RFT; SFT-свип не запускался |

Артефакты: `training/rft/pilot_{parallel,n,repair}_{stats,verified}.jsonl`,
`training/rft/exp_t045_repair2_{stats.json,verified.jsonl,candidates.jsonl}`,
`training/rft/think_{summary.json,verified.jsonl,candidates.jsonl}`,
`training/rft/rft_verified_small.jsonl`, `training/rft/audit_rft_v21.json`,
`training/train_rft_v21.jsonl`, `training/rft/README.md`.

## 6. Исторический suite v0.1 (`training/benchmark_tasks.jsonl`, 12 задач, first-try, без repair)

Граница версий: это старый suite эпохи v0.1–v0.3 (свободный синтаксис/первые генераторы);
он **не** сравним с dev-18/holdout v0.5 (v0.4 LEL) и приведён только для истории.
Источник — `training/results/bench-*.json`; runbook — `training/BENCHMARK.md`.

| Модель / адаптер | T | Check pass | Semantic pass | Ошибки |
|---|---:|---:|---:|---|
| 3B base | 0 | 0/12 | 0/12 | E_IDENT 12 |
| 3B GRPO v1 / v2 / v3 / v4 | 0 | 8 / 9 / 10 / 9 | 8 / 9 / 9 / 9 | синтаксис/типы/E_HIDDEN_TEST |
| 3B QLoRA v2 / v3 / v4 / v5 / v6 | 0 | 0 / 3 / 9 / 9 / 9 | 0 / 3 / 8 / 9 / 9 | E_EXAMPLE/E_SYNTAX/E_TYPE |
| 3B QLoRA v7 / v8 / v9 / v10 / v11 / v12 | 0 | 11 / 11 / 11 / 12 / 11 / 12 | 11 / 11 / 11 / 12 / 11 / 12 | E_TYPE/E_SYNTAX |
| 7B QLoRA v1 / v2 / v3 | 0 | 12 / 12 / 12 | 12 / 12 / 12 | — |

## 7. Связанные документы

- [`docs/TECHNICAL_REPORT_7B.md`](TECHNICAL_REPORT_7B.md) — полный технический отчёт по ветке 7B.
- [`training/BENCHMARK.md`](../training/BENCHMARK.md) — runbook исторического v0.1-бенчмарка и ссылка сюда.
- [`training/rft/README.md`](../training/rft/README.md) — пул/судья/пилоты RFT и Think.
