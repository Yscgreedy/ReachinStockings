//! Reuse the fixed coupon grid with independent, explicitly partitioned observations.
use super::{FIXTURES, Probe, grid, reference};
use std::{error::Error, fmt::Write, fs, io::Read, path::Path};

const HEADER: &str = "synthetic_fixture,split,channel,view_deg,light_deg,value";
// Five scalar probes and their header fit comfortably within this byte bound.
const MAX_MEASUREMENT_BYTES: usize = 8 * 1024;
// Keep these in the same order as Probe::values. One slot per physical probe
// prevents duplicate weighting and train/holdout leakage.
const KEYS: [&str; 5] = [
    "transmission,0,na",
    "directional,-30,30",
    "directional,-20,30",
    "transmission,75,na",
    "directional,-55,50",
];

impl Probe {
    fn values(self) -> [f32; 5] {
        [
            self.normal_t,
            self.peak,
            self.shoulder,
            self.grazing_t,
            self.relit,
        ]
    }
}

#[derive(Clone, Copy)]
struct Reading {
    train: bool,
    value: f32,
}
type Readings = [Option<Reading>; 5];

fn parse(input: &str) -> Result<(&str, Readings), String> {
    let mut lines = input.lines();
    if lines.next() != Some(HEADER) {
        return Err(format!("expected header {HEADER}"));
    }
    let mut readings = [None; 5];
    let mut fixture = None;
    for (i, line) in lines.enumerate() {
        let err = |reason: &str| format!("line {}: {reason}", i + 2);
        let mut fields = line.splitn(3, ',');
        let name = fields.next().unwrap();
        if !FIXTURES.iter().any(|(n, _)| *n == name)
            || fixture.replace(name).is_some_and(|n| n != name)
        {
            return Err(err("unknown or mixed fixture"));
        }
        let train = match fields.next() {
            Some("train") => true,
            Some("holdout") => false,
            _ => return Err(err("expected train or holdout")),
        };
        let (key, raw) = fields
            .next()
            .and_then(|r| r.rsplit_once(','))
            .ok_or_else(|| err("missing fields"))?;
        let k = KEYS
            .iter()
            .position(|&s| s == key)
            .ok_or_else(|| err("unsupported channel/view/light"))?;
        let value: f32 = raw.parse().map_err(|_| err("invalid value"))?;
        if !value.is_finite() || value < 0. || (key.starts_with("transmission") && value > 1.) {
            return Err(err("value outside channel range"));
        }
        if readings[k].replace(Reading { train, value }).is_some() {
            return Err(err("duplicate probe, including across splits"));
        }
    }
    for train in [true, false] {
        if !readings.iter().flatten().any(|r| r.train == train) {
            return Err("need both train and holdout readings".into());
        }
    }
    Ok((fixture.unwrap(), readings))
}

// Equal channel weights, regardless of how many angles each channel supplies.
fn loss(probe: Probe, readings: &Readings, train: bool) -> f64 {
    let mut sums = [0.; 2];
    let mut counts = [0usize; 2];
    for ((key, p), r) in KEYS.iter().zip(probe.values()).zip(readings) {
        if let Some(r) = r
            && r.train == train
        {
            let channel = usize::from(key.starts_with("directional"));
            sums[channel] += (f64::from(p) - f64::from(r.value)).abs();
            counts[channel] += 1;
        }
    }
    sums[0] / counts[0].max(1) as f64 + sums[1] / counts[1].max(1) as f64
}

pub(super) fn run(input: &Path, dir: &Path) -> Result<(), Box<dyn Error>> {
    let mut bytes = Vec::with_capacity(MAX_MEASUREMENT_BYTES + 1);
    fs::File::open(input)?
        .take((MAX_MEASUREMENT_BYTES + 1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_MEASUREMENT_BYTES {
        return Err(format!("measurement CSV exceeds {MAX_MEASUREMENT_BYTES}-byte limit").into());
    }
    let csv = String::from_utf8(bytes).map_err(|_| "measurement CSV is not valid UTF-8")?;
    let (name, readings) = parse(&csv)?;
    let (_, json) = FIXTURES.iter().find(|(n, _)| *n == name).unwrap();
    fs::create_dir(dir)?;
    fs::write(dir.join("input.csv"), &csv)?;
    let candidates = grid(&reference(json));
    let mut ranked: Vec<_> = candidates
        .iter()
        .enumerate()
        .map(|(id, c)| (id, loss(c.probe, &readings, true)))
        .collect();
    ranked.sort_by(|a, b| a.1.total_cmp(&b.1));
    let (first, best) = ranked[0];
    let ties = ranked.iter().take_while(|(_, s)| *s == best).count();
    let base = &candidates[first].recipe.textile;
    let mut unresolved = Vec::new();
    for (id, _) in &ranked[..ties] {
        let t = &candidates[*id].recipe.textile;
        if t.denier != base.denier {
            unresolved.push("denier");
        }
        if t.specular_roughness_override != base.specular_roughness_override {
            unresolved.push("specular_roughness_override");
        }
    }
    unresolved.sort_unstable();
    unresolved.dedup();
    // No tolerance or noise model is justified for this exact synthetic replay.
    // Never promote a runner-up using the holdout.
    let status = if best != 0. {
        "reject_no_exact_train_match"
    } else if ties > 1 {
        "ambiguous"
    } else if loss(candidates[first].probe, &readings, false) != 0. {
        "reject_holdout_mismatch"
    } else {
        "unique_nominal_replay"
    };
    let mut ranking = String::from(
        "synthetic_fixture,recipe,denier,roughness_override,train_loss,holdout_loss,best_tie\n",
    );
    let mut residuals = String::from(
        "synthetic_fixture,recipe,split,channel,view_deg,light_deg,observed,predicted,delta\n",
    );
    for (id, score) in ranked {
        let c = &candidates[id];
        let file = format!("{name}-{id}.rsk.json");
        fs::write(dir.join(&file), c.recipe.to_json_pretty()?)?;
        let t = &c.recipe.textile;
        let roughness = t
            .specular_roughness_override
            .map_or_else(|| "auto".to_owned(), |x| x.to_string());
        writeln!(
            ranking,
            "{name},{file},{},{roughness},{score},{},{}",
            t.denier,
            loss(c.probe, &readings, false),
            score == best
        )?;
        for ((key, p), r) in KEYS.iter().zip(c.probe.values()).zip(readings) {
            if let Some(r) = r {
                let split = if r.train { "train" } else { "holdout" };
                writeln!(
                    residuals,
                    "{name},{file},{split},{key},{},{p},{}",
                    r.value,
                    f64::from(p) - f64::from(r.value)
                )?;
            }
        }
    }
    let summary = format!(
        "synthetic_cpu_coupon={name}\nstatus={status}\nconfidence_interval=unavailable\nbest_train_loss={best}\nexact_train_match={}\nbest_count={ties}\nunresolved_on_grid={}\nnot_inferred=physical_denier,composition,mechanics,skin,light_size\n",
        best == 0.,
        if unresolved.is_empty() {
            "none".to_owned()
        } else {
            unresolved.join(",")
        }
    );
    fs::write(dir.join("ranking.csv"), ranking)?;
    fs::write(dir.join("residuals.csv"), residuals)?;
    fs::write(dir.join("summary.txt"), &summary)?;
    print!("{summary}");
    if status.starts_with("reject_") {
        return Err(status.into());
    }
    Ok(())
}
