import { expect, open, test } from "nsh/test";
import { StudioBridge } from "reachin/studio";
import type { StudioSnapshot } from "./ui/src/types";
import { applyCameraDrag } from "./ui/src/viewport";
import { createMaterialSliderGesture } from "./ui/src/MaterialPanel";

test("renders Studio controls and preserves state when another bridge wrapper attaches", async () => {
  StudioBridge.resetSession("studio-main");

  const app = await open("./App.tsx", {
    platform: "windows",
    width: 1360,
    height: 860,
  });

  expect(app.shows("ReachinStockings Studio")).toBe(true);
  expect(app.shows("Denier: 20D · recipe_rev=1 · cam_rev=1")).toBe(true);

  await app.press("80D");
  await app.waitFor("Denier: 80D · recipe_rev=2 · cam_rev=1");

  await app.wheel("id:viewport", { y: -120 });
  await app.waitFor("Denier: 80D · recipe_rev=2 · cam_rev=2");

  await app.press("Reset Camera");
  await app.waitFor("Denier: 80D · recipe_rev=2 · cam_rev=3");

  expect(app.accessibility("role:button[3/4]")?.selected).toBe(true);
  await app.press("role:button[正面]");
  await app.waitFor("Denier: 80D · recipe_rev=2 · cam_rev=4");
  expect(app.accessibility("role:button[正面]")?.selected).toBe(true);
  await app.hover("id:viewport");
  expect(app.accessibility("role:button[正面]")?.selected).toBe(true);

  // This is an explicit wrapper re-attach, not a running host hot-patch.
  const reattached = StudioBridge.attachOrCreate("studio-main");
  const snap = reattached.snapshot() as StudioSnapshot;
  expect(reattached.attachCount >= 2).toBe(true);
  expect(reattached.recipeRevision).toBe(2);
  expect(reattached.cameraRevision).toBe(4);
  expect(Math.round(snap.recipe.textile.denier)).toBe(80);

  const attachesBefore = reattached.attachCount;
  const adapterBindingsBefore = reattached.rendererCreateCount;
  const reattachedAgain = StudioBridge.attachOrCreate("studio-main");
  expect(reattachedAgain.sessionId).toBe(reattached.sessionId);
  expect(reattachedAgain.attachCount).toBe(attachesBefore + 1);
  expect(reattachedAgain.recipeRevision).toBe(2);
  expect(reattachedAgain.cameraRevision).toBe(4);
  expect(reattachedAgain.rendererCreateCount).toBe(adapterBindingsBefore);

  reattachedAgain.dispose();
  reattached.dispose();
});

test("camera drag binding clears the selected preset only for accepted orbit or pan", () => {
  const key = "studio-camera-drag-test";
  const bridge = StudioBridge.attachOrCreate(key);
  try {
    for (const pan of [false, true]) {
      bridge.setCameraViewpoint(0);
      let selected = (bridge.snapshot() as StudioSnapshot).active_camera;
      const revision = bridge.cameraRevision;
      const clear = () => { selected = null; };

      expect(selected).toBe(0);
      expect(applyCameraDrag(bridge, pan, 150, 10, clear)).toBe(false);
      expect(selected).toBe(0);
      expect((bridge.snapshot() as StudioSnapshot).active_camera).toBe(0);
      expect(bridge.cameraRevision).toBe(revision);

      expect(applyCameraDrag(bridge, pan, 10, -5, clear)).toBe(true);
      expect(selected).toBe(null);
      expect((bridge.snapshot() as StudioSnapshot).active_camera).toBe(null);
      expect(bridge.cameraRevision).toBe(revision + 1);
    }
  } finally {
    bridge.dispose();
    StudioBridge.resetSession(key);
  }
});

test("mounted TSX wear replay matches both generated CLI packages", async () => {
  StudioBridge.resetSession("studio-main");
  const app = await open("./App.tsx", {
    platform: "windows", width: 1360, height: 1800,
  });
  await app.press("id:tab-body");
  const text = (id: string) => app.texts(`id:${id}`).join("");
  // WearPanel is now after the BodyTab controls. Preserve the original
  // exact replay/output checks while making each actual control reachable.
  const revealWear = async (id: string) => {
    const selector = `id:${id}`;
    const view = app.layout("id:inspector");
    const target = app.layout(selector);
    if (!view || !target || target.hidden) throw new Error(`Missing wear control: ${selector}`);
    if (target.clipped) {
      const delta = Math.round(target.y + target.height / 2 - view.y - view.height / 2);
      await app.scroll("id:inspector", delta);
      const visible = app.layout(selector);
      expect(visible !== null && !visible.hidden && !visible.clipped).toBe(true);
    }
    return selector;
  };
  const field = async (id: string, value: string) => {
    const selector = await revealWear(id);
    await app.clear(selector);
    await app.paste(selector, { text: value });
    expect(app.value(selector)).toBe(value);
  };
  const press = async (id: string) => app.press(await revealWear(id));
  const contains = (id: string, value: string) =>
    expect(text(id).includes(value)).toBe(true);

  // Legacy mounted empty-slot regression in the actual BodyTab: both
  // empty sides must reject edit, report and snapshot. The fixture manifest
  // Compare step rejects *any* unexpected file, including these fresh paths.
  const emptyBridge = StudioBridge.attachOrCreate("studio-main");
  try {
    const emptyRev = emptyBridge.recipeRevision;
    const emptyCam = emptyBridge.cameraRevision;
    for (const side of ["left", "right"] as const) {
      await press(`wear-${side}`);
      contains("wear-side", side === "left" ? "当前：左腿" : "当前：右腿");
      await press("wear-reset");
      contains("wear-status", "请先载入该侧快照");
      contains("wear-summary", "尚未载入");
      await field("wear-output", `wear-ci-fixture/${side}/empty-report-refused.json`);
      await press("wear-save-report");
      contains("wear-status", "请先载入该侧快照");
      await field("wear-output", `wear-ci-fixture/${side}/empty-snapshot-refused.json`);
      await press("wear-save-snapshot");
      contains("wear-status", "请先载入该侧快照");
      expect((emptyBridge.snapshot() as StudioSnapshot).wear.loaded).toEqual([false, false]);
      expect(emptyBridge.recipeRevision).toBe(emptyRev);
      expect(emptyBridge.cameraRevision).toBe(emptyCam);
    }
    await press("wear-left");
  } finally {
    emptyBridge.dispose();
  }

  for (const side of ["left", "right"]) {
    const root = `wear-ci-fixture/${side}`;
    await field("wear-path-0", `${root}/knee-high-400`);
    await field("wear-path-1", `${root}/fit-request.json`);
    await field("wear-path-2", `${root}/wear-state-request.json`);
    await press("wear-open");
    contains("wear-status", "已验证资产与快照");
    contains("wear-side", side === "left" ? "当前：左腿" : "当前：右腿");
    await press("wear-start");
    for (let step = 0; step <= 4; step++) {
      if (step > 0) await press("wear-next");
      contains("wear-summary", `${step}/4`);
      if (step === 2) contains("wear-warnings", "overlap");
      if (step === 3) contains("wear-quantities", "堆积预留 40.0");
      await field("wear-output", `${root}/tsx-${step}.json`);
      await press("wear-save-report");
      contains("wear-status", "已保存诊断与褶皱交接报告");
    }
    // Existing outputs must not be overwritten (all ten bytes checked by CI).
    await press("wear-save-report");
    expect(text("wear-status").length > 0).toBe(true);
    expect(text("wear-status").includes("已保存诊断与褶皱交接报告")).toBe(false);
    await press("wear-prev");
    contains("wear-summary", "3/4");
    await press("wear-end");
    contains("wear-summary", "4/4");
  }

  await press("wear-height-down");
  contains("wear-summary", "高度 390.0");
  await press("wear-twist-plus");
  contains("wear-summary", "扭转 5.0°");
  await press("wear-left");
  contains("wear-summary", "高度 400.0");
  contains("wear-side", "当前：左腿");
  await press("wear-right");
  contains("wear-summary", "高度 390.0");

  const beforeInvalid = text("wear-summary");
  await field("wear-path-2", "wear-ci-fixture/right/does-not-exist.json");
  await press("wear-open");
  expect(text("wear-status").length > 0).toBe(true);
  expect(text("wear-status").includes("已验证资产与快照")).toBe(false);
  expect(text("wear-summary")).toBe(beforeInvalid);
  contains("wear-side", "左 已载入 · 右 已载入");

  const output = "wear-ci-fixture/right/tsx-snapshot.json";
  await field("wear-output", output);
  await press("wear-save-snapshot");
  contains("wear-status", "已保存当前步骤及之前的命令");
  await field("wear-path-2", output);
  await press("wear-open");
  contains("wear-status", "已验证资产与快照");
  expect(text("wear-summary")).toBe(beforeInvalid);
  await press("wear-reset");
  contains("wear-summary", "高度 400.0");
  await press("wear-height-down");
  await field("wear-command", '{"op":"reset","id":"tsx-reset"}');
  await press("wear-apply-command");
  contains("wear-status", "已回放");
  contains("wear-summary", "高度 400.0");

  const reattached = StudioBridge.attachOrCreate("studio-main");
  try {
    const snap = reattached.snapshot() as StudioSnapshot;
    expect(snap.wear.selected).toBe(1);
    expect(snap.wear.loaded).toEqual([true,true]);
    expect(snap.wear.summary).toBe(text("wear-summary"));
    expect(reattached.recipeRevision).toBe(1);
    expect(reattached.cameraRevision).toBe(1);
  } finally {
    reattached.dispose();
  }
}, 120000);

test("mounted TSX material overrides use native seeds and preserve other state", async () => {
  // Direct state-machine regression: an external native change in the
  // middle of a gesture must ignore subsequent moves until that release.
  // The next new gesture can accept normally, including an early change
  // before an observing effect has run.
  const gesture = createMaterialSliderGesture();
  expect(gesture.change(0.5)).toBe(true);
  gesture.invalidate();
  expect(gesture.change(0.25)).toBe(false);
  expect(gesture.change(0.25)).toBe(false);
  expect(gesture.release(0.25)).toBe(false);
  expect(gesture.change(0.25)).toBe(true);
  expect(gesture.change(0.25)).toBe(true);
  expect(gesture.release(0.25)).toBe(true);
  expect(gesture.change(0.25)).toBe(true);
  expect(gesture.change(0.75)).toBe(false);
  expect(gesture.change(0.75)).toBe(false);
  expect(gesture.release(0.75)).toBe(false);
  expect(gesture.change(0.75)).toBe(true);
  expect(gesture.release(0.75)).toBe(true);
  expect(gesture.release(0.75)).toBe(false); // no duplicate release commit
  gesture.invalidate(); // idle snapshot change must not cancel a fresh drag
  expect(gesture.change(0.125)).toBe(true);
  expect(gesture.release(0.125)).toBe(true);
  StudioBridge.resetSession("studio-main");
  const app = await open("./App.tsx", { platform: "windows", width: 1360, height: 1800 });
  await app.press("80D");
  await app.press("role:button[侧面]");
  await app.press("id:tab-material");
  await app.press("id:material-subtab-render");
  const bridge = StudioBridge.attachOrCreate("studio-main");
  try {
    bridge.wearDispatch({ op: "select", index: 1 });
    const baseline = bridge.snapshot() as StudioSnapshot;
    expect(baseline.recipe.textile.denier).toBe(80);
    expect(baseline.active_camera).toBe(2);
    expect(baseline.wear.selected).toBe(1);
    const cameraRevision = bridge.cameraRevision;
    const fields = [
      ["CoatWeight", "coat_weight_override", "coat_weight"],
      ["CoatRoughness", "coat_roughness_override", "coat_roughness"],
      ["SpecularRoughness", "specular_roughness_override", "specular_roughness"],
      ["SpecularWeight", "specular_weight_override", "specular_weight"],
      ["Anisotropy", "anisotropy_override", "specular_roughness_anisotropy"],
      ["AxisRotation", "axis_rotation_override", "axis_rotation_half_turns"],
      ["MicroNormal", "micro_normal_override", "micro_normal_gain"],
      ["RoughnessVariation", "roughness_variation_override", "roughness_variation"],
    ] as const;
    const snap = () => bridge.snapshot() as StudioSnapshot;
    const near = (actual: number, expected: number) => expect(Math.abs(actual - expected) < 1e-6).toBe(true);
    const shown = (id: string, mode: string, authored: number, effective: number) => {
      const readback = app.texts(id).join("").match(/^(自动|覆写) (.+) · 生效 (.+)$/);
      expect(readback?.[1]).toBe(mode);
      expect(Math.fround(Number(readback?.[2]))).toBe(Math.fround(authored));
      expect(Math.fround(Number(readback?.[3]))).toBe(Math.fround(effective));
    };
    const typeDecimal = async (id: string, text: string) => {
      await app.clear(id);
      if (text !== "") await app.paste(id, { text });
      expect(app.value(id)).toBe(text);
    };
    const refuse = (command: Record<string, unknown>) => {
      const before = snap();
      const revision = bridge.recipeRevision;
      let rejected = false;
      try {
        bridge.materialOverrideDispatch(command);
      } catch (_) {
        rejected = true;
      }
      expect(rejected).toBe(true);
      expect(bridge.recipeRevision).toBe(revision);
      expect(bridge.cameraRevision).toBe(cameraRevision);
      expect(snap().recipe).toEqual(before.recipe);
      expect(snap().openpbr).toEqual(before.openpbr);
      expect(snap().wear).toEqual(before.wear);
      expect(snap().active_camera).toBe(before.active_camera);
    };
    refuse({ op: "toggle", field: "unknown" });
    for (const [field, slot, effective] of fields) {
      const id = (kind: string) => `id:material-${field}-${kind}`;
      shown(id("value"), "自动", baseline.openpbr[effective], baseline.openpbr[effective]);
      refuse({ op: "set", field, value: 0.5 });
      const rev = bridge.recipeRevision;
      await app.press(id("toggle"));
      const seeded = snap().recipe.textile[slot];
      expect(typeof seeded).toBe("number");
      near(seeded as number, baseline.openpbr[effective]);
      expect(bridge.recipeRevision).toBe(rev + 1);
      shown(id("value"), "覆写", seeded as number, snap().openpbr[effective]);

      // Both directions are exercised without pinning a rounded JS seed.
      const delta = (seeded as number) > 0.98 ? -0.02 : 0.02;
      await app.press(id(delta > 0 ? "plus" : "minus"));
      const edited = snap();
      near(edited.recipe.textile[slot] as number, (seeded as number) + delta);
      near(edited.openpbr[effective], edited.recipe.textile[slot] as number);
      shown(id("value"), "覆写", edited.recipe.textile[slot] as number, edited.openpbr[effective]);
      expect(bridge.recipeRevision).toBe(rev + 2);
      const unchanged = { ...edited.recipe.textile };
      delete unchanged[slot];
      expect({ ...edited.recipe, textile: unchanged }).toEqual(baseline.recipe);
      expect(edited.wear).toEqual(baseline.wear);
      expect(edited.active_camera).toBe(baseline.active_camera);
      expect(bridge.cameraRevision).toBe(cameraRevision);
      refuse({ op: "set", field, value: -0.01 });
      refuse({ op: "set", field, value: 1.01 });
      refuse({ op: "set", field, value: null });

      let expectedRevision = rev + 2;
      const exact = Math.fround(0.1375);
      await typeDecimal(id("input"), ".1375");
      // Exercise both explicit commit paths on real mounted inputs.
      if (field === "CoatWeight" || field === "AxisRotation") {
        await app.submit(id("input"));
      } else {
        await app.press(id("apply"));
      }
      expect(bridge.recipeRevision).toBe(++expectedRevision);
      expect(Math.fround(snap().recipe.textile[slot] as number)).toBe(exact);
      expect(Math.fround(Number(app.value(id("input"))))).toBe(exact);
      shown(id("value"), "覆写", exact, snap().openpbr[effective]);

      await app.press(id("plus"));
      const steppedUp = Math.fround(exact + 0.02);
      expect(Math.fround(snap().recipe.textile[slot] as number)).toBe(steppedUp);
      expect(bridge.recipeRevision).toBe(++expectedRevision);
      await app.press(id("minus"));
      const steppedBack = Math.fround(steppedUp - 0.02);
      expect(Math.fround(snap().recipe.textile[slot] as number)).toBe(steppedBack);
      expect(bridge.recipeRevision).toBe(++expectedRevision);
      expect(Math.fround(Number(app.value(id("input"))))).toBe(steppedBack);

      // These are actual invalid text edits, not direct bridge invocations.
      // Draft edits and refusal must leave native state and revision intact.
      const valid = snap();
      for (const bad of ["", "NaN", "Infinity", "-0.01", "1.01", "0x1", "1.00000000000000001"]) {
        await typeDecimal(id("input"), bad);
        if (bad === "") await app.submit(id("input"));
        else await app.press(id("apply"));
        expect(app.texts(id("input-error")).join("").includes("有限十进制数")).toBe(true);
        expect(bridge.recipeRevision).toBe(expectedRevision);
        expect(snap().recipe).toEqual(valid.recipe);
        expect(snap().openpbr).toEqual(valid.openpbr);
        expect(snap().wear).toEqual(valid.wear);
        expect(bridge.cameraRevision).toBe(cameraRevision);
      }

      if (field === "CoatWeight") {
        await typeDecimal(id("input"), "0.5");
        await app.press(id("apply"));
        expect(bridge.recipeRevision).toBe(++expectedRevision);
        // Pinned NSH's thumb marker supplies a real pointer drag target.
        // Intermediate slider changes are JS-only; release commits once.
        await app.drag(id("thumb"), { x: 30, y: 0 });
        const moved = snap().recipe.textile[slot] as number;
        expect(moved > 0.5 && moved < 1).toBe(true);
        expect(Math.abs(moved * 100 - Math.round(moved * 100)) < 1e-5).toBe(true);
        expect(bridge.recipeRevision).toBe(++expectedRevision);
        expect(Math.fround(Number(app.value(id("input"))))).toBe(Math.fround(moved));
        shown(id("value"), "覆写", moved, snap().openpbr[effective]);
      }

      const finalEdit = snap();
      const finalUnchanged = { ...finalEdit.recipe.textile };
      delete finalUnchanged[slot];
      expect({ ...finalEdit.recipe, textile: finalUnchanged }).toEqual(baseline.recipe);
      expect(finalEdit.wear).toEqual(baseline.wear);
      expect(finalEdit.active_camera).toBe(baseline.active_camera);
      expect(bridge.cameraRevision).toBe(cameraRevision);
      const reattached = StudioBridge.attachOrCreate("studio-main");
      try {
        expect(reattached.sessionId).toBe(bridge.sessionId);
        expect(reattached.recipeRevision).toBe(expectedRevision);
        expect((reattached.snapshot() as StudioSnapshot).recipe).toEqual(finalEdit.recipe);
      } finally {
        reattached.dispose();
      }
      await app.press(id("toggle"));
      expect(snap().recipe).toEqual(baseline.recipe);
      expect(snap().openpbr).toEqual(baseline.openpbr);
      expect(snap().wear).toEqual(baseline.wear);
      expect(snap().active_camera).toBe(baseline.active_camera);
      expect(bridge.recipeRevision).toBe(++expectedRevision);
      expect(bridge.cameraRevision).toBe(cameraRevision);
      shown(id("value"), "自动", baseline.openpbr[effective], baseline.openpbr[effective]);
      // An invalid draft from a disabled slot must not survive re-enabling it.
      if (field === "RoughnessVariation") {
        await app.press(id("toggle"));
        expect(bridge.recipeRevision).toBe(++expectedRevision);
        expect(Math.fround(Number(app.value(id("input"))))).toBe(Math.fround(baseline.openpbr[effective]));
        expect(app.texts(id("input-error"))).toEqual([]);
        await app.press(id("toggle"));
        expect(bridge.recipeRevision).toBe(++expectedRevision);
        expect(snap().recipe).toEqual(baseline.recipe);
      }
    }

    // Real compact inspector: several expanded rows force overflow, and the
    // late material control remains reachable through native headless scroll.
    const compact = await open("./App.tsx", { platform: "windows", width: 1360, height: 860 });
    await compact.press("id:tab-material");
    await compact.press("id:material-subtab-render");
    const top = ["CoatWeight", "CoatRoughness", "SpecularRoughness"];
    // NSH 0.11.1 layout reports true root-relative frames with scroll
    // offset and clipping. Render now has cards above the precision panel:
    // bring each actual button into the compact inspector before pressing.
    // Never scroll an already-visible target at a hard scroll boundary.
    let scrollCount = 0;
    const reveal = async (field: string, center = false) => {
      const selector = `id:material-${field}-toggle`;
      const view = compact.layout("id:inspector");
      const target = compact.layout(selector);
      if (!view || !target || target.hidden) throw new Error(`Missing compact control: ${selector}`);
      const delta = Math.round(target.y + target.height / 2 - view.y - view.height / 2);
      if (target.clipped || (center && Math.abs(delta) > 12)) {
        await compact.scroll("id:inspector", delta);
        scrollCount++;
      }
      const visible = compact.layout(selector);
      expect(visible !== null && !visible.hidden && !visible.clipped).toBe(true);
      return selector;
    };
    for (const field of top) await compact.press(await reveal(field));
    // Return to the top precision control rather than the entire Render
    // sub-tab. Expanded rows must force the last control out of view.
    await reveal(top[0], true);
    expect(compact.layout("id:material-RoughnessVariation-toggle")?.clipped).toBe(true);
    const beforeLateScroll = scrollCount;
    await compact.press(await reveal("RoughnessVariation"));
    expect(scrollCount).toBe(beforeLateScroll + 1);
    expect(snap().recipe.textile.roughness_variation_override).toBe(1);
    await compact.press(await reveal("RoughnessVariation"));
    for (const field of top) await compact.press(await reveal(field));
    expect(snap().recipe).toEqual(baseline.recipe);
    expect(snap().wear).toEqual(baseline.wear);
    expect(bridge.cameraRevision).toBe(cameraRevision);
  } finally {
    bridge.dispose();
  }
}, 120000);
