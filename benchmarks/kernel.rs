use ftrclear_core::option_load;
use std::{hint::black_box, time::Instant};
fn main() {
    let bytes = std::fs::read("target/flows.bin").unwrap();
    let data: Vec<_> = bytes
        .chunks_exact(8)
        .map(|b| f64::from_ne_bytes(b.try_into().unwrap()))
        .collect();
    let (m, n, k) = (data[0] as usize, data[1] as usize, data[2] as usize);
    let (flows, events) = data[3..].split_at(m * n);
    assert_eq!(events.len(), k * (m + 1));
    for run in 0..10 {
        let start = Instant::now();
        let mut sum = [0.; 2];
        for event in black_box(events).chunks_exact(m + 1) {
            let l = event[0] as usize;
            let lost = &flows[l * n..l * n + n];
            for (i, (base, &d)) in flows.chunks_exact(n).zip(&event[1..]).enumerate() {
                if i == l {
                    continue;
                }
                let [p, q] = option_load(base, lost, d);
                sum[0] += p;
                sum[1] += q;
            }
        }
        let elapsed = start.elapsed().as_secs_f64();
        if run > 0 {
            println!("{elapsed} {} {}", sum[0], sum[1]);
        }
    }
}
