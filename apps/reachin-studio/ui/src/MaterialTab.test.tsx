import { expect, open, test } from "nsh/test";
import { StudioBridge } from "reachin/studio";
import type { StudioSnapshot, TensionCurveData } from "./types";

function close(actual: number, expected: number, eps = 1e-6) {
  expect(Math.abs(actual - expected) < eps).toBe(true);
}

test("mounted TSX MaterialTab enforces all 4 industrial_panel invariants", async () => {
  StudioBridge.resetSession("studio-main");
  const app = await open("../../App.tsx", {
    platform: "windows",
    width: 1360,
    height: 2200,
  });

  const bridge = StudioBridge.attachOrCreate("studio-main");
  const snap = () => bridge.snapshot() as StudioSnapshot;
  const text = (id: string) => app.texts(`id:${id}`).join("");
  const enterSliderNumber = async (sliderId: string, entered: string) => {
    await app.press(`id:${sliderId}-value-btn`);
    await app.clear(`id:${sliderId}-input`);
    if (entered !== "") {
      await app.paste(`id:${sliderId}-input`, { text: entered });
    }
    await app.submit(`id:${sliderId}-input`);
  };

  try {
    await app.press("id:tab-material");
    await app.press("id:material-subtab-yarn");
    await app.press("id:yarn-apply-sample");

    // Two components deliberately have equal displayed/numerical values.
    // A still-open editor authored for one cannot write into the other after
    // switching tabs; a fresh explicit action can edit the new component.
    for (const index of [0, 1]) {
      await app.press(`id:yarn-comp-tab-${index}`);
      await app.press("id:yarn-unit-D");
      await enterSliderNumber("yarn-density", "20");
      await enterSliderNumber("yarn-filaments", "24");
    }
    const componentValues = () => (snap().recipe.industrial as Record<string, unknown>)
      .components as Array<{ linear_density: number; filaments: number; unit: string }>;
    expect(componentValues().map((c) => c.linear_density)).toEqual([20, 20]);
    expect(componentValues().map((c) => c.filaments)).toEqual([24, 24]);
    for (const [slider, property, edited, original] of [
      ["yarn-density", "linear_density", 31, 20],
      ["yarn-filaments", "filaments", 9, 24],
    ] as const) {
      await app.press("id:yarn-comp-tab-0");
      await app.press(`id:${slider}-value-btn`);
      await app.clear(`id:${slider}-input`);
      await app.paste(`id:${slider}-input`, { text: String(edited) });
      const before = snap();
      const rev = bridge.recipeRevision;
      await app.press("id:yarn-comp-tab-1");
      await app.submit(`id:${slider}-input`);
      expect(text(`${slider}-input-error`).includes("参数已变化")).toBe(true);
      expect(bridge.recipeRevision).toBe(rev);
      expect(snap().recipe.industrial).toEqual(before.recipe.industrial);
      expect(snap().industrial_draft).toEqual(before.industrial_draft);
      expect(app.value(`id:${slider}-input`)).toBe(String(original));
      await app.clear(`id:${slider}-input`);
      await app.paste(`id:${slider}-input`, { text: String(edited) });
      await app.submit(`id:${slider}-input`);
      expect(bridge.recipeRevision).toBe(rev + 1);
      expect(componentValues().map((c) => c[property])).toEqual([original, edited]);
    }
    await app.press("id:yarn-apply-sample");
    const nominalExample = snap().recipe.industrial as Record<string, unknown>;

    // ── Invariant 1: Numeric input, D <-> dtex lossless roundtrip, invalid text refusal,
    //    optical denier link/unlink, and provenance toggle preserving tension.
    await app.press("id:yarn-comp-tab-1");
    expect(text("yarn-comp-summary")).toBe("PA66 · 20.00 D · 22.22 dtex · 0.83 DPF");
    expect(text("kpi-dpf-value")).toBe("0.83");

    await enterSliderNumber("yarn-filaments", "7");
    const seven = snap().recipe.industrial as Record<string, unknown>;
    const comps7 = seven.components as Array<{
      linear_density: number;
      filaments: number;
      unit: string;
    }>;
    close(comps7[1].linear_density, 20.0);
    expect(comps7[1].filaments).toBe(7);
    expect(seven.scy).toEqual(nominalExample.scy);
    expect(seven.fabric_source).toBe("nominal");
    expect(text("yarn-comp-summary")).toBe("PA66 · 20.00 D · 22.22 dtex · 2.86 DPF");
    expect(text("kpi-dpf-value")).toBe("2.86");

    // Lossless D -> dtex -> D roundtrip (Rust YarnDraft::original preserved)
    await app.press("id:yarn-unit-dtex");
    const metricComps = (snap().recipe.industrial as Record<string, unknown>).components as Array<{
      linear_density: number;
      unit: string;
    }>;
    expect(metricComps[1].unit).toBe("dtex");
    close(metricComps[1].linear_density, 20.0 / 0.9);
    expect(text("yarn-density-value")).toBe("22tx");
    expect(snap().industrial_ui.component_densities[1]).toBe(metricComps[1].linear_density);
    const metricBefore = snap();
    const metricRev = bridge.recipeRevision;
    await app.press("id:yarn-density-value-btn");
    expect(app.value("id:yarn-density-input")).toBe(String(metricComps[1].linear_density));
    await app.submit("id:yarn-density-input");
    expect(bridge.recipeRevision).toBe(metricRev);
    expect(snap().industrial_draft).toEqual(metricBefore.industrial_draft);
    expect(snap().recipe.industrial).toEqual(metricBefore.recipe.industrial);

    await app.press("id:yarn-unit-D");
    const denierComps = (snap().recipe.industrial as Record<string, unknown>).components as Array<{
      linear_density: number;
      unit: string;
    }>;
    expect(denierComps[1].unit).toBe("D");
    close(denierComps[1].linear_density, 20.0);

    // Invalid numeric inputs never mutate live recipe or bump recipeRevision
    const revBeforeInvalid = bridge.recipeRevision;
    const indBeforeInvalid = snap().recipe.industrial;
    await app.press("id:yarn-density-value-btn");
    for (const invalid of ["", "NaN", "not-a-number"]) {
      await app.clear("id:yarn-density-input");
      if (invalid !== "") {
        await app.paste("id:yarn-density-input", { text: invalid });
      }
      await app.submit("id:yarn-density-input");
      expect(text("yarn-density-input-error").includes("有效数值")).toBe(true);
      expect(bridge.recipeRevision).toBe(revBeforeInvalid);
      expect(snap().recipe.industrial).toEqual(indBeforeInvalid);
    }
    // Close editor cleanly by submitting valid current value
    await app.clear("id:yarn-density-input");
    await app.paste("id:yarn-density-input", { text: "20" });
    await app.submit("id:yarn-density-input");

    // Filaments = 0 clamps to 1 in UI range; then restore to 7 and set density = 31
    await enterSliderNumber("yarn-filaments", "0");
    expect(
      ((snap().recipe.industrial as Record<string, unknown>).components as Array<{ filaments: number }>)[1]
        .filaments,
    ).toBe(1);
    await enterSliderNumber("yarn-filaments", "7");
    await enterSliderNumber("yarn-density", "31");
    const linkedDenier = snap().recipe.textile.denier;
    expect(snap().denier_linked).toBe(true);

    // Unlink denier on Look sub-tab, then edit yarn density without altering optical denier
    await app.press("id:material-subtab-look");
    await app.press("id:material-denier-linked");
    expect(snap().denier_linked).toBe(false);
    await app.press("id:material-subtab-yarn");
    await enterSliderNumber("yarn-density", "35");
    expect(snap().recipe.textile.denier).toBe(linkedDenier);
    close(
      ((snap().recipe.industrial as Record<string, unknown>).components as Array<{
        linear_density: number;
      }>)[1].linear_density,
      35.0,
    );

    // Re-link denier
    await app.press("id:material-subtab-look");
    await app.press("id:material-denier-linked");
    expect(snap().denier_linked).toBe(true);
    await app.press("id:material-subtab-yarn");

    // Provenance toggle preserves tension profile
    const tensionBefore = (snap().recipe.industrial as Record<string, unknown>).tension;
    await app.press("id:yarn-source-measured");
    expect((snap().recipe.industrial as Record<string, unknown>).fabric_source).toBe("measured");
    expect((snap().recipe.industrial as Record<string, unknown>).tension).toEqual(tensionBefore);
    await app.press("id:yarn-source-nominal");
    expect((snap().recipe.industrial as Record<string, unknown>).fabric_source).toBe("nominal");

    // ── Invariant 2: Sample reset, weave default, and craft preset clamp activeComp safely
    await app.press("id:yarn-covering-DCY");
    await app.press("id:yarn-comp-tab-2");
    expect(snap().industrial_ui.covering_count).toBe(3);

    await app.press("id:yarn-apply-sample");
    expect(snap().industrial_draft.covering).toBe("SCY");
    expect(text("yarn-comp-summary")).toBe(snap().industrial_ui.component_summaries[0]);
    expect(app.shows("线密度")).toBe(true);

    await app.press("id:yarn-covering-DCY");
    await app.press("id:yarn-comp-tab-2");
    await app.press("id:yarn-reset-default");
    expect(text("yarn-comp-summary")).toBe(snap().industrial_ui.component_summaries[0]);

    await app.press("id:yarn-covering-DCY");
    await app.press("id:yarn-comp-tab-2");
    await app.press("id:material-subtab-look");
    await app.press("id:material-craft-crystal_10d");
    await app.press("id:material-subtab-yarn");
    expect(snap().industrial_draft.covering).toBe("Plain");
    expect(text("yarn-comp-summary")).toBe(snap().industrial_ui.component_summaries[0]);
    expect(app.shows("线密度")).toBe(true);

    // ── Invariant 3: SCY / DCY / ACY process summary parity & missing-process "—" KPI
    await app.press("id:yarn-apply-sample");
    expect(text("yarn-cross-section-summary").includes("1× 螺距估算 0.556 mm")).toBe(true);
    expect(text("yarn-cross-section-summary").includes("外层单丝 24F · 1 层")).toBe(true);

    await app.press("id:yarn-scy-enabled");
    expect(text("yarn-cross-section-summary")).toBe("未提供 SCY 包覆工艺；无包覆成纱估算");
    expect(text("kpi-denier-value")).toBe("—");
    expect((snap().recipe.industrial as Record<string, unknown>).scy).toBeUndefined();

    await app.press("id:yarn-covering-DCY");
    await enterSliderNumber("yarn-dcy-outer-turns", "2000");
    await app.press("id:yarn-comp-tab-2");
    await enterSliderNumber("yarn-filaments", "12");
    expect(text("yarn-cross-section-summary").includes("1× 内 / 外螺距估算 0.833 / 0.500 mm")).toBe(
      true,
    );
    expect(text("yarn-cross-section-summary").includes("外层单丝 12F · 2 层")).toBe(true);
    const dcySpec = snap().recipe.industrial as Record<string, unknown>;
    const dcy = dcySpec.dcy as { inner_turns_per_m: number; outer_turns_per_m: number };
    expect(dcy.inner_turns_per_m).toBe(1200);
    expect(dcy.outer_turns_per_m).toBe(2000);
    const dcyComps = dcySpec.components as Array<{ filaments: number }>;
    expect(dcyComps[1].filaments).toBe(24);
    expect(dcyComps[2].filaments).toBe(12);

    await app.press("id:yarn-covering-ACY");
    expect(text("yarn-cross-section-summary").includes("网络点（输入）120/m")).toBe(true);
    expect(((snap().recipe.industrial as Record<string, unknown>).acy as { nips_per_m: number }).nips_per_m).toBe(120);
    expect(text("yarn-cross-section-summary").includes("外层单丝 24F · 1 层")).toBe(true);
    expect(text("yarn-cross-section-summary").includes("螺距")).toBe(false);

    await app.press("id:yarn-acy-enabled");
    expect(text("yarn-cross-section-summary")).toBe("未提供 ACY 包覆工艺；无包覆成纱估算");
    expect(text("kpi-denier-value")).toBe("—");

    // ── Invariant 4: Heavy yarn modeled density (> 240D) stays distinct from optical [5, 180] clamp
    await app.press("id:yarn-apply-sample");
    await app.press("id:yarn-unit-D");
    await enterSliderNumber("yarn-density", "120");
    await app.press("id:yarn-comp-tab-1");
    await enterSliderNumber("yarn-density", "120");
    await enterSliderNumber("yarn-scy-draft", "1");

    const heavySnap = snap();
    const modeled = heavySnap.kpi.finished_denier as number;
    expect(modeled > 240.0).toBe(true);
    expect(heavySnap.recipe.textile.denier).toBe(180);
    expect(text("kpi-denier-value")).toBe(modeled.toFixed(1));
    expect(text("yarn-cross-section-summary").includes(`成纱估算 ${modeled.toFixed(2)} D`)).toBe(
      true,
    );
  } finally {
    bridge.dispose();
  }
}, 120000);

test("mounted TSX MaterialTab covers all 4 sub-tabs, deferred sliders, and Canvas charts", async () => {
  StudioBridge.resetSession("studio-main");
  const app = await open("../../App.tsx", {
    platform: "windows",
    width: 1360,
    height: 2200,
  });

  const bridge = StudioBridge.attachOrCreate("studio-main");
  const snap = () => bridge.snapshot() as StudioSnapshot;
  const text = (id: string) => app.texts(`id:${id}`).join("");

  try {
    await app.press("id:tab-material");

    // 1. Look sub-tab: weave, reference look, pattern, colors, optical controls
    expect(app.shows("织法与工艺快选")).toBe(true);
    await app.press("id:material-weave-fishnet");
    expect(snap().recipe.textile.weave_type).toBe("fishnet");
    await app.press("id:material-subtab-yarn");
    const fishnetBefore = snap();
    const fishnetRev = bridge.recipeRevision;
    const wales = (fishnetBefore.recipe.industrial as Record<string, unknown>).wales_per_cm as number;
    await app.press("id:yarn-fabric-wales-value-btn");
    expect(app.value("id:yarn-fabric-wales-input")).toBe(String(wales));
    await app.submit("id:yarn-fabric-wales-input");
    expect(bridge.recipeRevision).toBe(fishnetRev);
    expect(snap().industrial_draft).toEqual(fishnetBefore.industrial_draft);
    expect(snap().recipe.industrial).toEqual(fishnetBefore.recipe.industrial);
    await app.press("id:yarn-fabric-wales-value-btn");
    await app.clear("id:yarn-fabric-wales-input");
    await app.paste("id:yarn-fabric-wales-input", { text: "0.65000000001" });
    await app.submit("id:yarn-fabric-wales-input");
    expect(bridge.recipeRevision).toBe(fishnetRev + 1);
    expect((snap().recipe.industrial as Record<string, unknown>).wales_per_cm).toBe(0.65000000001);
    await app.press("id:yarn-reset-default");
    await app.press("id:material-subtab-look");
    await app.press("id:material-reflook-diamond_glint_20d");
    expect(snap().recipe.textile.pattern).toBe("diamond_jacquard");
    expect(app.shows("花型缩放")).toBe(true);
    await app.press("id:material-pattern-color-toggle");
    expect(snap().recipe.textile.pattern_color !== null).toBe(true);
    await app.press("id:material-top-color-toggle");
    expect(snap().recipe.textile.top_color !== null).toBe(true);
    await app.press("id:material-base-swatch-white");
    expect(snap().recipe.textile.base_color[0] > 0.8).toBe(true);
    await app.press("id:material-skin-swatch-deep");
    expect(snap().recipe.textile.skin_color[0] < 0.2).toBe(true);

    const oilBefore = snap().recipe.textile.oiliness;
    await app.press("id:material-oiliness-plus");
    expect(snap().recipe.textile.oiliness > oilBefore).toBe(true);

    // 2. Yarn sub-tab: Canvas mount, machine presets, expert covering constants, and deferred fabric drag
    await app.press("id:material-subtab-yarn");
    expect(text("yarn-cross-section-title").includes("截面模型示意")).toBe(true);
    const yarnCanvas = app.layout("id:yarn-cross-section-canvas");
    expect(yarnCanvas !== null && yarnCanvas.width === 104 && yarnCanvas.height === 104).toBe(true);

    await app.press("id:yarn-needle-preset-600");
    expect(snap().industrial_ui.has_needle_count).toBe(true);
    expect(app.layout("id:yarn-sync-wales") !== null).toBe(true);
    await app.press("id:yarn-cylinder-preset-4_5");
    expect(text("yarn-machine-gauge").includes("针/in")).toBe(true);
    await app.press("id:yarn-sync-wales");

    // Toggle expert mode on to expose covering constants & tension constitutive grid
    await app.press("id:material-expert-toggle");
    expect(app.shows("工程模式 · 包覆常数")).toBe(true);
    expect(app.layout("id:yarn-scy-ref-mm") !== null).toBe(true);

    // Deferred fabric slider drag commits once on release
    const revBeforeFabricDrag = bridge.recipeRevision;
    await app.drag("id:yarn-fabric-circumference-thumb", { x: 40, y: 0 });
    expect(bridge.recipeRevision).toBe(revBeforeFabricDrag + 1);
    const lengthBefore = snap().industrial_draft.fabric[1];
    await app.drag("id:yarn-fabric-length-thumb", { x: 40, y: 0 });
    expect(bridge.recipeRevision).toBe(revBeforeFabricDrag + 2);
    expect(snap().industrial_draft.fabric[1] !== lengthBefore).toBe(true);

    // 3. Mechanics sub-tab: Canvas mount, VBD controls, and all 10 deferred staging invariants
    await app.press("id:material-subtab-mechanics");
    const tensionCanvas = app.layout("id:tension-curve-canvas");
    expect(tensionCanvas !== null && tensionCanvas.width > 0 && tensionCanvas.height === 116).toBe(
      true,
    );
    expect(text("tension-curve-summary").includes("1.5× 载荷")).toBe(true);
    expect(app.shows("工程模式 · 张力本构 8 参")).toBe(true);

    // Actual mounted response drag commits once; native Rust regression separately
    // witnesses zero-revision staging of all ten fabric/response fields.
    const revBeforeStage = bridge.recipeRevision;
    const curveBefore = bridge.getTensionCurve() as TensionCurveData;
    // Nominal previous_peak=[1,1]: a stiffness edit alone cannot introduce
    // unloading history (native chart only emits a segment above 1.05).
    expect(curveBefore.unload_segment).toBe(null);
    await app.drag("id:mech-tension-0-thumb", { x: 30, y: 0 });
    expect(bridge.recipeRevision).toBe(revBeforeStage + 1);
    const curveAfter = bridge.getTensionCurve() as TensionCurveData;
    expect(curveAfter.summary_text !== curveBefore.summary_text).toBe(true);
    expect(curveAfter.unload_segment).toBe(null);
    expect(text("tension-curve-summary")).toBe(curveAfter.summary_text);

    // The actual authored prior-peak control supplies unloading history;
    // exercise both chart DTO branches without enabling dynamic VBD.
    const peak = async (value: string) => {
      await app.press("id:mech-tension-2-value-btn");
      await app.clear("id:mech-tension-2-input");
      await app.paste("id:mech-tension-2-input", { text: value });
      await app.submit("id:mech-tension-2-input");
    };
    const priorPeak = () => ((snap().recipe.industrial as Record<string, unknown>)
      .tension as { previous_peak: [number, number] }).previous_peak;
    expect(priorPeak()).toEqual([1, 1]);
    const peakRev = bridge.recipeRevision;
    await peak("1.5");
    expect(bridge.recipeRevision).toBe(peakRev + 1);
    expect(priorPeak()).toEqual([1.5, 1]);
    const withUnload = bridge.getTensionCurve() as TensionCurveData;
    const segment = withUnload.unload_segment;
    const load = withUnload.load_at_1_5x;
    if (!segment || !load) throw new Error("Authored prior peak must produce native unload segment");
    expect(segment[0][0]).toBe(1.5);
    expect(Number.isFinite(segment[0][1]) && segment[0][1] > 0).toBe(true);
    close(segment[0][1], load[0]);
    expect(segment[1]).toEqual([1.125, 0]);
    const unloadCanvas = app.layout("id:tension-curve-canvas");
    expect(unloadCanvas !== null && unloadCanvas.width > 0 && unloadCanvas.height === 116).toBe(true);
    expect(text("tension-curve-summary")).toBe(withUnload.summary_text);
    expect(snap().industrial_draft.dynamics.enabled).toBe(false);
    await peak("1");
    expect(bridge.recipeRevision).toBe(peakRev + 2);
    expect(priorPeak()).toEqual([1, 1]);
    expect((bridge.getTensionCurve() as TensionCurveData).unload_segment).toBe(null);

    // An out-of-band private stage changes the draft but not revision. A stale
    // mounted slider must not adopt it or commit it on release.
    const externalRev = bridge.recipeRevision;
    bridge.materialDispatch({ op: "stage_fabric_deferred", index: 0, value: 265.123456789 });
    const external = snap();
    await app.drag("id:mech-tension-0-thumb", { x: 30, y: 0 });
    expect(bridge.recipeRevision).toBe(externalRev);
    expect(snap().industrial_draft).toEqual(external.industrial_draft);
    expect(snap().recipe.industrial).toEqual(external.recipe.industrial);
    expect(text("material-tab-error").length > 0).toBe(true);
    await app.press("id:material-subtab-yarn");
    await app.press("id:yarn-apply-sample");
    await app.press("id:material-subtab-mechanics");

    // VBD dynamics controls
    await app.press("id:mech-dynamics-enabled");
    expect(snap().industrial_draft.dynamics.enabled).toBe(true);
    expect(snap().industrial_ui.dynamics_maxima).toEqual([1.5, 0.1, 0.5]);
    close(snap().industrial_ui.dynamics_defaults[2], 0.02);
    expect(snap().industrial_ui.tension_defaults.map((v) => Math.round(v * 100) / 100))
      .toEqual([1, 1, 1, 1, 5, 30, 4, 0.3]);
    // The mounted editor now exposes the full core-authorized range.
    const enterBending = async (value: string) => {
      await app.press("id:mech-bending-value-btn");
      await app.clear("id:mech-bending-input");
      await app.paste("id:mech-bending-input", { text: value });
      await app.submit("id:mech-bending-input");
    };
    await enterBending("0.02");
    close(Number(snap().industrial_draft.dynamics_fields[1]), 0.02);
    await enterBending("0.1");
    close(Number(snap().industrial_draft.dynamics_fields[1]), 0.1);
    const bendingBefore = snap();
    const bendingRev = bridge.recipeRevision;
    await enterBending("0.100001");
    expect(bridge.recipeRevision).toBe(bendingRev);
    expect(snap().recipe).toEqual(bendingBefore.recipe);
    expect(snap().industrial_draft).toEqual(bendingBefore.industrial_draft);
    expect(text("mech-bending-input-error").includes("有效数值")).toBe(true);
    // A rejected edit stays open; re-submit the existing value unchanged.
    await app.clear("id:mech-bending-input");
    await app.paste("id:mech-bending-input", { text: "0.1" });
    await app.submit("id:mech-bending-input");
    expect(bridge.recipeRevision).toBe(bendingRev);
    await app.press("id:mech-region-ankle");
    expect(snap().industrial_draft.dynamics.region).toBe("ankle");
    await app.press("id:mech-hysteresis");
    expect(snap().industrial_draft.dynamics.hysteresis).toBe(false);
    await app.press("id:mech-play");
    await app.press("id:mech-pause");
    await app.press("id:mech-reset");

    // 4. Render sub-tab: bundle, style profile + NPR, debug/strain, post-fx, HDRI, MaterialPanel & OpenPBR IR
    await app.press("id:material-subtab-render");
    expect(app.shows("纤维束散射 · 实验预览")).toBe(true);
    await app.press("id:render-bundle-enabled");
    expect(snap().bundle.enabled).toBe(true);
    expect(app.layout("id:render-bundle-filter") !== null).toBe(true);
    await app.press("id:render-bundle-filter");
    expect(snap().bundle.filter).toBe(true);

    await app.press("id:render-profile-anime_npr");
    expect(snap().recipe.style.profile).toBe("anime_npr");
    expect(app.layout("id:render-npr-steps") !== null).toBe(true);
    await app.press("id:render-npr-steps-plus");
    expect(snap().recipe.style.npr_steps).toBe(4);

    await app.press("id:render-debug-hoop_stretch");
    expect(snap().recipe.style.debug_view).toBe("hoop_stretch");
    await app.press("id:render-debug-shaded");
    expect(snap().recipe.style.debug_view).toBe("shaded");

    await app.press("id:render-postfx-off");
    expect(snap().recipe.style.macro_dof ?? 0).toBe(0);
    await app.press("id:render-postfx-on");
    close(snap().recipe.style.macro_dof ?? 0, 0.4);

    expect(text("render-hdri-name")).toBe("内置程序化影棚 IBL");
    await app.press("id:render-hdri-clear");

    // Mounted MaterialPanel & all 7 read-only OpenPBR 1.39 IR rows
    expect(app.layout("id:material-panel") !== null).toBe(true);
    expect(app.layout("id:openpbr-ir-card") !== null).toBe(true);
    expect(text("openpbr-ir-ior-value").includes("ON")).toBe(true);
    expect(text("openpbr-ir-opacity-value").endsWith("%")).toBe(true);
    expect(text("openpbr-ir-beer-lambert-value").includes("/")).toBe(true);
  } finally {
    bridge.dispose();
  }
}, 120000);
