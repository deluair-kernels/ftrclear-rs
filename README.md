# ftrclear-rs

Continuous FTR, CRR and TCC auctions on a supplied DC network. The Rust library clears sequential rounds, allocates priority ARR nominations, returns congestion prices and checks realized funding. The CLI reads one JSON auction from stdin and writes one JSON report to stdout.

## Run

Use a current stable Rust toolchain, CMake, a C++ compiler and libclang. Cargo builds the bundled HiGHS solver. Local verification also needs rustfmt, Clang, Python 3, NumPy and SciPy.

```sh
cargo build --release --locked
target/release/ftrclear < examples/auction.json
scripts/verify.sh
```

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

* **ARR** — Stage 1A precedes 1B. Each stage maximizes the minimum nomination fill fraction, fixes that floor, then maximizes total awarded MW. Awards reserve capacity as self-scheduled obligations. Callers supply eligible nominations.
* **Prices** — For each period the nodal vector is $-\sum_r \mu_r d_r H_r$ with post-contingency PTDF rows and nonnegative capacity duals. An obligation pays sink minus source. Product prices sum the individual cut coefficients times their duals across covered periods, including positive parts for options. Scenario zero is base, followed by outages in input order.
* **Funding** — Supply one settlement per realized interval with class, nodal congestion prices, signed branch prices and available congestion rent in consistent interval units. Balance equals rent less signed obligation spreads, positive option spreads and directed flowgate payouts, each scaled by MW. A balance below −1e−7 flags a shortfall.

## N−1 screening benchmark

[Measured results](benchmarks/results.json) on Apple M4, macOS 27.3.1. Each process warms up once and times nine in-process passes. Medians exclude startup, I/O, PTDF construction and LP solves.

| Implementation | Median ms | Rust speedup |
|---|---:|---:|
| Rust release | 94.41 | 1.00× |
| Apple Clang 21, -O3 | 117.22 | 1.24× |
| NumPy 1.26.4 | 537.51 | 5.69× |

The [MATPOWER IEEE 118-bus case](benchmarks/case118.m) supplies 186 branches and 177 non-islanding outages. Each of 5,301 distinct generator-to-positive-load pairs carries a unit option. Benchmark inputs alone are rounded to multiples of 1/8192 for exact binary checksums. All implementations returned forward and reverse totals of 4890090.189987257 and 5043453.971208259. Host load affects timing. SciPy independently assembles the full auction LP for correctness checks.

## Scope

The model uses continuous divisible bids, fixed topology per scenario, lossless sensitivities and sequential decisions. It does not infer ratings, validate physical connectivity, dispatch generation, or implement individual ISO tariff eligibility, credit, ARR auction-revenue distributions or settlement uplift. Degenerate LPs can have multiple optimal portfolios and duals. Validate market-specific assumptions and numerical scaling before operational use.

Code is MIT licensed. The [upstream case file](https://github.com/MATPOWER/matpower/blob/master/data/case118.m) retains its source attribution and is separate from the code license. See the [ledger](docs/CODEBASE_LEDGER.md) for verification details.
