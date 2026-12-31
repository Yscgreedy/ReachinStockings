import { expect, open, test } from "nsh/test";
import { StudioBridge } from "reachin/studio";
import type { StudioSnapshot } from "./ui/src/types";
import { applyCameraDrag } from "./ui/src/viewport";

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
  await app.press("静态穿着回放");
  const text = (id: string) => app.texts(`id:${id}`).join("");
  const field = async (id: string, value: string) => {
    await app.clear(`id:${id}`);
    await app.paste(`id:${id}`, { text: value });
    expect(app.value(`id:${id}`)).toBe(value);
  };
  const press = (id: string) => app.press(`id:${id}`);
  const contains = (id: string, value: string) =>
    expect(text(id).includes(value)).toBe(true);

  await press("wear-reset");
  contains("wear-status", "请先载入该侧快照");
  contains("wear-summary", "尚未载入");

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
