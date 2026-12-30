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
