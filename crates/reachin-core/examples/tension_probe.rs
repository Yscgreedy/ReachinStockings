//! Replay a local fit against an ordered displacement series.
use reachin_core::tension::{Spring, Tension};
use serde::Deserialize;

#[derive(Deserialize)]
struct Input {
    springs: Vec<Spring>,
    length_mm: Vec<f64>,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let input: Input = serde_json::from_reader(std::io::stdin().lock())?;
    let first = *input.length_mm.first().ok_or("Empty series")?;
    let mut model = Tension::new(&input.springs, first).ok_or("Invalid initial state")?;
    let forces = input
        .length_mm
        .into_iter()
        .map(|x| model.advance(x))
        .collect::<Option<Vec<_>>>()
        .ok_or("Invalid height")?;
    serde_json::to_writer(std::io::stdout().lock(), &forces)?;
    Ok(())
}
