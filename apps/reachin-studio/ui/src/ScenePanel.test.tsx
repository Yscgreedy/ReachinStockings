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
    const baseline = snap();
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
    const state = snap();
    const rev = bridge.recipeRevision;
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
