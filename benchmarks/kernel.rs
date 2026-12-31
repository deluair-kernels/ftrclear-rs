use ftrclear_core::{
    history::{HistoricalScreen, Interchange},
    Auction,
};
use std::{
    fs::File,
    hint::black_box,
    io::{BufWriter, Write},
    time::Instant,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let auction: Auction = serde_json::from_reader(File::open("target/auction.json")?)?;
    let map = serde_json::from_reader(File::open("target/buses.json")?)?;
    let data = Interchange::read(File::open("data/interchange_2025.csv.gz")?)?;
    let screen = HistoricalScreen::new(&auction.network, &data, &map)?;
    let mut output = vec![[0.; 2]; screen.states().len()];
    let jobs: usize = std::env::args().nth(1).unwrap().parse()?;
    let mut file = BufWriter::new(File::create("target/rust.bin")?);
    for i in 0..10 {
        let t = Instant::now();
        screen.peaks(jobs, black_box(&mut output))?;
        let elapsed = t.elapsed().as_secs_f64() * 1e3;
        if i != 0 {
            println!("screen {elapsed}");
            for value in output.iter().flatten() {
                file.write_all(&value.to_ne_bytes())?;
            }
        }
    }
    for i in 0..10 {
        let t = Instant::now();
        let report = black_box(&auction).run()?;
        let elapsed = t.elapsed().as_secs_f64() * 1e3;
        if i != 0 {
            let r = &report.rounds[0];
            println!(
                "clear {elapsed} {} {} {} {}",
                r.surplus, r.min_margin, r.duality_gap, r.solves
            );
            for value in &r.mw {
                file.write_all(&value.to_ne_bytes())?;
            }
        }
    }
    file.flush()?;
    Ok(())
}
