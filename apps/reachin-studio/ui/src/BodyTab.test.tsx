import { expect, open, test } from "nsh/test";
import { StudioBridge } from "reachin/studio";
import type { StudioSnapshot } from "./types";

function close(actual: number, expected: number, eps = 1e-5) {
  expect(Math.abs(actual - expected) < eps).toBe(true);
}

test("mounted TSX BodyTab controls mannequins, finish, animation, joints, and coexists with WearPanel", async () => {
  StudioBridge.resetSession("studio-main");
  const app = await open("../../App.tsx", {
    platform: "windows",
    width: 1360,
    height: 2200,
  });

  const bridge = StudioBridge.attachOrCreate("studio-main");
  const snap = () => bridge.snapshot() as StudioSnapshot;

  try {
    await app.press("id:tab-body");
    expect(app.accessibility("id:tab-body")?.selected).toBe(true);
    expect(app.shows("人台模型 (CC0 1.0)")).toBe(true);
    expect(app.shows("过渡与动画")).toBe(true);
    expect(app.shows("关节微调")).toBe(true);
    expect(app.shows("静态穿着目标回放（不修改视口）")).toBe(true);

    // Conditional external controls and reset button are hidden for builtin mannequins.
    expect(app.shows("外部人台坐标与单位")).toBe(false);
    expect(app.shows("恢复默认")).toBe(false);
    expect(app.shows("归零")).toBe(false);

    // 1. Built-in CC0 mannequin selection & surface finish.
    for (const mannequin of [
      "cc0_female_generic",
      "cc0_female_athletic",
      "cc0_female_standard",
    ] as const) {
      await app.press(`id:body-builtin-${mannequin}`);
      expect(snap().recipe.pose.mannequin).toBe(mannequin);
      expect(app.accessibility(`id:body-builtin-${mannequin}`)?.selected).toBe(true);
      expect(snap().body_ui.external_selected).toBe(false);
      expect(snap().body_ui.has_external_path).toBe(false);
    }

    await app.press("id:body-finish-studio_clay");
    expect(snap().recipe.pose.mannequin_finish).toBe("studio_clay");
    expect(app.accessibility("id:body-finish-studio_clay")?.selected).toBe(true);

    await app.press("id:body-finish-natural_skin");
    expect(snap().recipe.pose.mannequin_finish).toBe("natural_skin");
    expect(app.accessibility("id:body-finish-natural_skin")?.selected).toBe(true);

    // Refresh local_mannequins safely without mutating recipe revision.
    const revBeforeRefresh = bridge.recipeRevision;
    await app.press("id:body-local-refresh");
    expect(bridge.recipeRevision).toBe(revBeforeRefresh);

    // Hosted stages a byte-verified copy of an existing CC0 OBJ into the
    // gitignored local list. This proves actual mounted path/coordinate/unit
    // staging and applied recipe receipt, not GPU body mesh loading.
    const fixtureName = "reachin-qa-cc0-female-lower.obj";
    const localIndex = snap().local_mannequins.findIndex((entry) => entry.name === fixtureName);
    expect(localIndex >= 0).toBe(true);
    const local = snap().local_mannequins[localIndex];
    expect(local.path.replace(/\\/g, "/")).toBe(`local_mannequins/${fixtureName}`);
    await app.press(`id:body-local-${localIndex}`);
    expect(snap().recipe.body_mesh_path).toBe(local.path);
    expect(snap().body_ui.external_selected).toBe(true);
    expect(snap().body_ui.has_external_path).toBe(true);
    expect(app.shows("外部人台坐标与单位")).toBe(true);
    const externalRev = bridge.recipeRevision;
    const externalRecipe = snap().recipe;
    const externalWear = snap().wear;
    const externalCam = bridge.cameraRevision;
    await app.press("id:body-ori-z_up_positive_y");
    expect(snap().body_input_draft.orientation).toBe("z_up_positive_y");
    expect(snap().body_input_can_apply).toBe(false);
    expect(snap().body_input_dirty).toBe(true);
    expect(app.layout("id:body-draft-apply")).toBe(null);
    await app.press("id:body-unit-mm");
    expect(snap().body_input_draft.units).toBe("mm");
    expect(snap().body_input_can_apply).toBe(true);
    expect(bridge.recipeRevision).toBe(externalRev);
    expect(snap().recipe).toEqual(externalRecipe);
    await app.press("id:body-draft-cancel");
    expect(snap().body_input_dirty).toBe(false);
    expect(snap().body_input_draft.orientation).toBe(null);
    expect(bridge.recipeRevision).toBe(externalRev);

    await app.press("id:body-ori-y_up_positive_z");
    await app.press("id:body-unit-m");
    expect(bridge.recipeRevision).toBe(externalRev);
    await app.press("id:body-draft-apply");
    expect(bridge.recipeRevision).toBe(externalRev + 1);
    expect(snap().recipe.body_input).toEqual({ orientation: "y_up_positive_z", units: "m" });
    expect(snap().body_input_dirty).toBe(false);
    expect(snap().body_ui.body_input_label).toBe("Y 上 / +Z 前 · m");
    expect(snap().wear).toEqual(externalWear);
    expect(bridge.cameraRevision).toBe(externalCam);
    await app.press("id:body-reset-builtin");
    expect(snap().body_ui.external_selected).toBe(false);
    expect(snap().body_ui.has_external_path).toBe(false);
    expect(snap().recipe.body_mesh_path).toBe(null);
    expect(snap().recipe.body_input).toBeUndefined();
    expect(app.shows("外部人台坐标与单位")).toBe(false);

    // 2. Animation & transition duration.
    expect(snap().recipe.pose.animate_walk).toBe(false);
    await app.press("id:body-animate-walk");
    expect(snap().recipe.pose.animate_walk).toBe(true);
    await app.press("id:body-animate-walk");
    expect(snap().recipe.pose.animate_walk).toBe(false);

    const transBefore = snap().recipe.pose.transition_duration;
    await app.press("id:body-transition-duration-plus");
    expect(snap().recipe.pose.transition_duration > transBefore).toBe(true);

    // 3. Joint fine-tuning sliders + conditional 归零 reset button.
    await app.press("id:body-knee-bend-plus");
    expect(snap().recipe.pose.knee_bend > 0).toBe(true);
    expect(snap().body_ui.has_nonzero_joints).toBe(true);
    expect(app.shows("归零")).toBe(true);

    await app.press("id:body-hip-shift-minus");
    expect(snap().recipe.pose.hip_shift < 0).toBe(true);

    await app.press("id:body-heel-arch-plus");
    expect(snap().recipe.pose.heel_arch > 0).toBe(true);

    await app.press("id:body-joints-zero");
    close(snap().recipe.pose.knee_bend, 0);
    close(snap().recipe.pose.hip_shift, 0);
    close(snap().recipe.pose.heel_arch, 0);
    expect(snap().body_ui.has_nonzero_joints).toBe(false);
    expect(app.shows("归零")).toBe(false);

    // 4. WearPanel coexistence inside id:tab-body (independent non-mutating replay state).
    const revBeforeWear = bridge.recipeRevision;
    const camBeforeWear = bridge.cameraRevision;
    expect(snap().wear.selected).toBe(0);
    await app.press("id:wear-right");
    expect(snap().wear.selected).toBe(1);
    expect(app.texts("id:wear-side").join("").includes("当前：右腿")).toBe(true);
    expect(bridge.recipeRevision).toBe(revBeforeWear);
    expect(bridge.cameraRevision).toBe(camBeforeWear);

    // 5. Bridge atomic refusal preserves wear and recipe state.
    const beforeRefuse = snap();
    const revBeforeRefuse = bridge.recipeRevision;
    for (const bad of [
      { op: "stage_orientation", orientation: "z_up_positive_y" },
      { op: "select_local_mannequin", path: "C:/Windows/win.ini" },
      { op: "set_knee_bend", value: 1.5 },
      { op: "apply_body_input" },
    ]) {
      let rejected = false;
      try {
        bridge.bodyDispatch(bad);
      } catch (_) {
        rejected = true;
      }
      expect(rejected).toBe(true);
      expect(bridge.recipeRevision).toBe(revBeforeRefuse);
      expect(snap().recipe).toEqual(beforeRefuse.recipe);
      expect(snap().wear).toEqual(beforeRefuse.wear);
    }

    // 6. Re-attach persistence check.
    const expectedPose = snap().recipe.pose;
    const expectedRev = bridge.recipeRevision;
    const reattached = StudioBridge.attachOrCreate("studio-main");
    try {
      expect(reattached.sessionId).toBe(bridge.sessionId);
      expect(reattached.recipeRevision).toBe(expectedRev);
      expect((reattached.snapshot() as StudioSnapshot).recipe.pose).toEqual(expectedPose);
      expect((reattached.snapshot() as StudioSnapshot).wear.selected).toBe(1);
    } finally {
      reattached.dispose();
    }
  } finally {
    bridge.dispose();
  }
}, 120000);
