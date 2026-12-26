use super::*;
use reachin_core::{
    leg_override::LegSide,
    wardrobe_replay::{Command as WardrobeCommand, Session},
};
use std::io::Write;

#[derive(Clone, Copy, Debug)]
pub enum Adjustment {
    HeightMm(f64),
    TwistDeg(f64),
    Reset,
}

/// An editor owns one checked anatomical side. Each snapshot is a standalone
/// V1 request, never a cached resolution supplied by the caller.
pub struct WearSession {
    fit: VerifiedFit,
    side_key: String,
    plan: Plan,
    snapshot: Vec<u8>,
    report: Value,
    future: Vec<Command>,
}
impl WearSession {
    pub fn open(package: &Path, fit_input: &Path, input: &Path) -> Result<Self, String> {
        let snapshot = regional_fit::bounded_read(input, MAX_REQUEST)?;
        let plan: Plan = regional_fit::parse(&snapshot)?;
        let fit = regional_fit::verified_fit(package, fit_input)?;
        let mut session = Session::new(fit.wardrobe.clone());
        session.apply(WardrobeCommand::ImportLegs {
            snapshot: Box::new(fit.overrides.clone()),
        })?;
        let keys = session.cache_keys()?;
        let edits = fit.overrides.input();
        let side_key = keys.pieces[&edits.piece_id].sides[match fit.binding.side {
            LegSide::Left => 0,
            LegSide::Right => 1,
        }]
        .clone();
        let report = evaluate(&plan, &fit, &snapshot, &side_key)?;
        Ok(Self {
            fit,
            side_key,
            plan,
            snapshot,
            report,
            future: vec![],
        })
    }
    pub fn side(&self) -> LegSide {
        self.plan.binding.side
    }
    pub fn report(&self) -> &Value {
        &self.report
    }
    pub fn save_snapshot(&self, out: &Path) -> Result<(), String> {
        regional_fit::publish_with(out, |f| f.write_all(&self.snapshot))
    }
    pub fn save_report(&self, out: &Path) -> Result<(), String> {
        regional_fit::publish_json(out, &self.report)
    }

    pub fn position(&self) -> (usize, usize) {
        let n = self.plan.commands.len();
        (n, n + self.future.len())
    }

    /// Re-evaluate the prefix from the same verified reference domain.
    /// Saving at an intermediate step exports that prefix only.
    pub fn seek(&mut self, step: usize) -> Result<(), String> {
        let (current, total) = self.position();
        if step > total {
            return Err("outside wear timeline".into());
        }
        if current == step {
            return Ok(());
        }
        let mut plan = self.plan.clone();
        plan.commands.extend_from_slice(&self.future);
        let future = plan.commands.split_off(step);
        self.replace(plan)?;
        self.future = future;
        Ok(())
    }

    /// Keep all other authored controls, even after a rejected attempt.
    pub fn adjust(&mut self, edit: Adjustment) -> Result<bool, String> {
        let id = (1..=65)
            .map(|k| format!("studio-{k}"))
            .find(|id| self.plan.commands.iter().all(|cmd| cmd.id() != id))
            .ok_or("no free wear command identity")?;
        if matches!(edit, Adjustment::Reset) {
            return self.append(Command::Reset { id });
        }
        let current = self
            .plan
            .commands
            .iter()
            .find(|c| self.report["effective_id"] == c.id());
        let mut targets = match current {
            Some(Command::Set { targets, .. }) => targets.clone(),
            _ => self.plan.baseline.clone(),
        };
        targets.source = Source::Nominal;
        match edit {
            Adjustment::HeightMm(delta) => {
                targets.wear_height_mm = Some(add(
                    targets.wear_height_mm.ok_or("missing target height")?,
                    finite(delta)?,
                )?)
            }
            Adjustment::TwistDeg(delta) => {
                targets.twist_deg = Some(add(targets.twist_deg.unwrap_or(0.), finite(delta)?)?)
            }
            Adjustment::Reset => unreachable!(),
        }
        self.append(Command::Set { id, targets })
    }

    /// Append a complete target or reset. Semantic rejections are recorded
    /// for deterministic replay. Structural errors leave even the log intact.
    pub fn apply(&mut self, command_json: &str) -> Result<bool, String> {
        if command_json.len() > MAX_REQUEST {
            return Err("oversize wear command".into());
        }
        self.append(regional_fit::parse(command_json.as_bytes())?)
    }

    fn append(&mut self, command: Command) -> Result<bool, String> {
        if !self.future.is_empty() {
            return Err(
                "return to the last step or save and reopen the prefix before editing".into(),
            );
        }

        let mut plan = self.plan.clone();
        plan.commands.push(command);
        self.replace(plan)?;
        Ok(self.report["events"][self.plan.commands.len() - 1]["accepted"] == true)
    }
    fn replace(&mut self, plan: Plan) -> Result<(), String> {
        let snapshot = serde_json::to_vec_pretty(&plan).map_err(|e| e.to_string())?;
        if snapshot.len() > MAX_REQUEST {
            return Err("oversize wear snapshot".into());
        }
        // Evaluate exactly the bytes a new CLI process will consume.
        let checked: Plan = regional_fit::parse(&snapshot)?;
        if serde_json::to_vec(&plan).map_err(|e| e.to_string())?
            != serde_json::to_vec(&checked).map_err(|e| e.to_string())?
        {
            return Err("lossy wear snapshot".into());
        }
        let report = evaluate(&checked, &self.fit, &snapshot, &self.side_key)?;
        self.plan = checked;
        self.snapshot = snapshot;
        self.report = report;
        Ok(())
    }
}

fn evaluate(
    plan: &Plan,
    fit: &VerifiedFit,
    snapshot: &[u8],
    side_key: &str,
) -> Result<Value, String> {
    let mut report = replay(plan, fit, regional_fit::sha(snapshot))?;
    // Bind cache identity to effective controls and their reference frame,
    // never to the UI cursor, command names or rejected attempts.
    let bytes = serde_json::to_vec(&(
        "wear.v1",
        side_key,
        &plan.binding,
        &plan.fit_request_sha256,
        &plan.frame,
        &plan.anchors,
        &report["effective_resolution"]["targets"],
    ))
    .map_err(|e| e.to_string())?;
    let resolution = &report["effective_resolution"];
    let failures: Vec<_> = report["events"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|e| e["accepted"] == false)
        .map(|e| json!({"id":e["id"],"reason":e["reason"],"preserved":e["effective_after"]}))
        .collect();
    report["fold_handoff"] = json!({
        "version":1,"scope":"static_targets_only","binding":plan.binding,
        "frame":plan.frame,"effective_id":report["effective_id"],
        "rest_regions":selected_size(fit)?.regions,
        "material_paths":fit.value["observations"],
        "anchors":resolution["anchors"],"targets":resolution["targets"],
        "reference_partition":resolution["reference_partition"],
        "pending":resolution["pending_or_conflicting_constraints"],
        "rejections":failures,
        "feasibility":resolution["physical_feasibility"]
    });
    report["side_key"] = json!(side_key);
    report["wear_key"] = json!(regional_fit::sha(&bytes));
    Ok(report)
}
