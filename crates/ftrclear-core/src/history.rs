use super::{valid, Result};
use chrono::NaiveDateTime;
use csv::{ReaderBuilder, Trim};
use flate2::read::MultiGzDecoder;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{BufRead, BufReader, Read},
};

fn reader(input: impl Read + 'static) -> Result<csv::Reader<Box<dyn Read>>> {
    let mut input = BufReader::new(input);
    let stream: Box<dyn Read> = if input
        .fill_buf()
        .map_err(|e| e.to_string())?
        .starts_with(&[31, 139])
    {
        Box::new(MultiGzDecoder::new(input))
    } else {
        Box::new(input)
    };
    Ok(ReaderBuilder::new().trim(Trim::All).from_reader(stream))
}

fn number(s: &str) -> Result<Option<f64>> {
    if s.is_empty()
        || ["NA", "NaN", "null", "N/A"]
            .iter()
            .any(|v| v.eq_ignore_ascii_case(s))
    {
        return Ok(None);
    }
    s.parse::<f64>()
        .ok()
        .filter(|&x| valid(x))
        .map(Some)
        .ok_or_else(|| format!("invalid MW: {s}"))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Hour {
    hour_idx: usize,
    lst_timestamp: String,
    demand_mw: String,
    wind_mw: String,
    solar_mw: String,
    vre_mw: String,
}

#[derive(Serialize, Default)]
pub struct Balance {
    pub rows: usize,
    pub skipped: usize,
    pub demand_mwh: f64,
    pub wind_mwh: f64,
    pub solar_mwh: f64,
    pub peak_mw: f64,
    pub peak_lst: String,
    pub peak_net_mw: f64,
    pub peak_net_lst: String,
}

pub fn balance(input: impl Read + 'static) -> Result<Balance> {
    let mut out = Balance::default();
    let mut prev = None;
    for row in reader(input)?.deserialize::<Hour>() {
        let r = row.map_err(|e| e.to_string())?;
        let t = NaiveDateTime::parse_from_str(&r.lst_timestamp, "%Y-%m-%d %H:%M")
            .map_err(|e| e.to_string())?;
        if r.hour_idx != out.rows || prev.is_some_and(|p| t - p != chrono::Duration::hours(1)) {
            return Err(format!("nonsequential hour at {}", r.lst_timestamp));
        }
        prev = Some(t);
        out.rows += 1;
        let (Some(d), Some(w), Some(s), Some(v)) = (
            number(&r.demand_mw)?,
            number(&r.wind_mw)?,
            number(&r.solar_mw)?,
            number(&r.vre_mw)?,
        ) else {
            out.skipped += 1;
            continue;
        };
        if d < 0. || (w + s - v).abs() > 1e-7 {
            return Err(format!("invalid demand or VRE at {}", r.lst_timestamp));
        }
        out.demand_mwh += d;
        out.wind_mwh += w;
        out.solar_mwh += s;
        if out.peak_lst.is_empty() || d > out.peak_mw {
            out.peak_mw = d;
            out.peak_lst = r.lst_timestamp.clone();
        }
        if out.peak_net_lst.is_empty() || d - v > out.peak_net_mw {
            out.peak_net_mw = d - v;
            out.peak_net_lst = r.lst_timestamp;
        }
    }
    if out.rows == out.skipped {
        return Err("no usable hours".into());
    }
    Ok(out)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reading {
    utc_end: String,
    reporter: String,
    neighbor: String,
    mw: String,
}

#[derive(Serialize)]
pub struct Interchange {
    pub rows: usize,
    pub missing: usize,
    pub incomplete_hours: usize,
    pub complete_hours: usize,
    pub paths: Vec<(String, String)>,
    #[serde(skip)]
    pub utc_end: Vec<NaiveDateTime>,
    /// Rectangular path-major MW. Only coincident, complete hours are included.
    #[serde(skip)]
    pub mw: Vec<Vec<f64>>,
}

impl Interchange {
    pub fn read(input: impl Read + 'static) -> Result<Self> {
        let mut hours = BTreeMap::new();
        let mut paths = BTreeSet::new();
        let (mut rows, mut missing) = (0, 0);
        for row in reader(input)?.deserialize::<Reading>() {
            let r = row.map_err(|e| e.to_string())?;
            let t = NaiveDateTime::parse_from_str(&r.utc_end, "%Y-%m-%dT%H:%MZ")
                .map_err(|e| e.to_string())?;
            if r.reporter.is_empty()
                || r.neighbor.is_empty()
                || r.reporter == r.neighbor
                || paths.contains(&(r.neighbor.clone(), r.reporter.clone()))
            {
                return Err(format!("empty, self or reciprocal interface at {t}"));
            }
            let key = (r.reporter, r.neighbor);
            paths.insert(key.clone());
            let v = number(&r.mw)?;
            missing += usize::from(v.is_none());
            rows += 1;
            if hours
                .entry(t)
                .or_insert_with(BTreeMap::new)
                .insert(key, v)
                .is_some()
            {
                return Err(format!("duplicate interface at {t}"));
            }
        }
        let mut utc_end = Vec::new();
        let mut mw = vec![Vec::new(); paths.len()];
        let total = hours.len();
        for (time, values) in hours {
            if values.len() != paths.len() || values.values().any(Option::is_none) {
                continue;
            }
            utc_end.push(time);
            for (dest, v) in mw.iter_mut().zip(values.into_values()) {
                dest.push(v.unwrap())
            }
        }
        if utc_end.is_empty() {
            return Err("no complete interchange hours".into());
        }
        Ok(Self {
            rows,
            missing,
            incomplete_hours: total - utc_end.len(),
            complete_hours: utc_end.len(),
            paths: paths.into_iter().collect(),
            utc_end,
            mw,
        })
    }
}

/// Reusable hourly option stress screen. Each signed reading sets both the
/// direction and the size of a path, never an offset against another option.
pub struct HistoricalScreen {
    lines: usize,
    redistribution: Vec<(usize, f64)>,
    hours: usize,
    positive: Vec<f64>,
    negative: Vec<f64>,
    coefficients: Vec<f64>,
    states: Vec<(usize, usize)>,
}

impl HistoricalScreen {
    pub fn new(
        net: &super::Network,
        data: &Interchange,
        buses: &BTreeMap<String, usize>,
    ) -> Result<Self> {
        net.validate()?;
        let n = data.complete_hours;
        let p = data.paths.len();
        if n == 0
            || p == 0
            || data.mw.len() != p
            || data
                .mw
                .iter()
                .any(|r| r.len() != n || r.iter().any(|&v| !valid(v)))
        {
            return Err("invalid interchange matrix".into());
        }
        let mut base = vec![0.; net.ptdf.len() * p];
        for (j, (a, b)) in data.paths.iter().enumerate() {
            let i = *buses.get(a).ok_or_else(|| format!("unmapped {a}"))?;
            let k = *buses.get(b).ok_or_else(|| format!("unmapped {b}"))?;
            if i == k || i >= net.ptdf[0].len() || k >= net.ptdf[0].len() {
                return Err(format!("invalid path {a}-{b}"));
            }
            for (l, h) in net.ptdf.iter().enumerate() {
                base[l * p + j] = h[i] - h[k];
            }
        }
        let mut states = Vec::new();
        let mut coefficients = Vec::new();
        let mut redistribution = Vec::new();
        for s in 0..=net.outages.len() {
            for l in 0..net.ptdf.len() {
                if s != 0 && net.outages[s - 1].line == l {
                    continue;
                }
                states.push((s, l));
                if s != 0 {
                    let o = &net.outages[s - 1];
                    redistribution.push((o.line, o.lodf[l]));
                }
                let cut = super::Cut {
                    scenario: s,
                    line: l,
                    period: 0,
                    direction: 1,
                };
                coefficients.extend((0..p).map(|j| net.shift(cut, |k| base[k * p + j])));
            }
        }
        Ok(Self {
            hours: n,
            lines: net.ptdf.len(),
            redistribution,
            states,
            coefficients,
            positive: data.mw.iter().flatten().map(|x| x.max(0.)).collect(),
            negative: data.mw.iter().flatten().map(|x| (-x).max(0.)).collect(),
        })
    }

    pub fn states(&self) -> &[(usize, usize)] {
        &self.states
    }

    /// Write [forward, reverse] peak MW for each (scenario, surviving line).
    pub fn peaks(&self, workers: usize, out: &mut [[f64; 2]]) -> Result<()> {
        if workers == 0 || out.len() != self.states.len() {
            return Err("invalid workers or peak buffer".into());
        }
        let p = self.positive.len() / self.hours;
        let blocks = self.hours.div_ceil(BLOCK);
        let mut bounds = vec![[0.; 2]; self.lines * blocks];
        let chunk = self.lines.div_ceil(workers);
        std::thread::scope(|scope| {
            for (id, rows) in bounds.chunks_mut(chunk * blocks).enumerate() {
                let coeff = &self.coefficients[id * chunk * p..];
                scope.spawn(move || {
                    for (row, h) in rows.chunks_exact_mut(blocks).zip(coeff.chunks_exact(p)) {
                        for (i, peak) in row.iter_mut().enumerate() {
                            *peak = self.block(h, i);
                        }
                    }
                });
            }
        });
        let mut best = vec![[0; 2]; self.lines];
        for (l, row) in bounds.chunks_exact(blocks).enumerate() {
            out[l] = [0.; 2];
            for (b, v) in row.iter().enumerate() {
                for d in 0..2 {
                    if v[d] > out[l][d] {
                        out[l][d] = v[d];
                        best[l][d] = b;
                    }
                }
            }
        }
        let rest = &mut out[self.lines..];
        if rest.is_empty() {
            return Ok(());
        }
        let chunk = rest.len().div_ceil(workers);
        let guard = 1. + (8. * p as f64 + 32.) * f64::EPSILON;
        let bounds = &bounds;
        let best = &best;
        std::thread::scope(|scope| {
            for (id, rows) in rest.chunks_mut(chunk).enumerate() {
                scope.spawn(move || {
                    for (i, row) in rows.iter_mut().enumerate() {
                        let idx = id * chunk + i;
                        let (lost, d) = self.redistribution[idx];
                        let state = self.lines + idx;
                        let line = self.states[state].1;
                        let h = &self.coefficients[state * p..(state + 1) * p];
                        let [f, r] = best[line];
                        let mut peak = self.block(h, f);
                        if r != f {
                            merge(&mut peak, self.block(h, r));
                        }
                        let a = &bounds[line * blocks..(line + 1) * blocks];
                        let b = &bounds[lost * blocks..(lost + 1) * blocks];
                        let flip = usize::from(d < 0.);
                        // (x+y)+ <= x+ + y+. Round the upper bound outward to
                        // cover coefficient formation and both path reductions.
                        for (j, (x, y)) in a.iter().zip(b).enumerate() {
                            if j == f || j == r {
                                continue;
                            }
                            if (x[0] + d.abs() * y[flip]) * guard + f64::MIN_POSITIVE >= peak[0]
                                || (x[1] + d.abs() * y[1 - flip]) * guard + f64::MIN_POSITIVE
                                    >= peak[1]
                            {
                                merge(&mut peak, self.block(h, j));
                            }
                        }
                        *row = peak;
                    }
                });
            }
        });
        Ok(())
    }

    #[inline]
    fn block(&self, h: &[f64], block: usize) -> [f64; 2] {
        let start = block * BLOCK;
        let size = BLOCK.min(self.hours - start);
        let mut f = [0.; BLOCK];
        let mut r = [0.; BLOCK];
        for (j, &a) in h.iter().enumerate() {
            let at = j * self.hours + start;
            let x = &self.positive[at..at + size];
            let y = &self.negative[at..at + size];
            let (x, y) = if a < 0. { (y, x) } else { (x, y) };
            for k in 0..size {
                f[k] = a.abs().mul_add(x[k], f[k]);
                r[k] = a.abs().mul_add(y[k], r[k]);
            }
        }
        let mut peak = [0_f64; 2];
        for k in 0..size {
            if f[k] > peak[0] {
                peak[0] = f[k]
            }
            if r[k] > peak[1] {
                peak[1] = r[k]
            }
        }
        peak
    }
}

const BLOCK: usize = 64;
fn merge(peak: &mut [f64; 2], other: [f64; 2]) {
    peak[0] = peak[0].max(other[0]);
    peak[1] = peak[1].max(other[1]);
}
