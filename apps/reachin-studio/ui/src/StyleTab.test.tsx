import { expect, open, test } from "nsh/test";
import { StudioBridge } from "reachin/studio";
import { dispatchStudioShortcut } from "./shell/shortcuts";
import type { StudioSnapshot } from "./types";

test("mounted TSX 5-tab Studio shell, StyleTab, and BottomDock control native state", async () => {
  StudioBridge.resetSession("studio-main");
  const app = await open("../../App.tsx", {
    platform: "windows",
    width: 1360,
    height: 1800,
  });

  const bridge = StudioBridge.attachOrCreate("studio-main");
  const snap = () => bridge.snapshot() as StudioSnapshot;

  try {
    // 1. Default Style tab + TopHeader + BottomDock visibility.
    expect(app.shows("ReachinStockings Studio")).toBe(true);
    expect(app.accessibility("id:tab-style")?.selected).toBe(true);
    expect(app.shows("快速预设")).toBe(true);
    expect(app.shows("长度与版型")).toBe(true);
    expect(app.shows("细节开关")).toBe(true);
    expect(app.shows("加固区设置")).toBe(true);
    expect(app.shows("大腿勒肉感")).toBe(true);
    expect(app.shows("袜口宽度")).toBe(true);
    expect(app.shows("旧版装饰")).toBe(false);

    // 2. 5-tab switching + TopHeader export quick-jump.
    await app.press("id:tab-material");
    expect(app.accessibility("id:tab-material")?.selected).toBe(true);
    expect(app.shows("织法与工艺快选")).toBe(true);
    await app.press("id:material-subtab-render");
    expect(app.shows("OpenPBR 基础材质覆写")).toBe(true);

    await app.press("id:tab-accessories");
    expect(app.accessibility("id:tab-accessories")?.selected).toBe(true);
    expect(app.shows("预设解耦与配饰方案")).toBe(true);

    await app.press("id:tab-body");
    expect(app.accessibility("id:tab-body")?.selected).toBe(true);
    expect(app.shows("人台模型 (CC0 1.0)")).toBe(true);
    expect(app.shows("静态穿着目标回放（不修改视口）")).toBe(true);

    await app.press("id:tab-export");
    expect(app.accessibility("id:tab-export")?.selected).toBe(true);
    expect(app.shows("工程导出与配方管理")).toBe(true);

    await app.press("id:tab-style");
    expect(app.accessibility("id:tab-style")?.selected).toBe(true);
    await app.press("id:header-export-jump");
    expect(app.accessibility("id:tab-export")?.selected).toBe(true);
    await app.press("id:tab-style");

    // 3. Keep-accessories toggle + preset switching.
    expect(snap().keep_accessories_on_preset).toBe(true);
    await app.press("id:style-keep-accessories");
    expect(snap().keep_accessories_on_preset).toBe(false);
    expect(app.shows("保留配饰: 关")).toBe(true);
    await app.press("id:style-keep-accessories");
    expect(snap().keep_accessories_on_preset).toBe(true);
    expect(app.shows("保留配饰: 开")).toBe(true);

    await app.press("id:style-preset-glossy_oil_15d");
    expect(snap().active_preset).toBe("glossy_oil_15d");
    expect(snap().recipe.silhouette.cut_type).toBe("pantyhose");
    expect(snap().style_ui.has_welt).toBe(false);
    expect(app.shows("大腿勒肉感")).toBe(false);

    await app.press("id:style-preset-sheer_20d_black");
    expect(snap().active_preset).toBe("sheer_20d_black");
    expect(snap().style_ui.has_welt).toBe(true);
    expect(app.shows("大腿勒肉感")).toBe(true);

    // 4. Cut selector + welt progressive disclosure + coverage/welt steppers.
    await app.press("id:style-cut-pantyhose");
    expect(snap().recipe.silhouette.cut_type).toBe("pantyhose");
    expect(snap().style_ui.has_welt).toBe(false);
    expect(app.shows("大腿勒肉感")).toBe(false);

    await app.press("id:style-cut-thigh_high");
    expect(snap().recipe.silhouette.cut_type).toBe("thigh_high");
    expect(snap().style_ui.has_welt).toBe(true);
    expect(app.shows("大腿勒肉感")).toBe(true);

    const startBefore = snap().style_ui.coverage_start_fraction;
    await app.press("id:style-coverage-start-plus");
    expect(snap().style_ui.coverage_start_fraction > startBefore).toBe(true);

    const endBefore = snap().style_ui.coverage_end_fraction;
    await app.press("id:style-coverage-end-minus");
    expect(snap().style_ui.coverage_end_fraction < endBefore).toBe(true);

    const squishBefore = snap().recipe.silhouette.thigh_squish;
    await app.press("id:style-thigh-squish-plus");
    expect(snap().recipe.silhouette.thigh_squish > squishBefore).toBe(true);

    // Drag slider thumb and verify single release commit.
    const revBeforeDrag = bridge.recipeRevision;
    const squishBeforeDrag = snap().recipe.silhouette.thigh_squish;
    await app.drag("id:style-thigh-squish-thumb", { x: 40, y: 0 });
    expect(snap().recipe.silhouette.thigh_squish > squishBeforeDrag).toBe(true);
    expect(bridge.recipeRevision).toBe(revBeforeDrag + 1);

    const weltBefore = snap().recipe.silhouette.welt_height;
    await app.press("id:style-welt-height-plus");
    expect(snap().recipe.silhouette.welt_height > weltBefore).toBe(true);

    // 5. Open toe + collapsible reinforcements.
    expect(snap().recipe.silhouette.open_toe).toBe(false);
    await app.press("id:style-open-toe");
    expect(snap().recipe.silhouette.open_toe).toBe(true);

    await app.press("id:style-reinforcement-toggle");
    const toeBefore = snap().recipe.textile.reinforced_toe;
    const heelBefore = snap().recipe.textile.reinforced_heel;
    const gussetBefore = snap().recipe.textile.reinforced_gusset;
    await app.press("id:style-reinf-toe");
    await app.press("id:style-reinf-heel");
    await app.press("id:style-reinf-gusset");
    expect(snap().recipe.textile.reinforced_toe).toBe(!toeBefore);
    expect(snap().recipe.textile.reinforced_heel).toBe(!heelBefore);
    expect(snap().recipe.textile.reinforced_gusset).toBe(!gussetBefore);

    // 6. BottomDock pose, walk toggle, and lighting presets.
    await app.press("id:dock-pose-high_heel");
    expect(snap().recipe.pose.preset).toBe("high_heel");
    expect(snap().recipe.pose.animate_walk).toBe(false);
    expect(app.accessibility("id:dock-pose-high_heel")?.selected).toBe(true);

    await app.press("id:dock-walk-toggle");
    expect(snap().recipe.pose.animate_walk).toBe(true);
    expect(app.accessibility("id:dock-walk-toggle")?.selected).toBe(true);
    expect(app.accessibility("id:dock-pose-high_heel")?.selected).toBe(false);

    await app.press("id:dock-pose-a_pose");
    expect(snap().recipe.pose.preset).toBe("a_pose");
    expect(snap().recipe.pose.animate_walk).toBe(false);

    await app.press("id:dock-light-studio_cobalt");
    expect(snap().recipe.style.lighting).toBe("studio_cobalt");
    expect(app.accessibility("id:dock-light-studio_cobalt")?.selected).toBe(true);

    // 7. Camera preset + turntable toggle advances camera_revision cleanly.
    await app.press("role:button[纱线]");
    expect(snap().active_camera).toBe(5);
    const camBeforeTurn = bridge.cameraRevision;
    await app.press("id:header-turntable");
    expect(app.accessibility("id:header-turntable")?.selected).toBe(true);
    await new Promise((resolve) => setTimeout(resolve, 90));
    await app.press("id:header-turntable");
    expect(app.accessibility("id:header-turntable")?.selected).toBe(false);
    expect(bridge.cameraRevision > camBeforeTurn).toBe(true);

    // 8. Re-attach persistence check.
    const expectedRecipe = snap().recipe;
    const expectedRev = bridge.recipeRevision;
    const expectedCamRev = bridge.cameraRevision;
    const reattached = StudioBridge.attachOrCreate("studio-main");
    try {
      expect(reattached.sessionId).toBe(bridge.sessionId);
      expect(reattached.recipeRevision).toBe(expectedRev);
      expect(reattached.cameraRevision).toBe(expectedCamRev);
      expect((reattached.snapshot() as StudioSnapshot).recipe).toEqual(expectedRecipe);
    } finally {
      reattached.dispose();
    }
  } finally {
    bridge.dispose();
  }
}, 120000);

test("Studio keyboard shortcuts match legacy bindings and ignore repeats or modifiers", () => {
  const key = "studio-shortcuts-test";
  StudioBridge.resetSession(key);
  const bridge = StudioBridge.attachOrCreate(key);
  const snap = () => bridge.snapshot() as StudioSnapshot;
  const plainMods = {
    control: false,
    alt: false,
    shift: false,
    platform: false,
    altGraph: false,
  };
  let appliedCount = 0;
  const onApplied = () => {
    appliedCount += 1;
  };

  try {
    // Repeat & modifier shortcuts must be ignored.
    const rev0 = bridge.recipeRevision;
    const cam0 = bridge.cameraRevision;
    expect(
      dispatchStudioShortcut(
        { key: "r", repeat: true, isComposing: false, modifiers: plainMods },
        bridge,
        onApplied,
      ),
    ).toBe(false);
    expect(
      dispatchStudioShortcut(
        {
          key: "w",
          repeat: false,
          isComposing: false,
          modifiers: { ...plainMods, control: true },
        },
        bridge,
        onApplied,
      ),
    ).toBe(false);
    expect(
      dispatchStudioShortcut(
        {
          key: "1",
          repeat: false,
          isComposing: false,
          modifiers: { ...plainMods, platform: true },
        },
        bridge,
        onApplied,
      ),
    ).toBe(false);
    expect(
      dispatchStudioShortcut(
        { key: " ", repeat: false, isComposing: true, modifiers: plainMods },
        bridge,
        onApplied,
      ),
    ).toBe(false);
    expect(bridge.recipeRevision).toBe(rev0);
    expect(bridge.cameraRevision).toBe(cam0);
    expect(appliedCount).toBe(0);

    // R resets camera.
    bridge.setCameraViewpoint(0);
    const camBeforeR = bridge.cameraRevision;
    expect(
      dispatchStudioShortcut(
        { key: "R", repeat: false, isComposing: false, modifiers: plainMods },
        bridge,
        onApplied,
      ),
    ).toBe(true);
    expect(bridge.cameraRevision).toBe(camBeforeR + 1);
    expect(snap().active_camera).toBe(1);

    // 1 / 2 / 3 switch style profiles.
    for (const [k, expected] of [
      ["2", "stylized_pbr"],
      ["3", "anime_npr"],
      ["1", "photoreal_pbr"],
    ] as const) {
      expect(
        dispatchStudioShortcut(
          { key: k, repeat: false, isComposing: false, modifiers: plainMods },
          bridge,
          onApplied,
        ),
      ).toBe(true);
      expect(snap().recipe.style.profile).toBe(expected);
    }

    // W toggles wireframe.
    expect(
      dispatchStudioShortcut(
        { key: "w", repeat: false, isComposing: false, modifiers: plainMods },
        bridge,
        onApplied,
      ),
    ).toBe(true);
    expect(snap().recipe.style.debug_view).toBe("quad_wireframe");
    expect(
      dispatchStudioShortcut(
        { key: "W", repeat: false, isComposing: false, modifiers: plainMods },
        bridge,
        onApplied,
      ),
    ).toBe(true);
    expect(snap().recipe.style.debug_view).toBe("shaded");

    // Space toggles walk; P cycles pose and clears walk.
    expect(
      dispatchStudioShortcut(
        { key: " ", repeat: false, isComposing: false, modifiers: plainMods },
        bridge,
        onApplied,
      ),
    ).toBe(true);
    expect(snap().recipe.pose.animate_walk).toBe(true);

    const poseBefore = snap().recipe.pose.preset;
    expect(
      dispatchStudioShortcut(
        { key: "p", repeat: false, isComposing: false, modifiers: plainMods },
        bridge,
        onApplied,
      ),
    ).toBe(true);
    expect(snap().recipe.pose.animate_walk).toBe(false);
    expect(snap().recipe.pose.preset !== poseBefore).toBe(true);
    expect(appliedCount).toBe(8);
  } finally {
    bridge.dispose();
    StudioBridge.resetSession(key);
  }
});
