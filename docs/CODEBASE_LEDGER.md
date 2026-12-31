# Codebase ledger

| Path | Responsibility |
|---|---|
| `crates/ftrclear-core/src/lib.rs` | Typed market inputs, validation, directional exposures, separation, LP state, duals, sequential allocation and funding |
| `crates/ftrclear-cli/src/main.rs` | JSON boundary and nonzero error exit |
| `crates/ftrclear-core/tests/market.rs` | Analytic auction and kernel regressions |
| `benchmarks/kernel.rs`, `reference.c` | In-process Rust and C timers over identical native-endian binary arrays |
| `benchmarks/check.py` | Full SciPy LP, dual certificate checks, IEEE DC sensitivities, NumPy timing and result writer |
| `scripts/verify.sh` | Local workflow and tracked-file checks, formatting, locked release build and tests, parity and timing |

## Invariants

Each accepted cut is unique in (period, scenario, line, direction). A nonterminal separation pass adds at least one row from a finite set. After the ARR floor is fixed, the volume objective goes through the same separation loop. A failed solve or unresolved violation returns an error.

For m lines, q active options and k outages the screen retains O(mq + m) working storage per period. Signed flows aggregate before redistribution. Option flows stay path-specific through the positive-part operation. The eight-lane reduction and scalar remainder allocate no heap memory. LP construction, row insertion and result collection allocate outside that loop.

## Local verification receipt

`scripts/verify.sh` passed on the [recorded host](../benchmarks/results.json).

- Nine Rust integration tests cover opposing options, priced counterflow, inter-round capacity, common ARR floors and priority, realized shortfall, repeated separation, invalid inputs, tied bids and vector tails.
- SciPy checks two example rounds including awards, nodal duals and product prices. Twelve seeded two-round stress cases check bid bounds, every directional constraint, welfare and primal/dual equality using the returned shadows. Both LP interfaces use HiGHS with independent matrix construction.
- Nine measured passes after warmup compare directional checksums exactly across Rust, C and NumPy. Raw seconds, versions and medians are in the linked JSON. Verification replaces that file on each run.
