# Codebase ledger

Updated 2026-12-31 on `main`. The [local verification script](../scripts/verify.sh) is the release gate. No hosted workflows are used.

| Path | Responsibility |
|---|---|
| `crates/ftrclear-core/src/lib.rs` | Typed auction, priority allocation, SFT separation, HiGHS, pricing and funding |
| `crates/ftrclear-core/src/dc.rs` | Connected DC grid, reduced SVD, PTDFs and single-outage LODFs |
| `crates/ftrclear-core/src/history.rs` | Plain and gzip CSV readers, complete hours, bounded historical option screen |
| `crates/ftrclear-cli/src/main.rs` | JSON and CSV commands, nonzero on invalid input |
| `crates/ftrclear-core/tests/market.rs` | Analytic auction and vector-tail regressions |
| `data/MANIFEST.md` | EIA-930 origins, hashes, dates, timestamp definitions and missing data |
| `benchmarks/kernel.rs`, `benchmarks/reference.c` | Rust and Clang in-process timers, all directional peaks and awards |
| `benchmarks/check.py` | Independent SciPy LP and pivoted QR, exhaustive NumPy screen, receipt generation |
| `benchmarks/results.json` | Recorded hardware, versions, input hashes, empirical aggregates, nine samples per task and engine, checksums and errors |

## Invariants and fixes verified 2026-12-31

- Both clearing entry points require feasible existing rights. A new counterflow cannot repair an invalid initial book. ARR nominations are obligations of at least 1e−7 MW. Each stage fixes its common fraction before maximizing volume. Both objectives pass through separation.
- Cuts are unique in period, scenario, line and direction. Each nonterminal separation pass adds at least one row from a finite set. The outaged line is absent in both the separator and oracle. Previously a zero-rated self row could make the oracle report a false zero margin.
- Signed obligations aggregate by nodal injections and flowgates by line. Only identical directed option paths can aggregate before the positive part. Zero positions are compacted on each scan. The auction retains base option flows per period. The independent historical replay precomputes all scenario sensitivities.
- Settlement totals use compensated sums. Awards, ARR floors, duals and the LP gap are checked before returning. Multiple optimal portfolios or prices can occur. The mixed-round oracle checks the dual certificate instead of requiring identical bases.
- The reduced DC matrix must have full rank at relative threshold 1e−12 and maximum conservation residual at most 1e−8. Exclude and report outage denominators within 1e−8 of zero. The bundled case had rank 117, 186 lines, 177 retained outages and nine exclusions. Pivoted QR agreed with SVD within 1e−10 for every PTDF and LODF entry.
- Historical screening uses subadditivity of the positive part. Each block's upper bound uses its base maximum plus the absolute LODF times the appropriately directed outaged-line maximum. Guard rounding outward. Skip only when both bounds are below the current peaks. Thread workers own disjoint state slices. No heap allocation occurs in the path-by-hour loop.

## Verification receipt, 2026-12-31

- Nine Rust integration tests passed. SciPy assembled the full LP for 28 mixed-rights rounds including partial ARR allocation. The analytic and seeded regression tolerances are separate from the 1e−10 empirical benchmark threshold.
- The old rounded unit-option timing has been replaced. The EIA panel supplies 140,980 coincident transfers. Rust and C used the same bounded screen. NumPy checked all 65,862 directional peaks exhaustively. All 39 auction awards and welfare were checked against full-matrix HiGHS in C and SciPy. The recorded Rust auction added 320 cuts in three solves. See the [receipt](../benchmarks/results.json) for all errors and raw samples.
- Manual CLI checks confirmed duplicate rejection, missing-row counting, rejection of a rank-deficient grid, and exact agreement between the screen CSV and the timed Rust array. Rustfmt, Clippy with warnings denied and Ruff passed.
- The local gate writes disposable matrices, generated auction inputs and fresh timings in `target/`. Only `--record` replaces the tracked receipt. Recheck README numbers after recording. Rscript was absent on the measured host.

## Scope, 2026-12-31

Observed US balance and interchange data provide no auction orders or transmission ratings. The IEEE mapping, utilization-weighted bids and uniform ratings are scenario assumptions. No inference about a specific ISO's awards, revenue adequacy or tariff compliance follows from this benchmark. Dense SVD and explicit historical sensitivity storage limit network size. Only supplied contingencies are enforced when loading a PTDF network directly.
