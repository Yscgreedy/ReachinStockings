import { expect, open, test } from "nsh/test";
import { StudioBridge } from "reachin/studio";
import type { StudioSnapshot } from "./ui/src/types";

test("renders Studio bootstrap shell, updates denier/camera, and survives HMR re-attach", async () => {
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

  // Simulate HMR re-evaluation of top-level `StudioBridge.attachOrCreate("studio-main")`.
  const reattached = StudioBridge.attachOrCreate("studio-main");
  const snap = reattached.snapshot() as StudioSnapshot;
  expect(reattached.attachCount >= 2).toBe(true);
  expect(reattached.recipeRevision).toBe(2);
  expect(reattached.cameraRevision).toBe(3);
  expect(Math.round(snap.recipe.textile.denier)).toBe(80);

  const rendererCountBefore = reattached.rendererCreateCount;
  const reattachedAgain = StudioBridge.attachOrCreate("studio-main");
  expect(reattachedAgain.sessionId).toBe(reattached.sessionId);
  expect(reattachedAgain.attachCount).toBe(reattached.attachCount);
  expect(reattachedAgain.rendererCreateCount).toBe(rendererCountBefore);

  reattachedAgain.dispose();
  reattached.dispose();
});
