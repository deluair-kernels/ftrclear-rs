//! Continuous, sequential FTR clearing on a supplied linear network.
pub mod dc;
pub mod history;
use highs::{HighsModelStatus, Model, RowProblem, Sense};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
type Result<T> = std::result::Result<T, String>;
const EPS: f64 = 1e-7;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq)]
pub enum Class {
    On,
    Off,
    All,
}
impl Class {
    fn covers(self, t: usize) -> bool {
        self == Class::All || self == [Self::On, Self::Off][t]
    }
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub enum Right {
    Obligation(usize, usize),
    Option(usize, usize),
    Flowgate(usize, i8),
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Bid {
    pub right: Right,
    pub class: Class,
    pub mw: f64,
    #[serde(default)]
    pub value: f64,
}
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Outage {
    pub line: usize,
    pub lodf: Vec<f64>,
    pub limits: Vec<[f64; 2]>,
}
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Network {
    pub ptdf: Vec<Vec<f64>>,
    pub limits: Vec<[f64; 2]>,
    #[serde(default)]
    pub outages: Vec<Outage>,
}
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Settlement {
    pub class: Class,
    pub prices: Vec<f64>,
    pub flowgate_prices: Vec<f64>,
    pub rent: f64,
}
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Auction {
    pub network: Network,
    #[serde(default)]
    pub existing: Vec<Bid>,
    #[serde(default)]
    pub stage_1a: Vec<Bid>,
    #[serde(default)]
    pub stage_1b: Vec<Bid>,
    pub rounds: Vec<Vec<Bid>>,
    #[serde(default)]
    pub settlements: Vec<Settlement>,
}
#[derive(Clone, Copy, Debug, Hash, Eq, PartialEq, Serialize)]
pub struct Cut {
    pub period: usize,
    pub scenario: usize,
    pub line: usize,
    pub direction: i8,
}
#[derive(Debug, Serialize)]
pub struct Clearing {
    pub mw: Vec<f64>,
    pub surplus: f64,
    pub prices: Vec<f64>,
    pub nodal: [Vec<f64>; 2],
    pub constraints: Vec<(Cut, f64)>,
    pub solves: usize,
    pub min_margin: f64,
    pub limiting_cut: Cut,
    pub congestion_charge: f64,
    pub duality_gap: f64,
}
#[derive(Debug, Serialize)]
pub struct Funding {
    pub rent: f64,
    pub payout: f64,
    pub balance: f64,
    pub adequate: bool,
    pub obligation: f64,
    pub option: f64,
    pub flowgate: f64,
    pub shortfall: f64,
}
#[derive(Debug, Serialize)]
pub struct Report {
    pub stage_1a: Vec<f64>,
    pub stage_1b: Vec<f64>,
    pub rounds: Vec<Clearing>,
    pub arr_min_fill: [Option<f64>; 2],
    pub portfolio: Vec<Bid>,
    pub funding: Vec<Funding>,
}

// Neumaier summation for signed counterflows and cash balances.
fn sum(values: impl Iterator<Item = f64>) -> f64 {
    let (mut s, mut err) = (0_f64, 0.);
    for v in values {
        let next = s + v;
        err += if s.abs() >= v.abs() {
            (s - next) + v
        } else {
            (v - next) + s
        };
        s = next;
    }
    s + err
}

fn valid(x: f64) -> bool {
    x.is_finite() && x.abs() < 1e12
}
impl Network {
    fn validate(&self) -> Result<()> {
        let n = self.ptdf.first().map_or(0, Vec::len);
        let m = self.ptdf.len();
        let limits_ok =
            |l: &[[f64; 2]]| l.len() == m && l.iter().flatten().all(|&v| valid(v) && v >= 0.);
        if n < 2
            || !limits_ok(&self.limits)
            || self
                .ptdf
                .iter()
                .any(|r| r.len() != n || r.iter().any(|v| v.abs() > 1e4 || !valid(*v)))
        {
            return Err("invalid PTDF or base limits".into());
        }
        let mut seen = HashSet::new();
        for o in &self.outages {
            if o.line >= m
                || !seen.insert(o.line)
                || !limits_ok(&o.limits)
                || o.lodf.len() != m
                || o.lodf.iter().any(|v| !valid(*v) || v.abs() > 1e4)
                || (o.lodf[o.line] + 1.).abs() > 1e-9
            {
                return Err("invalid outage, LODF or emergency limits".into());
            }
        }
        Ok(())
    }
    fn factor(&self, l: usize, right: Right) -> f64 {
        match right {
            Right::Flowgate(k, d) => {
                if k == l {
                    d as f64
                } else {
                    0.
                }
            }
            Right::Obligation(i, j) | Right::Option(i, j) => self.ptdf[l][i] - self.ptdf[l][j],
        }
    }
    fn shift(&self, c: Cut, f: impl Fn(usize) -> f64) -> f64 {
        let mut a = f(c.line);
        if c.scenario > 0 {
            let o = &self.outages[c.scenario - 1];
            a += o.lodf[c.line] * f(o.line);
        }
        a * c.direction as f64
    }
    fn coefficient(&self, c: Cut, b: &Bid) -> f64 {
        if !b.class.covers(c.period) {
            return 0.;
        }
        let a = self.shift(c, |l| self.factor(l, b.right));
        if matches!(b.right, Right::Option(..)) {
            a.max(0.)
        } else {
            a
        }
    }
    fn limit(&self, c: Cut) -> f64 {
        if c.scenario == 0 {
            self.limits[c.line][c.period]
        } else {
            self.outages[c.scenario - 1].limits[c.line][c.period]
        }
    }
}

/// Forward and reverse worst-case option MW. Inputs are parallel slices of
/// quantity-weighted base flows on the monitored and outaged branches.
#[inline]
pub fn option_load(base: &[f64], lost: &[f64], lodf: f64) -> [f64; 2] {
    assert_eq!(base.len(), lost.len());
    let mut pos = [0.; 8];
    let mut neg = [0.; 8];
    let (rows, tail) = base.as_chunks::<8>();
    let (outages, remainder) = lost.as_chunks::<8>();
    for (a, b) in rows.iter().zip(outages) {
        for k in 0..8 {
            let x = a[k] + lodf * b[k];
            pos[k] += if x > 0. { x } else { 0. };
            neg[k] += if x < 0. { -x } else { 0. };
        }
    }
    let mut p = pos.iter().sum::<f64>();
    let mut q = neg.iter().sum::<f64>();
    for (&a, &b) in tail.iter().zip(remainder) {
        let x = a + lodf * b;
        p += x.max(0.);
        q += (-x).max(0.);
    }
    [p, q]
}

// Aggregate only identical directed options. Signed injections and flowgates
// can net before applying PTDFs. Retain a stable path order across solves.
struct Screen {
    signed: Vec<f64>,
    options: Vec<f64>,
    nodes: Vec<f64>,
    paths: Vec<(usize, usize)>,
    quantities: Vec<f64>,
    positions: Vec<(usize, usize)>,
    signed_bids: Vec<usize>,
}
impl Screen {
    fn new(net: &Network, book: &[Bid], t: usize) -> Self {
        let mut ids = HashMap::new();
        let mut paths = vec![];
        let mut positions = vec![];
        let mut signed_bids = vec![];
        for (idx, b) in book.iter().enumerate().filter(|(_, b)| b.class.covers(t)) {
            if let Right::Option(i, j) = b.right {
                let index = *ids.entry((i, j)).or_insert_with(|| {
                    paths.push((i, j));
                    paths.len() - 1
                });
                positions.push((idx, index));
            } else {
                signed_bids.push(idx)
            }
        }
        let m = net.ptdf.len();
        Self {
            signed: vec![0.; m],
            options: vec![0.; m * paths.len()],
            nodes: vec![0.; net.ptdf[0].len()],
            quantities: vec![0.; paths.len()],
            paths,
            positions,
            signed_bids,
        }
    }
    fn scan(
        &mut self,
        net: &Network,
        book: &[Bid],
        mw: &[f64],
        t: usize,
        mut visit: impl FnMut(Cut, f64),
    ) {
        self.signed.fill(0.);
        self.nodes.fill(0.);
        self.quantities.fill(0.);
        for &idx in &self.signed_bids {
            let x = mw[idx];
            match book[idx].right {
                Right::Obligation(i, j) => {
                    self.nodes[i] += x;
                    self.nodes[j] -= x;
                }
                Right::Flowgate(l, d) => self.signed[l] += x * d as f64,
                Right::Option(..) => unreachable!(),
            }
        }
        for &(idx, path) in &self.positions {
            self.quantities[path] += mw[idx]
        }
        let w = self.quantities.iter().filter(|&&q| q != 0.).count();
        for (l, h) in net.ptdf.iter().enumerate() {
            if !self.signed_bids.is_empty() {
                self.signed[l] += sum(h.iter().zip(&self.nodes).map(|(a, x)| a * x));
            }
            let mut at = l * w;
            for (&(i, j), &q) in self.paths.iter().zip(&self.quantities) {
                if q != 0. {
                    self.options[at] = (h[i] - h[j]) * q;
                    at += 1;
                }
            }
        }
        let row = |i: usize| &self.options[i * w..i * w + w];
        for scenario in 0..=net.outages.len() {
            for (line, &s) in self.signed.iter().enumerate() {
                let (k, d) = if scenario == 0 {
                    (line, 0.)
                } else {
                    let o = &net.outages[scenario - 1];
                    if o.line == line {
                        continue;
                    }
                    (o.line, o.lodf[line])
                };
                let signed = s + d * self.signed[k];
                let [p, q] = option_load(row(line), row(k), d);
                for (direction, flow) in [(1, signed + p), (-1, q - signed)] {
                    let c = Cut {
                        period: t,
                        scenario,
                        line,
                        direction,
                    };
                    visit(c, net.limit(c) - flow);
                }
            }
        }
    }
}
impl Network {
    fn check_bid(&self, b: &Bid) -> Result<()> {
        let n = self.ptdf[0].len();
        let ok = match b.right {
            Right::Flowgate(l, d) => l < self.ptdf.len() && matches!(d, 1 | -1),
            Right::Option(i, j) | Right::Obligation(i, j) => i < n && j < n && i != j,
        };
        if !ok || !valid(b.mw) || b.mw <= 0. || !valid(b.value) {
            Err(format!("invalid bid {b:?}"))
        } else {
            Ok(())
        }
    }
    /// Clear one round with the preceding portfolio fixed.
    pub fn clear(&self, fixed: &[Bid], bids: &[Bid]) -> Result<Clearing> {
        self.validate()?;
        if !fixed.is_empty() && !bids.is_empty() {
            self.optimize(fixed, &[], false)?;
        }
        self.optimize(fixed, bids, false)
    }
    fn optimize(&self, fixed: &[Bid], bids: &[Bid], arr: bool) -> Result<Clearing> {
        let book = [fixed, bids].concat();
        for b in &book {
            self.check_bid(b)?;
        }
        if arr && bids.iter().any(|b| b.mw < EPS) {
            return Err("ARR nominations below MW tolerance".into());
        }
        let mut problem = RowProblem::new();
        let offset = fixed.len();
        let cols: Vec<_> = book
            .iter()
            .enumerate()
            .map(|(i, b)| {
                let fixed = i < offset;
                problem.add_column(
                    if fixed || arr { 0. } else { b.value },
                    (if fixed { b.mw } else { 0. })..=b.mw,
                )
            })
            .collect();
        // The auxiliary column also keeps empty portfolios solvable.
        let floor = problem.add_column(if arr { 1. } else { 0. }, 0.0..=1.);
        if arr {
            for (&col, b) in cols[offset..].iter().zip(bids) {
                problem.add_row(0.0.., [(col, 1.), (floor, -b.mw)]);
            }
        }
        let mut model = problem
            .try_optimise(Sense::Maximise)
            .map_err(|e| format!("LP setup: {e:?}"))?;
        model.make_quiet();
        model.set_option("primal_feasibility_tolerance", 1e-9);
        model.set_option("dual_feasibility_tolerance", 1e-9);
        model.set_option("small_matrix_value", 1e-12);
        let mut screens = [Screen::new(self, &book, 0), Screen::new(self, &book, 1)];
        let mut active = HashSet::new();
        let mut cuts = Vec::new();
        // Retain only the worst new contingency per branch, direction and
        // period. This caps the batch at 4m rows even on a dense N-1 set.
        let mut pending: Vec<Option<(Cut, f64)>> = vec![None; 4 * self.ptdf.len()];
        let mut fairness = arr;
        let mut solves = 0;
        let mut required_fill = 0.;
        loop {
            solves += 1;
            let solved = model.try_solve().map_err(|e| format!("LP solve: {e:?}"))?;
            if solved.status() != HighsModelStatus::Optimal {
                return Err(format!("SFT LP: {:?}", solved.status()));
            }
            let sol = solved.get_solution();
            let mut awards = sol.columns().to_vec();
            for (i, (v, b)) in awards.iter_mut().zip(&book).enumerate() {
                let lo = if i < offset {
                    b.mw
                } else {
                    b.mw * required_fill
                };
                if !v.is_finite() || *v < lo - EPS || *v > b.mw + EPS {
                    return Err(format!("award residual on column {i}"));
                }
                *v = v.clamp(if i < offset { b.mw } else { 0. }, b.mw);
            }
            let x = &awards;
            let mut limiting = None;
            let mut margin = f64::INFINITY;
            pending.fill(None);
            for (t, screen) in screens.iter_mut().enumerate() {
                screen.scan(self, &book, x, t, |c, m| {
                    if m < margin {
                        margin = m;
                        limiting = Some(c);
                    }
                    if m < -EPS && !active.contains(&c) {
                        let slot = &mut pending[4 * c.line + 2 * t + usize::from(c.direction < 0)];
                        if slot.is_none_or(|(_, prev)| m < prev) {
                            *slot = Some((c, m));
                        }
                    }
                });
            }
            if pending.iter().any(Option::is_some) {
                model = Model::from(solved);
                for &(c, _) in pending.iter().flatten() {
                    let row = cols
                        .iter()
                        .zip(&book)
                        .map(|(&col, b)| (col, self.coefficient(c, b)))
                        .filter(|(_, a)| *a != 0.);
                    model
                        .try_add_row(..=self.limit(c), row)
                        .map_err(|e| format!("SFT cut {c:?}: {e:?}"))?;
                    active.insert(c);
                    cuts.push(c);
                }
                continue;
            }
            if margin < -EPS || !margin.is_finite() {
                return Err(format!("SFT residual {margin}"));
            }
            if fairness {
                model = Model::from(solved);
                let f = x[book.len()].clamp(0., 1.);
                if !f.is_finite()
                    || bids
                        .iter()
                        .zip(&x[offset..])
                        .any(|(b, &v)| v + EPS < f * b.mw)
                {
                    return Err("invalid ARR floor".into());
                }
                required_fill = f;
                model.change_column_bounds(floor, f..=f);
                model.change_column_cost(floor, 0.);
                for &col in &cols[offset..] {
                    model.change_column_cost(col, 1.);
                }
                fairness = false;
                continue;
            }
            let mut nodal = [vec![0.; self.ptdf[0].len()], vec![0.; self.ptdf[0].len()]];
            let mut prices = vec![0.; bids.len()];
            let mut constraints = Vec::new();
            let duals = &sol.dual_rows()[if arr { bids.len() } else { 0 }..];
            for (&c, &mu) in cuts.iter().zip(duals) {
                if !mu.is_finite() || mu < -EPS {
                    return Err("invalid capacity dual".into());
                }
                constraints.push((c, mu));
                if mu == 0. {
                    continue;
                }
                for (i, v) in nodal[c.period].iter_mut().enumerate() {
                    *v -= mu * self.shift(c, |l| self.ptdf[l][i]);
                }
                for (p, b) in prices.iter_mut().zip(bids) {
                    *p += mu * self.coefficient(c, b);
                }
            }
            let accepted = &x[offset..book.len()];
            let congestion_charge = sum(prices.iter().zip(accepted).map(|(p, q)| p * q));
            let surplus = solved.objective_value();
            let duality_gap = {
                let capacity = sum(constraints.iter().map(|&(c, mu)| {
                    mu * (self.limit(c) - sum(fixed.iter().map(|b| b.mw * self.coefficient(c, b))))
                }));
                let bounds = sum(bids.iter().zip(&prices).map(|(b, p)| {
                    let reduced = if arr { 1. } else { b.value } - p;
                    b.mw * reduced.max(required_fill * reduced)
                }));
                (capacity + bounds - surplus).abs()
            };
            if !surplus.is_finite()
                || !duality_gap.is_finite()
                || duality_gap > EPS * (1. + surplus.abs())
            {
                return Err(format!("LP duality gap {duality_gap}"));
            }
            return Ok(Clearing {
                limiting_cut: limiting.ok_or("no monitored cuts")?,
                congestion_charge,
                duality_gap,
                mw: x[offset..book.len()].to_vec(),
                surplus,
                prices,
                nodal,
                constraints,
                solves,
                min_margin: margin,
            });
        }
    }
}

impl Auction {
    /// Reserve ARR awards as self-scheduled obligations before the auction.
    pub fn run(&self) -> Result<Report> {
        let net = &self.network;
        net.validate()?;
        let mut portfolio = self.existing.clone();
        if !portfolio.is_empty() {
            net.optimize(&portfolio, &[], false)?;
        }
        let mut reserve = |bids: &[Bid], arr: bool| -> Result<Clearing> {
            if arr
                && bids
                    .iter()
                    .any(|b| !matches!(b.right, Right::Obligation(..)))
            {
                return Err("ARR nominations must be obligations".into());
            }
            let result = net.optimize(&portfolio, bids, arr)?;
            for (b, &mw) in bids.iter().zip(&result.mw) {
                if mw > 0. {
                    portfolio.push(Bid { mw, ..b.clone() });
                }
            }
            Ok(result)
        };
        let stage_1a = if self.stage_1a.is_empty() {
            vec![]
        } else {
            reserve(&self.stage_1a, true)?.mw
        };
        let stage_1b = if self.stage_1b.is_empty() {
            vec![]
        } else {
            reserve(&self.stage_1b, true)?.mw
        };
        let rounds = self
            .rounds
            .iter()
            .map(|b| reserve(b, false))
            .collect::<Result<Vec<_>>>()?;
        let funding = self
            .settlements
            .iter()
            .map(|s| {
                if s.class == Class::All
                    || s.prices.len() != net.ptdf[0].len()
                    || s.flowgate_prices.len() != net.ptdf.len()
                    || !valid(s.rent)
                    || !s.prices.iter().chain(&s.flowgate_prices).all(|&x| valid(x))
                {
                    return Err("invalid settlement dimensions, class or price".into());
                }
                let active = || {
                    portfolio
                        .iter()
                        .filter(|b| b.class == Class::All || b.class == s.class)
                };
                let obligation = sum(active().filter_map(|b| match b.right {
                    Right::Obligation(i, j) => Some(b.mw * (s.prices[j] - s.prices[i])),
                    _ => None,
                }));
                let option = sum(active().filter_map(|b| match b.right {
                    Right::Option(i, j) => Some(b.mw * (s.prices[j] - s.prices[i]).max(0.)),
                    _ => None,
                }));
                let flowgate = sum(active().filter_map(|b| match b.right {
                    Right::Flowgate(l, d) => Some(b.mw * s.flowgate_prices[l] * d as f64),
                    _ => None,
                }));
                let payout = sum([obligation, option, flowgate].into_iter());
                let balance = s.rent - payout;
                Ok(Funding {
                    obligation,
                    option,
                    flowgate,
                    shortfall: (-balance).max(0.),
                    rent: s.rent,
                    payout,
                    balance,
                    adequate: balance >= -EPS,
                })
            })
            .collect::<Result<_>>()?;
        let minimum =
            |bids: &[Bid], mw: &[f64]| bids.iter().zip(mw).map(|(b, x)| x / b.mw).reduce(f64::min);
        Ok(Report {
            arr_min_fill: [
                minimum(&self.stage_1a, &stage_1a),
                minimum(&self.stage_1b, &stage_1b),
            ],
            stage_1a,
            stage_1b,
            rounds,
            portfolio,
            funding,
        })
    }
}
