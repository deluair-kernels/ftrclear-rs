use ftrclear_core::{Class::*, Right::*, *};
fn grid() -> Network {
    Network {
        ptdf: vec![vec![1., 0.]],
        limits: vec![[10., 6.]],
        outages: vec![],
    }
}
fn bid(right: Right, class: Class, mw: f64, value: f64) -> Bid {
    Bid {
        right,
        class,
        mw,
        value,
    }
}
fn market() -> Auction {
    Auction {
        network: grid(),
        existing: vec![],
        stage_1a: vec![],
        stage_1b: vec![],
        rounds: vec![],
        settlements: vec![],
    }
}
fn near(x: f64, y: f64) {
    assert!((x - y).abs() < 1e-8, "{x} != {y}");
}

#[test]
fn reverse_options_cannot_net() {
    let r = grid()
        .clear(
            &[],
            &[
                bid(Option(0, 1), On, 20., 5.),
                bid(Option(1, 0), On, 20., 3.),
            ],
        )
        .unwrap();
    assert_eq!(r.mw, [10., 10.]);
    assert_eq!(r.prices, [5., 3.]);
    near(r.nodal[0][1] - r.nodal[0][0], 2.);
    near(r.surplus, 80.);
}
#[test]
fn counterflow_cost_and_duals() {
    let r = grid()
        .clear(
            &[],
            &[
                bid(Obligation(0, 1), On, 20., 8.),
                bid(Obligation(1, 0), On, 4., -2.),
            ],
        )
        .unwrap();
    assert_eq!(r.mw, [14., 4.]);
    near(r.surplus, 104.);
    near(r.prices[1], -8.);
    near(r.nodal[0][1] - r.nodal[0][0], 8.);
}
#[test]
fn sequential_classes() {
    let mut a = market();
    a.rounds = vec![
        vec![bid(Obligation(0, 1), All, 4., 1.)],
        vec![
            bid(Option(0, 1), On, 20., 10.),
            bid(Flowgate(0, 1), Off, 20., 12.),
        ],
    ];
    let r = a.run().unwrap();
    assert_eq!(r.rounds[1].mw, [6., 2.]);
}
#[test]
fn arr_priority_and_common_floor() {
    let mut a = market();
    a.stage_1a = vec![bid(Obligation(0, 1), On, 3., 0.)];
    a.stage_1b = vec![
        bid(Obligation(0, 1), On, 4., 0.),
        bid(Obligation(0, 1), On, 10., 0.),
        bid(Obligation(0, 1), Off, 5., 0.),
    ];
    let r = a.run().unwrap();
    assert_eq!(r.stage_1a, [3.]);
    for (x, y) in r.stage_1b.iter().zip([2., 5., 5.]) {
        near(*x, y);
    }
}
#[test]
fn settlement_includes_signed_rights() {
    let mut a = market();
    a.existing = vec![
        bid(Obligation(1, 0), All, 2., 0.),
        bid(Option(1, 0), On, 3., 0.),
        bid(Flowgate(0, 1), On, 4., 0.),
    ];
    for class in [On, Off] {
        a.settlements.push(Settlement {
            class,
            prices: vec![1., 5.],
            flowgate_prices: vec![3.],
            rent: 3.,
        });
    }
    let f = a.run().unwrap().funding;
    near(f[0].balance, -1.);
    assert!(!f[0].adequate);
    near(f[1].payout, -8.);
    assert!(f[1].adequate);
}
#[test]
fn multiple_separation_passes() {
    let mut n = grid();
    n.ptdf.push(vec![1., 0.]);
    n.limits.push([100., 100.]);
    n.outages.push(Outage {
        line: 1,
        lodf: vec![1., -1.],
        limits: vec![[17., 17.], [0., 0.]],
    });
    let r = n
        .clear(
            &[],
            &[
                bid(Option(0, 1), On, 12., 4.),
                bid(Flowgate(0, 1), On, 12., 3.),
            ],
        )
        .unwrap();
    assert_eq!(r.mw, [7., 3.]);
    assert!(r.solves >= 3);
    near(r.min_margin, 0.);
}
#[test]
fn malformed_or_infeasible() {
    let mut n = grid();
    assert!(n.clear(&[bid(Obligation(0, 1), All, 9., 0.)], &[]).is_err());
    assert!(n.clear(&[], &[bid(Flowgate(0, 0), On, 1., 1.)]).is_err());
    assert!(n.clear(&[], &[bid(Option(0, 2), On, 1., 1.)]).is_err());
    n.ptdf[0][0] = f64::NAN;
    assert!(n.clear(&[], &[]).is_err());
}
#[test]
fn tied_bids() {
    let b = bid(Option(0, 1), On, 8., 7.);
    let r = grid().clear(&[], &[b.clone(), b]).unwrap();
    near(r.surplus, 70.);
    near(r.mw.iter().sum(), 10.);
    assert!(r.min_margin >= -1e-7);
}
#[test]
fn vector_and_tail_match_scalar() {
    for n in 0..40 {
        let x: Vec<_> = (0..n).map(|i| i as f64 - 12.).collect();
        let y: Vec<_> = x.iter().rev().copied().collect();
        let [p, q] = option_load(&x, &y, 0.25);
        for (s, v) in [(1., p), (-1., q)] {
            near(
                v,
                x.iter()
                    .zip(&y)
                    .map(|(a, b)| (s * (a + 0.25 * b)).max(0.))
                    .sum(),
            );
        }
    }
}
