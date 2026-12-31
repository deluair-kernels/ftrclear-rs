use ftrclear_core::{
    dc::Grid,
    history::{balance, HistoricalScreen, Interchange},
    Auction,
};
use std::{
    env,
    fs::File,
    io::{self, Read},
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args().skip(1).collect();
    if let [mode, auction, map, csv] = args.as_slice() {
        if mode == "screen" {
            let auction: Auction = serde_json::from_reader(File::open(auction)?)?;
            let buses = serde_json::from_reader(File::open(map)?)?;
            let history = Interchange::read(File::open(csv)?)?;
            let screen = HistoricalScreen::new(&auction.network, &history, &buses)?;
            let mut peaks = vec![[0.; 2]; screen.states().len()];
            screen.peaks(std::thread::available_parallelism()?.get(), &mut peaks)?;
            let mut out = io::BufWriter::new(io::stdout().lock());
            use std::io::Write;
            writeln!(out, "scenario,line,forward_peak_mw,reverse_peak_mw")?;
            for ((s, l), [f, r]) in screen.states().iter().zip(peaks) {
                writeln!(out, "{s},{l},{f},{r}")?;
            }
            out.flush()?;
            return Ok(());
        }
    }
    let (mode, path) = match args.as_slice() {
        [] => ("clear", "-"),
        [path] => ("clear", path.as_str()),
        [mode, path] => (mode.as_str(), path.as_str()),
        _ => {
            return Err(
                "usage: ftrclear [clear|dc|balance|interchange] FILE (or - for stdin)".into(),
            )
        }
    };
    let input: Box<dyn Read> = if path == "-" {
        Box::new(io::stdin())
    } else {
        Box::new(File::open(path)?)
    };
    let result = match mode {
        "clear" => {
            serde_json::to_string_pretty(&serde_json::from_reader::<_, Auction>(input)?.run()?)?
        }
        "dc" => serde_json::to_string_pretty(&serde_json::from_reader::<_, Grid>(input)?.build()?)?,
        "balance" => serde_json::to_string_pretty(&balance(input)?)?,
        "interchange" => serde_json::to_string_pretty(&Interchange::read(input)?)?,
        _ => return Err("expected clear, dc, balance or interchange".into()),
    };
    println!("{result}");
    Ok(())
}
