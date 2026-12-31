//! Industrial yarn, covering, fabric density, and tension constitutive controller methods
//! (pure Rust, zero NSH dependencies).

use reachin_core::{
    DebugViewMode, PatternType, WeaveType,
    industrial::IndustrialSpec,
};

use crate::industrial::{
    Draft, REFERENCE_LOOK_PRESETS, apply_reference_look, build_yarn_craft_preset,
};

use super::StudioController;
use super::charts::{
    TensionCurveData, YarnCrossSectionData, tension_curve_data, yarn_cross_section_data,
};

impl StudioController {
    /// Update `industrial_draft` without mutating `ViewportState` (used by the 10
    /// deferred sliders while dragging: `fabric[0..2]` + `response[0..8]`).
    pub fn stage_industrial_draft(&mut self, draft: Draft) {
        self.industrial_draft = draft;
    }

    /// Store `draft` and, if valid, commit it to the live `Recipe` & GPU viewport.
    /// When `denier_linked` is enabled, `textile.denier` updates only if the yarn's
    /// estimated finished denier changed.
    pub fn commit_industrial_draft(&mut self, draft: Draft) -> Result<(), String> {
        self.industrial_draft = draft;
        let spec = self.industrial_draft.parse()?;
        let linked = self.denier_linked;
        self.mutate(|rc| {
            let yarn_changed = rc.industrial.estimated_denier() != spec.estimated_denier();
            rc.industrial = spec.clone();
            if linked && yarn_changed {
                rc.sync_denier_from_industrial();
            }
        });
        Ok(())
    }

    /// Commit the currently staged `industrial_draft` to the live `Recipe` & GPU viewport.
    pub fn commit_staged_industrial_draft(&mut self) -> Result<(), String> {
        let draft = self.industrial_draft.clone();
        self.commit_industrial_draft(draft)
    }

    /// Atomically edit a cloned `Draft`, validate via `Draft::parse()`, and commit to the live recipe.
    /// Leaves `industrial_draft` and `ViewportState` untouched if `edit` or `parse` fails.
    pub fn edit_and_commit_draft(
        &mut self,
        edit: impl FnOnce(&mut Draft) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut candidate = self.industrial_draft.clone();
        edit(&mut candidate)?;
        candidate.parse()?;
        self.commit_industrial_draft(candidate)
    }

    /// Atomically edit a cloned `Draft`, validate via `Draft::parse()`, and stage without mutating `ViewportState`.
    /// Leaves `industrial_draft` untouched if `edit` or `parse` fails.
    pub fn edit_and_stage_draft(
        &mut self,
        edit: impl FnOnce(&mut Draft) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut candidate = self.industrial_draft.clone();
        edit(&mut candidate)?;
        candidate.parse()?;
        self.stage_industrial_draft(candidate);
        Ok(())
    }

    pub fn set_weave_type(&mut self, weave: WeaveType) {
        if self.recipe.textile.weave_type == weave {
            return;
        }
        let linked = self.denier_linked;
        self.mutate(|rc| {
            rc.textile.weave_type = weave;
            rc.industrial = IndustrialSpec::for_weave_default(weave);
            if linked {
                rc.sync_denier_from_industrial();
            }
        });
        self.industrial_draft = Draft::new(&self.recipe.industrial);
    }

    pub fn apply_yarn_craft_preset(&mut self, id: &str) -> bool {
        let Some((weave, spec, denier, oil, sheen)) = build_yarn_craft_preset(id) else {
            return false;
        };
        let linked = self.denier_linked;
        self.mutate(|rc| {
            rc.textile.weave_type = weave;
            rc.industrial = spec.clone();
            rc.textile.oiliness = oil;
            rc.textile.sheen = sheen;
            if linked {
                rc.sync_denier_from_industrial();
            } else {
                rc.textile.denier = denier;
            }
        });
        self.industrial_draft = Draft::new(&self.recipe.industrial);
        true
    }

    pub fn apply_reference_look_preset(&mut self, id: &str) -> bool {
        if !REFERENCE_LOOK_PRESETS.iter().any(|p| p.id == id) {
            return false;
        }
        let mut applied = false;
        self.mutate(|rc| {
            applied = apply_reference_look(id, rc);
        });
        if applied {
            self.industrial_draft = Draft::new(&self.recipe.industrial);
        }
        applied
    }

    pub fn apply_industrial_sample(&mut self) {
        let mut sample = IndustrialSpec::parse(include_str!("../../../../docs/industrial-v1.json"))
            .expect("bundled example");
        sample.tension = Some(reachin_core::tension::default_nominal_profile());
        let draft = Draft::new(&sample);
        let _ = self.commit_industrial_draft(draft);
    }

    pub fn reset_industrial_weave_default(&mut self) {
        let linked = self.denier_linked;
        self.mutate(|rc| {
            rc.industrial = IndustrialSpec::for_weave_default(rc.textile.weave_type);
            if linked {
                rc.sync_denier_from_industrial();
            }
        });
        self.industrial_draft = Draft::new(&self.recipe.industrial);
    }

    pub fn sync_wales_from_machine(&mut self) -> bool {
        let Ok(mut spec) = self.industrial_draft.parse() else {
            return false;
        };
        if !spec.sync_wales_from_machine() {
            return false;
        }
        let next = Draft::new(&spec);
        self.commit_industrial_draft(next).is_ok()
    }

    pub fn set_denier_linked(&mut self, linked: bool) {
        self.denier_linked = linked;
        if linked {
            self.mutate(|rc| rc.sync_denier_from_industrial());
        }
    }

    pub fn set_manual_denier(&mut self, denier: f32) {
        self.denier_linked = false;
        self.mutate(|rc| rc.textile.denier = denier);
    }

    pub fn set_pattern(&mut self, pattern: PatternType) {
        self.mutate(|rc| rc.textile.pattern = pattern);
    }

    pub fn set_pattern_scale(&mut self, value: f32) {
        self.mutate(|rc| rc.textile.pattern_scale = value);
    }

    pub fn set_pattern_opacity(&mut self, value: f32) {
        self.mutate(|rc| rc.textile.pattern_opacity = value);
    }

    pub fn set_base_color(&mut self, rgb: [f32; 3]) {
        self.mutate(|rc| rc.textile.base_color = rgb);
    }

    pub fn set_skin_color(&mut self, rgb: [f32; 3]) {
        self.mutate(|rc| rc.textile.skin_color = rgb);
    }

    pub fn set_oiliness(&mut self, value: f32) {
        self.mutate(|rc| rc.textile.oiliness = value);
    }

    pub fn set_sheen(&mut self, value: f32) {
        self.mutate(|rc| rc.textile.sheen = value);
    }

    pub fn set_stretch_power(&mut self, value: f32) {
        self.mutate(|rc| rc.textile.stretch_power = value);
    }

    pub fn set_fiber_relief(&mut self, value: f32) {
        self.mutate(|rc| rc.textile.fiber_relief = value);
    }

    pub fn set_yarn_variation(&mut self, value: f32) {
        self.mutate(|rc| rc.textile.yarn_variation = value);
    }

    pub fn set_npr_steps(&mut self, value: f32) {
        self.mutate(|rc| rc.style.npr_steps = value);
    }

    pub fn set_rim_strength(&mut self, value: f32) {
        self.mutate(|rc| rc.style.rim_strength = value);
    }

    pub fn set_debug_view(&mut self, mode: DebugViewMode) {
        self.mutate(|rc| rc.style.debug_view = mode);
    }

    pub fn set_macro_dof(&mut self, value: f32) {
        self.mutate(|rc| rc.style.macro_dof = value);
    }

    pub fn set_bloom_strength(&mut self, value: f32) {
        self.mutate(|rc| rc.style.bloom_strength = value);
    }

    pub fn set_flyaway_fuzz(&mut self, value: f32) {
        self.mutate(|rc| rc.style.flyaway_fuzz = value);
    }

    pub fn set_hdri_rotation(&mut self, deg: f32) {
        self.mutate(|rc| rc.style.env_hdri_rotation_deg = deg);
    }

    pub fn set_hdri_exposure(&mut self, value: f32) {
        self.mutate(|rc| rc.style.env_hdri_exposure = value);
    }

    pub fn toggle_static_contact(&mut self) {
        let mut draft = self.industrial_draft.clone();
        if let Some(t) = &mut draft.profile {
            t.contact = !t.contact;
        } else {
            draft.profile = Some(reachin_core::tension::default_nominal_profile());
        }
        let _ = self.commit_industrial_draft(draft);
    }

    /// Compute yarn cross-section DTO from the active valid draft (falling back to live recipe).
    #[allow(dead_code)]
    pub fn yarn_cross_section_data(&self) -> YarnCrossSectionData {
        let spec = self
            .industrial_draft
            .parse()
            .unwrap_or_else(|_| self.recipe.industrial.clone());
        yarn_cross_section_data(&spec)
    }

    /// Compute biaxial tension curve DTO from the active valid draft (falling back to live recipe).
    #[allow(dead_code)]
    pub fn tension_curve_data(&self) -> TensionCurveData {
        let spec = self
            .industrial_draft
            .parse()
            .unwrap_or_else(|_| self.recipe.industrial.clone());
        tension_curve_data(&spec)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reachin_core::industrial::{Covering, Source, Unit};

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-9, "{a} != {b}");
    }

    #[test]
    fn industrial_numeric_units_denier_link_and_provenance_invariants() {
        let mut ctrl = StudioController::new_default();
        ctrl.apply_industrial_sample();

        let mut example =
            IndustrialSpec::parse(include_str!("../../../../docs/industrial-v1.json")).unwrap();
        example.tension = Some(reachin_core::tension::default_nominal_profile());
        assert_eq!(ctrl.recipe.industrial, example);

        // Edit filaments & check DPF + KPI
        let mut draft = ctrl.industrial_draft.clone();
        draft.yarns[1].filaments = "7".into();
        ctrl.commit_industrial_draft(draft).unwrap();
        let outer = &ctrl.recipe.industrial.components[1];
        close(outer.denier(), 20.0);
        close(outer.dpf(), 20.0 / 7.0);
        assert_eq!(ctrl.snapshot().kpi.outer_dpf_label, "2.86");
        assert_eq!(ctrl.recipe.industrial.scy, example.scy);
        assert_eq!(ctrl.recipe.industrial.fabric_source, Source::Nominal);

        // Switch D -> dtex -> D preserving exact linear density
        let mut draft = ctrl.industrial_draft.clone();
        draft.yarns[1].switch_unit(Unit::Dtex);
        ctrl.commit_industrial_draft(draft).unwrap();
        assert_eq!(ctrl.recipe.industrial.components[1].unit, Unit::Dtex);
        close(ctrl.recipe.industrial.components[1].linear_density, 20.0 / 0.9);
        close(ctrl.recipe.industrial.components[1].denier(), 20.0);
        let mut draft = ctrl.industrial_draft.clone();
        draft.yarns[1].switch_unit(Unit::D);
        ctrl.commit_industrial_draft(draft).unwrap();
        close(ctrl.recipe.industrial.components[1].linear_density, 20.0);
        assert_eq!(ctrl.recipe.industrial.components[1].unit, Unit::D);

        // Invalid draft must not advance viewport recipe revision
        let rev_before = ctrl.shared.lock().unwrap().recipe_revision;
        let spec_before = ctrl.recipe.industrial.clone();
        let mut bad = ctrl.industrial_draft.clone();
        bad.yarns[1].density = "NaN".into();
        assert!(ctrl.commit_industrial_draft(bad).is_err());
        assert_eq!(ctrl.shared.lock().unwrap().recipe_revision, rev_before);
        assert_eq!(ctrl.recipe.industrial, spec_before);

        // Valid yarn edit updates denier while linked, and stops when unlinked
        let mut draft = Draft::new(&spec_before);
        draft.yarns[1].set_density_value(31.0);
        ctrl.commit_industrial_draft(draft).unwrap();
        assert_eq!(
            ctrl.recipe.textile.denier,
            ctrl.recipe.industrial.estimated_denier().unwrap()
        );
        let locked_denier = ctrl.recipe.textile.denier;
        ctrl.set_denier_linked(false);
        let mut draft = ctrl.industrial_draft.clone();
        draft.yarns[1].set_density_value(35.0);
        ctrl.commit_industrial_draft(draft).unwrap();
        assert_eq!(ctrl.recipe.textile.denier, locked_denier);
        assert_eq!(ctrl.recipe.industrial.components[1].linear_density, 35.0);

        // Re-linking immediately syncs denier
        ctrl.set_denier_linked(true);
        assert_eq!(
            ctrl.recipe.textile.denier,
            ctrl.recipe.industrial.estimated_denier().unwrap()
        );

        // Provenance switch preserves tension profile
        let tension = ctrl.recipe.industrial.tension.clone();
        let mut draft = ctrl.industrial_draft.clone();
        draft.source = Source::Measured;
        ctrl.commit_industrial_draft(draft).unwrap();
        assert_eq!(ctrl.recipe.industrial.fabric_source, Source::Measured);
        assert_eq!(ctrl.recipe.industrial.tension, tension);
        let mut draft = ctrl.industrial_draft.clone();
        draft.source = Source::Nominal;
        ctrl.commit_industrial_draft(draft).unwrap();
        assert_eq!(ctrl.recipe.industrial.fabric_source, Source::Nominal);
    }

    #[test]
    fn sample_reset_and_craft_preset_keep_valid_draft_and_covering() {
        let mut ctrl = StudioController::new_default();
        ctrl.apply_industrial_sample();
        let mut draft = ctrl.industrial_draft.clone();
        draft.set_covering(Covering::DCY);
        ctrl.commit_industrial_draft(draft).unwrap();
        assert_eq!(ctrl.recipe.industrial.covering, Covering::DCY);

        ctrl.apply_industrial_sample();
        assert_eq!(ctrl.recipe.industrial.covering, Covering::SCY);
        assert_eq!(ctrl.industrial_draft.covering, Covering::SCY);

        ctrl.reset_industrial_weave_default();
        assert_eq!(
            ctrl.recipe.industrial,
            IndustrialSpec::for_weave_default(ctrl.recipe.textile.weave_type)
        );
        assert_eq!(ctrl.recipe.textile.denier, ctrl.recipe.industrial.estimated_denier().unwrap());

        assert!(ctrl.apply_yarn_craft_preset("crystal_10d"));
        assert_eq!(ctrl.recipe.industrial.covering, Covering::Plain);
        assert_eq!(ctrl.industrial_draft.covering, Covering::Plain);
    }

    #[test]
    fn covering_reports_and_modeled_density_remain_distinct_from_optical_clamp() {
        let mut ctrl = StudioController::new_default();
        ctrl.apply_industrial_sample();
        assert!(ctrl.yarn_cross_section_data().summary.contains("1× 螺距估算 0.556 mm"));

        let mut draft = ctrl.industrial_draft.clone();
        draft.scy_enabled = false;
        ctrl.commit_industrial_draft(draft).unwrap();
        assert!(
            ctrl.yarn_cross_section_data()
                .summary
                .contains("未提供 SCY 包覆工艺；无包覆成纱估算")
        );
        assert_eq!(ctrl.snapshot().kpi.finished_denier_label, "—");

        // Modeled density > 240D stays distinct from optical [5, 180] clamp
        ctrl.apply_industrial_sample();
        let mut heavy = ctrl.industrial_draft.clone();
        heavy.yarns[0].set_density_value(120.0);
        heavy.yarns[1].set_density_value(120.0);
        heavy.winding[0] = "1".into();
        ctrl.commit_industrial_draft(heavy).unwrap();
        let modeled = reachin_core::covered::Bundle::from_spec(&ctrl.recipe.industrial)
            .unwrap()
            .finished_denier();
        assert!(modeled > 240.0);
        assert_eq!(ctrl.recipe.industrial.estimated_denier(), Some(180.0));
        assert_eq!(ctrl.recipe.textile.denier, 180.0);
        assert_eq!(ctrl.snapshot().kpi.finished_denier_label, format!("{modeled:.1}"));
    }

    #[test]
    fn deferred_staging_does_not_mutate_viewport_until_commit() {
        let mut ctrl = StudioController::new_default();
        ctrl.apply_industrial_sample();
        let rev0 = ctrl.shared.lock().unwrap().recipe_revision;

        // Stage all 10 deferred params (fabric[0..2] + response[0..8])
        let mut draft = ctrl.industrial_draft.clone();
        draft.fabric[0] = "260".into();
        draft.fabric[1] = "640".into();
        draft.response[0] = "1.5".into();
        draft.response[7] = "0.42".into();
        ctrl.stage_industrial_draft(draft);

        // Viewport revision & live recipe remain untouched while dragging
        assert_eq!(ctrl.shared.lock().unwrap().recipe_revision, rev0);
        assert_ne!(ctrl.recipe.industrial.relaxed_circumference_mm, 260.0);
        // Tension chart DTO reflects staged draft live
        let staged_curve = ctrl.tension_curve_data();
        assert!(staged_curve.enabled);

        // Commit pushes staged draft to ViewportState
        ctrl.commit_staged_industrial_draft().unwrap();
        assert_ne!(ctrl.shared.lock().unwrap().recipe_revision, rev0);
        assert_eq!(ctrl.recipe.industrial.relaxed_circumference_mm, 260.0);
        assert_eq!(ctrl.recipe.industrial.relaxed_length_mm, 640.0);
        assert_eq!(ctrl.recipe.industrial.tension.unwrap().poisson, 0.42);
    }

    #[test]
    fn toggle_static_contact_seeds_or_flips_tension_contact() {
        let mut ctrl = StudioController::new_default();
        let initial_contact = ctrl
            .recipe
            .industrial
            .tension
            .as_ref()
            .is_some_and(|t| t.contact);
        ctrl.toggle_static_contact();
        assert_eq!(
            ctrl.recipe
                .industrial
                .tension
                .as_ref()
                .is_some_and(|t| t.contact),
            !initial_contact
        );
        // When tension profile is None, toggling seeds default nominal profile (contact = true)
        let mut draft = ctrl.industrial_draft.clone();
        draft.profile = None;
        ctrl.stage_industrial_draft(draft);
        ctrl.toggle_static_contact();
        assert!(
            ctrl.recipe
                .industrial
                .tension
                .as_ref()
                .is_some_and(|t| t.contact)
        );
    }
}
