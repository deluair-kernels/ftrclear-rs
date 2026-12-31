use ftrclear_core::Auction;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let auction: Auction = serde_json::from_reader(std::io::stdin().lock())?;
    let report = auction.run()?;
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}
