# ftrclear-rs

Clear continuous FTR, CRR and TCC auctions with a base-case and N−1 simultaneous feasibility test (SFT). The Rust library reserves ARR nominations, clears sequential rounds and reports awarded MW, congestion prices and realized funding. The CLI also builds DC sensitivities and replays hourly bilateral transfers.

## Build and run

Use stable Rust, CMake, a C++ compiler and libclang. Cargo builds HiGHS. Local verification also needs rustfmt, Clang and Python 3.12 with NumPy, pandas and SciPy. The recorded versions are in [results.json](benchmarks/results.json).

```sh
cargo build --release --locked
target/release/ftrclear < examples/auction.json
target/release/ftrclear balance data/ercot_hourly_2025.csv
target/release/ftrclear interchange data/interchange_2025.csv.gz
./scripts/verify.sh
target/release/ftrclear target/auction.json
target/release/ftrclear screen target/auction.json target/buses.json data/interchange_2025.csv.gz > target/peaks.csv
```

The [example auction](examples/auction.json) settles 200 in obligations and 780 in options against rent of 800, leaving a shortfall of 180 in the supplied currency units. Verification builds the separate IEEE 118-bus auction and bus map under `target/`. The screen command uses only the network from that auction and writes one row per scenario and surviving line.

## 2025 grid observations

[US EIA-930 extracts and source hashes](data/MANIFEST.md). Each balance series spans 8,760 one-hour intervals. Wind and solar exclude units with integrated battery storage. Net demand here subtracts those two series from demand. Times are hour starts in fixed local standard time.

| Area | Demand MWh | Wind MWh | Solar MWh | Wind + solar / demand | Peak MW (LST) | Peak net MW (LST) |
|---|---:|---:|---:|---:|---|---|
| ERCOT | 487,957,087 | 115,133,475 | 67,475,775 | 37.42% | 83,597 (2025-08-18 16:00) | 69,167 (2025-02-20 07:00) |
| PJM | 843,194,057 | 32,123,241 | 24,673,490 | 6.74% | 160,560 (2025-06-23 16:00) | 150,466 (2025-06-24 18:00) |

ERCOT's demand peak occurred in August, while its net peak occurred in February. PJM's net peak followed its demand peak by one day and two hours. The staged extracts interpolate 24 ERCOT hours and one PJM hour. None is a peak shown above.

| Interchange panel | Count |
|---|---:|
| Reported interface-hour rows | 175,200 |
| Missing MW | 1,907 |
| UTC hour ends with incomplete coverage | 1,712 |
| Complete hours across all 20 interfaces | 7,049 |
| Transfers in the joint screen | 140,980 |

CSV readers accept plain or gzip input. Blank, NA, N/A, NaN and null MW fields cause the balance reader to skip the row and the interchange reader to exclude the entire affected hour. The latter rejects duplicate and reciprocal interface keys. The manifest specifies timestamp conventions and exact columns.

## Library and inputs

In a Rust application, depend on `ftrclear-core` and use typed inputs or deserialize the [example](examples/auction.json) with serde_json.

```rust
use ftrclear_core::{Auction, Report};

fn run(input: &str) -> Result<Report, String> {
    let market: Auction = serde_json::from_str(input).map_err(|e| e.to_string())?;
    market.run()
}
```

Use `Network::clear(fixed, bids)` for a single round. Indices are zero-based. PTDF rows are branches and columns are nodal injections against one common slack. Each row of `limits` gives symmetric MW ratings in on/off order. Each outage supplies its line index, LODF column (self entry −1) and replacement ratings. Omit islanding outages and provide all other contingencies to be enforced.

A bid specifies positive MW, total value **per MW for the product term**, and class `On`, `Off` or `All`. The last reserves the same quantity in both periods and earns its bid value once. Missing value defaults to zero. Obligations and options take a source and sink. A flowgate takes a branch and direction ±1 and represents signed branch capacity with LODF redistribution.

## Clearing model

For transfer vector $h_b=H_{:,s}-H_{:,t}$ (or a signed unit vector for a flowgate), outage $k$ changes monitored exposure to $a_{lb}=h_{lb}+L_{lk}h_{kb}$. Base exposure is $h_{lb}$. For each active period, scenario, surviving line and direction $d\in\{-1,1\}$ the SFT imposes

$$
\sum_{b\in\mathrm{signed}} d a_{lb}x_b+
\sum_{b\in\mathrm{options}}\max(0,d a_{lb})x_b\le F_l.
$$

Independent option exercise maximizes each directional loading. Nonnegative awards make each resulting cut linear. HiGHS maximizes $\sum_b v_b x_b$ over new awards bounded by requested MW. Earlier awards stay fixed. After each solve the separator scans every supplied state, adds the worst missing violation per branch, direction and period, and reoptimizes until all margins are at least −1e−7 MW. Only base option exposures are stored between scans.

* **ARR**. Stage 1A precedes 1B. Each stage maximizes the minimum nomination fill fraction, fixes that floor, then maximizes total awarded MW. Awards reserve capacity as self-scheduled obligations. Callers supply eligible nominations.
* **Prices**. For each period the nodal vector is $-\sum_r \mu_r d_r H_r$ with post-contingency PTDF rows and nonnegative capacity duals. An obligation pays sink minus source. Product prices sum the individual cut coefficients times their duals across covered periods, including positive parts for options. Scenario zero is base, followed by outages in input order.
* **Funding**. Supply one settlement per realized interval with class, nodal congestion prices, signed branch prices and available congestion rent in consistent interval units. Balance equals rent less signed obligation spreads, positive option spreads and directed flowgate payouts, each scaled by MW. A balance below −1e−7 flags a shortfall.

Each round also reports the limiting directional cut, total congestion charge (award times product price summed across bids) and absolute primal-dual gap. The dual bound accounts for prior reservations and new bid caps. Settlement output separates the three payout components. Each empty stage has a null entry in `arr_min_fill`.

Use `ftrclear dc grid.json` or `dc::Grid::build` to build a network from `buses`, `slack` and a `branches` array. Each branch requires zero-based `from` and `to`, per-unit `reactance`, positive `tap` (1 for nominal), and two-element MW arrays `limits` and `emergency`. Supply the returned `network` in the auction. The SVD rejects rank loss at a relative threshold of 1e−12. Outages with an absolute LODF denominator at most 1e−8 appear in `excluded_outages`. Review those exclusions before clearing.

## Same-host benchmarks

[Recorded 2026-12-31](benchmarks/results.json) on an Apple M5 Max, macOS 27.3.1, 18 cores. Each process warms up once and times nine in-process runs. Startup, parsing, DC construction and file I/O are excluded. Speedup divides each median by Rust's median for the same task. Errors are absolute maxima against Rust across every output and run.

| Task | Implementation | Median ms | Rust speedup | Max absolute difference |
|---|---|---:|---:|---:|
| Hourly N−1 peaks | Rust 1.98.1 | 9.628 | 1.00× | 0 |
| Hourly N−1 peaks | Apple Clang 21 | 9.992 | 1.04× | 0 |
| Hourly N−1 peaks | NumPy 2.6.0 | 176.995 | 18.38× | 3.64e-12 |
| Auction | Rust 1.98.1 | 2.448 | 1.00× | 0 |
| Auction | Apple Clang 21 | 215.443 | 87.99× | 5.68e-13 |
| Auction | SciPy 1.18.1 | 304.420 | 124.33× | 6.25e-13 |

**Hourly screen.** Map alphabetically sorted balancing authorities to evenly spaced indices in the sorted list of online generator buses in [MATPOWER case118](benchmarks/case118.m). Replay each signed measurement as an option in its observed direction. Compute forward and reverse peak MW across hours for each of 186 base lines and 185 surviving lines in each of 177 outages. All 65,862 peaks are checked individually. The means of the forward and reverse peaks were 1,160.403 and 1,274.220 MW.

Rust (`-C target-cpu=native`, fat LTO, one codegen unit) and C (`clang -O3 -mcpu=native`) use eight workers, fused multiply-adds and 64-hour blocks. Both compute base block maxima inside the timer. For each outage, the base peak plus the absolute LODF times the relevant outaged-line peak bounds the block's loading. Blocks that cannot improve either peak are skipped. NumPy computes the exhaustive positive-part products with Accelerate BLAS. No PTDF or LODF rounding is applied.

**Auction.** Each nonzero directed series produces one On option. Requested MW is its peak and value per MW is its mean divided by its peak, counting opposite-direction hours as zero. Case118 has zero normal ratings, so the scenario uses the panel's mean absolute interchange (771.672 MW) for all normal and emergency limits. The result is 39 bids, 4,217.569 MW awarded and an objective of 1,710.112. The comparison checks every award and the objective at an absolute tolerance of 1e−10.

Rust generated 320 capacity cuts in three solves. C and SciPy received a preassembled matrix with all 65,862 directional rows for the active period. Timings include model loading and optimization. Rust and C use HiGHS 1.16.1, SciPy uses HiGHS 1.12.0. The clearing speedup measures the benefit of lazy constraint generation on this book. It cannot isolate language or compiler performance. Rscript was unavailable on the recorded host.

`./scripts/verify.sh` checks the data hashes, builds and tests locally, compares the SVD network with pivoted QR, verifies two-stage ARR and mixed-rights rounds against SciPy, then writes fresh results to `target/results.json`. Use `./scripts/verify.sh --record` to replace the published JSON after parity passes. Recompute the tables when updating the receipt.

## Limits

The hourly transfers and balance data are observations. The mapping, ratings and bid rules define a stress scenario. They cannot identify actual grid constraints, auction prices or participant behavior. The DC model assumes a connected lossless network with fixed taps. Supplied sensitivities require independent topology validation. Islanding contingencies, AC dispatch, integer bids, credit, tariff-specific eligibility, ARR distributions and uplift are outside the model. Degenerate LPs can have multiple valid portfolios and duals. The reported errors measure numerical agreement. Regression standard errors do not apply to this deterministic optimization.

Code is MIT licensed. The [upstream case file](https://github.com/MATPOWER/matpower/blob/master/data/case118.m) retains its source attribution. See the [ledger](docs/CODEBASE_LEDGER.md) for verification details.
