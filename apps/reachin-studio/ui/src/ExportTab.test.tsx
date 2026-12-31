import { expect, open, test } from "nsh/test";
import { StudioBridge } from "reachin/studio";
import type { StudioSnapshot } from "./types";

test("mounted TSX ExportTab controls export profile, Optics V1 hint, strict render budget, and frozen-product UI", async () => {
  StudioBridge.resetSession("studio-main");
  const app = await open("../../App.tsx", {
    platform: "windows",
    width: 1360,
    height: 2200,
  });

  const bridge = StudioBridge.attachOrCreate("studio-main");
  const snap = () => bridge.snapshot() as StudioSnapshot;

  try {
    await app.press("id:tab-export");
    expect(app.accessibility("id:tab-export")?.selected).toBe(true);

    // 1. All 3 cards & primary actions present.
    expect(app.shows("工程资产导出")).toBe(true);
    expect(app.shows("导出 GLB + PBR 资产包…")).toBe(true);
    expect(app.shows("配方文件 (.rsk.json)")).toBe(true);
    expect(app.shows("打开配方…")).toBe(true);
    expect(app.shows("保存配方…")).toBe(true);
    expect(app.shows("导入冻结产品为编辑副本…")).toBe(true);
    expect(app.shows("冻结快照只读；保存为新配方，再打开配方即可恢复普通保存。")).toBe(true);
    expect(app.shows("模型面数预算")).toBe(true);
    expect(app.shows("OpenPBR 1.39")).toBe(true);
    expect(app.texts("id:export-stats-detail").join("")).toBe(snap().stats_detail);

    // 2. Normal convention & export fit basis.
    await app.press("id:export-normal-open_g_l");
    expect(snap().recipe.export.normal_convention).toBe("open_g_l");
    expect(app.accessibility("id:export-normal-open_g_l")?.selected).toBe(true);

    await app.press("id:export-normal-direct_x");
    expect(snap().recipe.export.normal_convention).toBe("direct_x");
    expect(app.accessibility("id:export-normal-direct_x")?.selected).toBe(true);

    await app.press("id:export-fit-target_neutral");
    expect(snap().recipe.export.fit_basis).toBe("target_neutral");
    expect(app.accessibility("id:export-fit-target_neutral")?.selected).toBe(true);

    await app.press("id:export-fit-preview_shape");
    expect(snap().recipe.export.fit_basis ?? "preview_shape").toBe("preview_shape");
    expect(app.accessibility("id:export-fit-preview_shape")?.selected).toBe(true);

    // 3. Macro resolution + Optics V1 hint warning without auto-clamping resolution.
    await app.press("id:export-res-4096");
    expect(snap().recipe.export.macro_resolution).toBe(4096);
    expect(snap().optics_resolution_valid).toBe(true);

    await app.press("id:export-optics-v1");
    expect(snap().recipe.export.optics_v1).toBe(true);
    expect(snap().recipe.export.macro_resolution).toBe(4096);
    expect(snap().optics_resolution_valid).toBe(false);
    expect(app.texts("id:export-optics-hint").join("").includes("4096")).toBe(true);
    expect(app.texts("id:export-optics-hint").join("").includes("手动选择")).toBe(true);

    await app.press("id:export-res-1024");
    expect(snap().recipe.export.macro_resolution).toBe(1024);
    expect(snap().optics_resolution_valid).toBe(true);
    expect(app.texts("id:export-optics-hint").join("").includes("Blender")).toBe(true);

    await app.press("id:export-optics-static");
    expect(Boolean(snap().recipe.export.optics_v1)).toBe(false);
    expect(snap().optics_resolution_valid).toBe(true);

    // 4. Weighted sheen, topology strictness, and display scene switches.
    expect(Boolean(snap().recipe.export.gltf_weighted_sheen)).toBe(false);
    await app.press("id:export-weighted-sheen");
    expect(snap().recipe.export.gltf_weighted_sheen).toBe(true);

    await app.press("id:export-topology-strict");
    expect(snap().recipe.export.require_style_topology).toBe(true);
    expect(app.accessibility("id:export-topology-strict")?.selected).toBe(true);

    await app.press("id:export-topology-warn");
    expect(Boolean(snap().recipe.export.require_style_topology)).toBe(false);
    expect(app.accessibility("id:export-topology-warn")?.selected).toBe(true);

    expect(Boolean(snap().recipe.export.display_scene)).toBe(false);
    await app.press("id:export-display-scene");
    expect(snap().recipe.export.display_scene).toBe(true);

    // 5. Render budget presets -> 0 recipeRevision bump!
    const revBeforeBudget = bridge.recipeRevision;
    for (const [id, label, mode] of [
      ["export-budget-original", "原始面数（校验回执）", "original"],
      ["export-budget-fourfold", "原始面数 ×4", "4x"],
      ["export-budget-sixteenfold", "原始面数 ×16", "16x"],
      ["export-budget-off", "关闭（沿用原有导出）", null],
    ] as const) {
      await app.press(`id:${id}`);
      expect(bridge.recipeRevision).toBe(revBeforeBudget);
      expect(app.accessibility(`id:${id}`)?.selected).toBe(true);
      expect(app.texts("id:export-budget-current").join("")).toBe(`当前已应用：${label}`);
      if (mode === null) {
        expect(snap().recipe.export.render_triangle_budget ?? null).toBe(null);
      } else {
        expect(snap().recipe.export.render_triangle_budget?.mode).toBe(mode);
      }
    }

    // 6. Strict custom render budget input: invalid values refuse without clamping or revision bump.
    const typeBudget = async (value: string) => {
      await app.clear("id:export-budget-input");
      if (value !== "") {
        await app.paste("id:export-budget-input", { text: value });
      }
      expect(app.value("id:export-budget-input")).toBe(value);
    };

    for (const bad of ["", "0", "-1", "1.5", "131073"]) {
      await typeBudget(bad);
      if (bad === "") {
        await app.submit("id:export-budget-input");
      } else {
        await app.press("id:export-budget-apply");
      }
      expect(bridge.recipeRevision).toBe(revBeforeBudget);
      expect(snap().recipe.export.render_triangle_budget ?? null).toBe(null);
      expect(app.texts("id:export-budget-error").join("").includes("1–131072")).toBe(true);
    }

    // Valid custom targets apply via button & submit with 0 recipeRevision bump.
    await typeBudget("40000");
    expect(app.texts("id:export-budget-error")).toEqual([]);
    await app.press("id:export-budget-apply");
    expect(bridge.recipeRevision).toBe(revBeforeBudget);
    expect(snap().export_ui.is_custom_render_budget).toBe(true);
    expect(app.accessibility("id:export-budget-apply")?.selected).toBe(true);
    expect(app.texts("id:export-budget-current").join("")).toBe(
      "当前已应用：自定义上限 40000 三角面",
    );

    await typeBudget("131072");
    await app.submit("id:export-budget-input");
    expect(bridge.recipeRevision).toBe(revBeforeBudget);
    expect(snap().recipe.export.render_triangle_budget).toEqual({
      mode: "custom",
      triangles: 131072,
    });
    expect(app.texts("id:export-budget-current").join("")).toBe(
      "当前已应用：自定义上限 131072 三角面",
    );

    // 7. Bridge atomic refusal preserves unrelated state & revision.
    const beforeRefuse = snap();
    const camBefore = bridge.cameraRevision;
    for (const bad of [
      { op: "set_macro_resolution", resolution: 300 },
      { op: "set_normal_convention", convention: "vulkan" },
      { op: "set_fit_basis", basis: "unknown" },
      { op: "unknown_export_op" },
    ]) {
      let rejected = false;
      try {
        bridge.exportDispatch(bad);
      } catch (_) {
        rejected = true;
      }
      expect(rejected).toBe(true);
      expect(bridge.recipeRevision).toBe(revBeforeBudget);
      expect(bridge.cameraRevision).toBe(camBefore);
      expect(snap().recipe).toEqual(beforeRefuse.recipe);
      expect(snap().wear).toEqual(beforeRefuse.wear);
    }

    // 8. Re-attach persistence check.
    const expectedExport = snap().recipe.export;
    const reattached = StudioBridge.attachOrCreate("studio-main");
    try {
      expect(reattached.sessionId).toBe(bridge.sessionId);
      expect(reattached.recipeRevision).toBe(revBeforeBudget);
      expect((reattached.snapshot() as StudioSnapshot).recipe.export).toEqual(expectedExport);
    } finally {
      reattached.dispose();
    }
  } finally {
    bridge.dispose();
  }
}, 120000);
