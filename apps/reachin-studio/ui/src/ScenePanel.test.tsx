import { expect, open, test } from "nsh/test";
import { StudioBridge } from "reachin/studio";
import type { StudioSnapshot } from "./types";

// The panel is mounted via the real App entry, not a standalone simulated UI.
test("mounted TSX scene controls use bundled native assets and preserve other state", async () => {
  StudioBridge.resetSession("studio-main");
  const app = await open("../../App.tsx", { platform: "windows", width: 1360, height: 1800 });
  await app.press("80D");
  await app.press("role:button[侧面]");
  await app.press("内置场景");
  const bridge = StudioBridge.attachOrCreate("studio-main");
  const snap = () => bridge.snapshot() as StudioSnapshot;
  const press = (id: string) => app.press(`id:scene-${id}`);
  const text = (id: string) => app.texts(`id:scene-${id}`).join("");
  try {
    bridge.wearDispatch({ op: "select", index: 1 });
    const baseline = snap();
    expect(baseline.wear.selected).toBe(1);
    const cameraRev = bridge.cameraRevision;
    const invariant = () => {
      const state = snap();
      expect(state.recipe.textile).toEqual(baseline.recipe.textile);
      expect(state.recipe.industrial).toEqual(baseline.recipe.industrial);
      expect(state.wear).toEqual(baseline.wear);
      expect(state.denier_linked).toBe(baseline.denier_linked);
      expect(state.active_camera).toBe(baseline.active_camera);
      expect(bridge.cameraRevision).toBe(cameraRev);
    };
    for (const body of ["cc0_female_generic", "cc0_female_athletic", "cc0_female_standard"]) {
      await press(`body-${body}`);
      expect(snap().recipe.pose.mannequin).toBe(body);
      expect(app.accessibility(`id:scene-body-${body}`)?.selected).toBe(true);
      expect(text("body-status")).toContain("CC0");
      // Headless is not proof that the pending mesh has been generated.
      expect(snap().body_mesh_pending).toBe(true);
      invariant();
    }
    for (const [cut, end] of [["ankle", 0.24], ["knee_high", 0.48], ["over_knee", 0.62], ["pantyhose", 0.90], ["thigh_high", 0.66]] as const) {
      await press(`cut-${cut}`);
      expect(snap().recipe.silhouette.cut_type).toBe(cut);
      expect(Math.abs(snap().recipe.silhouette.s_end - end) < 1e-6).toBe(true);
      expect(text("cut-end")).toContain(end.toFixed(3));
      expect(app.accessibility(`id:scene-cut-${cut}`)?.selected).toBe(true);
      invariant();
    }
    const lighting = snap().recipe.style.lighting;
    const before = snap().recipe;
    for (const next of ["warm_rim", "high_key", "dramatic_dark", "anime_key", "studio_cobalt", "fashion_softbox"]) {
      await press(`light-${next}`);
      expect(snap().recipe.style.lighting).toBe(next);
      expect(app.accessibility(`id:scene-light-${next}`)?.selected).toBe(true);
      invariant();
    }
    await press(`light-${lighting}`);
    expect(snap().recipe).toEqual(before);
    for (const [kit, first] of [["french_garter", "kit_garter_belt"], ["tech_harness_chain", "kit_harness_strap"], ["lolita_frill_bow", "kit_lolita_frill"], ["ballet_lacing", "kit_ballet_lacing"]] as const) {
      await press(`kit-${kit}`);
      const state = snap();
      const ids = state.recipe.accessories?.map(a => a.id) ?? [];
      expect(ids.length > 0).toBe(true);
      expect(state.selected_accessory).toBe(ids[0]);
      expect(ids[0]).toBe(first);
      expect(text("accessories")).toContain(ids[0] as string);
      expect(text("status")).toContain("已应用配饰方案");
      invariant();
    }
    await press("clear-accessories");
    expect(snap().recipe.accessories?.length ?? 0).toBe(0);
    expect(snap().selected_accessory).toBe(null);
    expect(text("accessories")).toContain("配饰 0");
    invariant();
    // Actual mounted posture controls: adjustment, all six explicit static presets,
    // walk stop/start and zero joints are native commands, not a JS pose model.
    const postureBefore = snap().recipe;
    let poseRev = bridge.recipeRevision;
    const checkStep = async (field: "knee_bend" | "hip_shift" | "heel_arch" | "transition_duration", sign: "plus" | "minus") => {
      const before = snap().recipe;
      await press(`${field}-${sign}`);
      const next = Math.fround(before.pose[field] + (sign === "plus" ? 0.1 : -0.1));
      const actual = snap().recipe;
      expect(Math.fround(actual.pose[field])).toBe(next);
      expect(actual).toEqual({ ...before, pose: { ...before.pose, [field]: actual.pose[field] } });
      expect(bridge.recipeRevision).toBe(++poseRev);
      invariant();
    };
    await checkStep("knee_bend", "plus");
    await checkStep("hip_shift", "minus");
    await checkStep("heel_arch", "plus");
    await checkStep("transition_duration", "plus");
    expect(text("knee_bend-value")).toContain("10%");
    expect(text("hip_shift-value")).toContain("-10%");
    expect(text("heel_arch-value")).toContain("10%");
    await press("walk");
    expect(snap().recipe.pose.animate_walk).toBe(true);
    expect(app.accessibility("id:scene-walk")?.selected).toBe(true);
    expect(bridge.recipeRevision).toBe(++poseRev);
    for (const preset of ["a_pose", "relaxed", "contrapposto", "seated", "seated_crossed", "squat"]) {
      const before = snap().recipe;
      await press(`pose-${preset}`);
      const state = snap();
      expect(state.recipe).toEqual({ ...before, pose: { ...before.pose, preset, animate_walk: false } });
      expect(app.accessibility(`id:scene-pose-${preset}`)?.selected).toBe(true);
      expect(app.accessibility("id:scene-walk")?.selected).toBe(false);
      expect(text("pose-current")).toContain(preset);
      expect(bridge.recipeRevision).toBe(++poseRev);
      invariant();
    }
    await press("walk");
    expect(app.accessibility("id:scene-pose-squat")?.selected).toBe(false);
    expect(snap().recipe.pose.animate_walk).toBe(true);
    expect(bridge.recipeRevision).toBe(++poseRev);
    await press("walk");
    expect(snap().recipe.pose.animate_walk).toBe(false);
    expect(app.accessibility("id:scene-pose-squat")?.selected).toBe(true);
    expect(bridge.recipeRevision).toBe(++poseRev);
    const beforeZero = snap().recipe;
    await press("zero-pose");
    expect(snap().recipe).toEqual({ ...beforeZero, pose: { ...beforeZero.pose, knee_bend: 0, hip_shift: 0, heel_arch: 0 } });
    expect(bridge.recipeRevision).toBe(++poseRev);
    invariant();
    // Restore the original transition value via the mounted bounded step.
    await checkStep("transition_duration", "minus");
    expect(Math.abs(snap().recipe.pose.transition_duration - postureBefore.pose.transition_duration) < 1e-6).toBe(true);
    const state = snap();
    const rev = bridge.recipeRevision;
    for (const bad of [
      { op: "set_pose_preset", preset: "unknown" },
      { op: "set_pose_preset", preset: "squat", extra: true },
      { op: "set_pose_adjustment", field: "hip_shift", value: 2 },
      { op: "set_pose_adjustment", field: "knee_bend", value: "NaN" },
    ]) {
      let denied = false;
      try { bridge.sceneDispatch(bad); } catch (_) { denied = true; }
      expect(denied).toBe(true);
      expect(bridge.recipeRevision).toBe(rev);
      expect(snap().recipe).toEqual(state.recipe);
    }
    let refused = false;
    try { bridge.sceneDispatch({ op: "apply_kit", id: "../external.json" }); } catch (_) { refused = true; }
    expect(refused).toBe(true);
    expect(bridge.recipeRevision).toBe(rev);
    expect(snap().recipe).toEqual(state.recipe);
    const reattached = StudioBridge.attachOrCreate("studio-main");
    try {
      expect(reattached.sessionId).toBe(bridge.sessionId);
      expect(reattached.recipeRevision).toBe(rev);
      expect((reattached.snapshot() as StudioSnapshot).recipe).toEqual(state.recipe);
    } finally { reattached.dispose(); }
  } finally { bridge.dispose(); }
}, 120000);
