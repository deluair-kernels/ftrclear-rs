use super::{valid, Network, Outage, Result};
use nalgebra::DMatrix;
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Branch {
    pub from: usize,
    pub to: usize,
    pub reactance: f64,
    pub tap: f64,
    pub limits: [f64; 2],
    pub emergency: [f64; 2],
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grid {
    pub buses: usize,
    pub slack: usize,
    pub branches: Vec<Branch>,
}

#[derive(Serialize)]
pub struct DcModel {
    pub network: Network,
    pub excluded_outages: Vec<usize>,
    pub rank: usize,
    pub condition: f64,
    pub residual: f64,
}
impl Grid {
    pub fn build(&self) -> Result<DcModel> {
        let n = self.buses;
        let m = self.branches.len();
        if n < 2 || self.slack >= n || m < n - 1 {
            return Err("invalid or disconnected grid".into());
        }
        let mut a = DMatrix::<f64>::zeros(m, n - 1);
        let mut b = a.clone();
        for (l, r) in self.branches.iter().enumerate() {
            let x = r.tap * r.reactance;
            if r.from >= n
                || r.to >= n
                || r.from == r.to
                || !valid(x)
                || r.tap <= 0.
                || x.abs() < 1e-12
                || r.emergency.iter().any(|&v| !valid(v) || v < 0.)
            {
                return Err(format!("invalid branch {l}"));
            }
            for (i, s) in [(r.from, 1.), (r.to, -1.)] {
                if i != self.slack {
                    let j = i - usize::from(i > self.slack);
                    a[(l, j)] = s;
                    b[(l, j)] = s / x;
                }
            }
        }
        let reduced = a.transpose() * &b;
        let svd = reduced
            .try_svd(true, true, f64::EPSILON, 10000)
            .ok_or("DC SVD did not converge")?;
        let sigma = &svd.singular_values;
        let tol = sigma[0] * 1e-12;
        let rank = svd.rank(tol);
        if rank < n - 1 {
            return Err(format!(
                "disconnected or ill-conditioned grid: rank {rank} of {}",
                n - 1
            ));
        }
        let condition = sigma[0] / sigma[n - 2];
        let h = svd.solve(&b.transpose(), tol)?.transpose();
        let residual = (a.transpose() * &h - DMatrix::identity(n - 1, n - 1)).amax();
        if !residual.is_finite() || residual > 1e-8 {
            return Err(format!("DC residual {residual}"));
        }
        let transfer = &h * a.transpose();
        let mut excluded_outages = vec![];
        let mut outages = vec![];
        let emergency: Vec<_> = self.branches.iter().map(|r| r.emergency).collect();
        for k in 0..m {
            let denom = 1. - transfer[(k, k)];
            if denom.abs() <= 1e-8 {
                excluded_outages.push(k);
                continue;
            }
            let mut lodf: Vec<_> = (0..m).map(|l| transfer[(l, k)] / denom).collect();
            lodf[k] = -1.;
            outages.push(Outage {
                line: k,
                lodf,
                limits: emergency.clone(),
            });
        }
        let full = h.insert_column(self.slack, 0.);
        let network = Network {
            ptdf: full
                .row_iter()
                .map(|r| r.iter().copied().collect())
                .collect(),
            limits: self.branches.iter().map(|r| r.limits).collect(),
            outages,
        };
        network.validate()?;
        Ok(DcModel {
            network,
            rank,
            condition,
            residual,
            excluded_outages,
        })
    }
}
