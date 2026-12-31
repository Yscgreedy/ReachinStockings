import { expect, open, test } from "nsh/test";
import { StudioBridge } from "reachin/studio";
import type { StudioSnapshot } from "./types";

function close(actual: number, expected: number, eps = 1e-5) {
  expect(Math.abs(actual - expected) < eps).toBe(true);
}

test("mounted TSX AccessoriesTab controls kits, layers, anchors, shapes, and compound OpenPBR materials", async () => {
  StudioBridge.resetSession("studio-main");
  const app = await open("../../App.tsx", {
    platform: "windows",
    width: 1360,
    height: 2400,
  });

  const bridge = StudioBridge.attachOrCreate("studio-main");
  const snap = () => bridge.snapshot() as StudioSnapshot;
  const item = (id: string) => snap().recipe.accessories!.find((a) => a.id === id)!;
  const text = (id: string) => app.texts(`id:${id}`).join("");
  const typeEditor = async (slider: string, value: string) => {
    await app.press(`id:${slider}-value-btn`);
    await app.clear(`id:${slider}-input`);
    await app.paste(`id:${slider}-input`, { text: value });
  };
  const enter = async (slider: string, value: string) => {
    await typeEditor(slider, value);
    await app.submit(`id:${slider}-input`);
  };
  // A mounted editor either survives the target change and rejects on
  // submit, or was disposed with that target. Neither may write a stale edit.
  const refuseStaleEditor = async (slider: string, recipe: unknown, rev: number) => {
    if (app.layout(`id:${slider}-input`) !== null) {
      await app.submit(`id:${slider}-input`);
      expect(text(`${slider}-input-error`).includes("参数已变化")).toBe(true);
      // Close the now-rebased editor with its exact unchanged displayed value.
      await app.submit(`id:${slider}-input`);
    } else {
      expect(app.layout(`id:${slider}-value-btn`) !== null).toBe(true);
    }
    expect(snap().recipe).toEqual(recipe);
    expect(bridge.recipeRevision).toBe(rev);
  };

  try {
    await app.press("id:tab-accessories");
    expect(app.accessibility("id:tab-accessories")?.selected).toBe(true);
    expect(app.shows("预设解耦与配饰方案")).toBe(true);
    expect(app.shows("添加配饰组件")).toBe(true);
    expect(app.shows("配饰图层")).toBe(true);

    // 1. Preset decoupling toggle + built-in kit switching.
    expect(snap().keep_accessories_on_preset).toBe(true);
    await app.press("id:acc-keep-on-preset");
    expect(snap().keep_accessories_on_preset).toBe(false);
    await app.press("id:acc-keep-on-preset");
    expect(snap().keep_accessories_on_preset).toBe(true);

    await app.press("id:acc-kit-french_garter");
    const kitItems = snap().recipe.accessories ?? [];
    expect(kitItems.length > 0).toBe(true);
    expect(snap().selected_accessory).toBe(kitItems[0].id);
    expect(app.shows(`定位与对称 · ${kitItems[0].name}`)).toBe(true);
    expect(app.shows("形态参数")).toBe(true);
    expect(app.shows("独立 OpenPBR 材质")).toBe(true);

    // Clear all hides contextual inspector.
    await app.press("id:acc-clear-all");
    expect(snap().recipe.accessories?.length ?? 0).toBe(0);
    expect(snap().selected_accessory).toBe(null);
    expect(app.shows("尚未添加配饰，点击上方按钮自由搭配。")).toBe(true);

    // 2. Add primitives + verify ornament auto-attach socket heuristic.
    await app.press("id:acc-add-garter_belt");
    const beltId = snap().selected_accessory!;
    expect(beltId).toBe("acc_1");
    expect(app.shows("主体材质")).toBe(true);
    expect(app.shows("五金辅材")).toBe(true);

    // Adding bow while garter belt is selected auto-attaches to ClipFront.
    await app.press("id:acc-add-bow_ribbon");
    const bowId = snap().selected_accessory!;
    const bow = snap().recipe.accessories!.find((a) => a.id === bowId)!;
    expect(bow.anchor.mode).toBe("attach_to");
    if (bow.anchor.mode === "attach_to") {
      expect(bow.anchor.parent_id).toBe(beltId);
      expect(bow.anchor.socket).toBe("clip_front");
    }
    expect(app.shows("选择父级配饰")).toBe(true);
    expect(app.shows("父级挂点")).toBe(true);

    // 3. Layer stack operations: visibility, reorder up/down, duplicate, delete.
    await app.press(`id:acc-row-vis-${bowId}`);
    expect(snap().recipe.accessories!.find((a) => a.id === bowId)!.enabled).toBe(false);
    await app.press(`id:acc-row-vis-${bowId}`);
    expect(snap().recipe.accessories!.find((a) => a.id === bowId)!.enabled).toBe(true);

    // Move bow up to index 0, then back down to index 1.
    await app.press(`id:acc-row-up-${bowId}`);
    expect(snap().recipe.accessories![0].id).toBe(bowId);
    await app.press(`id:acc-row-down-${bowId}`);
    expect(snap().recipe.accessories![1].id).toBe(bowId);

    // Duplicate & delete copy.
    await app.press(`id:acc-row-dup-${bowId}`);
    const dupId = snap().selected_accessory!;
    expect(dupId !== bowId).toBe(true);
    expect(snap().recipe.accessories!.find((a) => a.id === dupId)!.name.endsWith(" 副本")).toBe(true);

    // Equal-valued independent items: stale authored anchor and an actual
    // held shape drag cannot target the duplicate after selection changes.
    expect(item(bowId).anchor).toEqual(item(dupId).anchor);
    expect(item(bowId).kind).toEqual(item(dupId).kind);
    await app.press(`id:acc-row-select-${bowId}`);
    const itemRev = bridge.recipeRevision;
    const itemRecipe = snap().recipe;
    await typeEditor("acc-anchor-theta", "35");
    await app.press(`id:acc-row-select-${dupId}`);
    expect(snap().selected_accessory).toBe(dupId);
    await refuseStaleEditor("acc-anchor-theta", itemRecipe, itemRev);

    await app.press(`id:acc-row-select-${bowId}`);
    await app.dragAndHold("id:acc-shape-bow-width-thumb", { x: 24, y: 0 });
    expect(bridge.recipeRevision).toBe(itemRev);
    await app.press(`id:acc-row-select-${dupId}`);
    expect(snap().selected_accessory).toBe(dupId);
    await app.drop();
    expect(bridge.recipeRevision).toBe(itemRev);
    expect(snap().recipe).toEqual(itemRecipe);

    const originalBow = item(bowId);
    const oldCopy = item(dupId);
    await app.drag("id:acc-shape-bow-width-thumb", { x: 24, y: 0 });
    expect(bridge.recipeRevision).toBe(itemRev + 1);
    expect(item(bowId)).toEqual(originalBow);
    const changedCopy = item(dupId).kind;
    expect(changedCopy.type === "bow_ribbon" && oldCopy.kind.type === "bow_ribbon"
      && changedCopy.loop_width > oldCopy.kind.loop_width).toBe(true);

    await app.press(`id:acc-row-del-${dupId}`);
    expect(snap().recipe.accessories!.some((a) => a.id === dupId)).toBe(false);

    // 4. Anchor mode switching, socket, sliders, and symmetry on bow.
    await app.press(`id:acc-row-select-${bowId}`);
    expect(snap().selected_accessory).toBe(bowId);

    await app.press("id:acc-socket-outer");
    const afterSock = snap().recipe.accessories!.find((a) => a.id === bowId)!;
    expect(afterSock.anchor.mode === "attach_to" && afterSock.anchor.socket === "outer").toBe(true);

    await typeEditor("acc-anchor-theta", "35");
    const anchorRev = bridge.recipeRevision;
    await app.press("id:acc-anchor-mode-surface");
    expect(bridge.recipeRevision).toBe(anchorRev + 1);
    const surfaceRecipe = snap().recipe;
    await refuseStaleEditor("acc-anchor-theta", surfaceRecipe, anchorRev + 1);
    const afterSurf = snap().recipe.accessories!.find((a) => a.id === bowId)!;
    expect(afterSurf.anchor.mode).toBe("surface");
    if (afterSurf.anchor.mode === "surface") {
      close(afterSurf.anchor.s, 0.60, 1e-4);
    }

    await app.press("id:acc-anchor-s-plus");
    const afterS = snap().recipe.accessories!.find((a) => a.id === bowId)!;
    expect(afterS.anchor.mode === "surface" && afterS.anchor.s > 0.60).toBe(true);

    await app.press("id:acc-anchor-theta-plus");
    const afterTheta = snap().recipe.accessories!.find((a) => a.id === bowId)!;
    expect(afterTheta.anchor.mode === "surface" && afterTheta.anchor.theta_deg > 0).toBe(true);

    await app.press("id:acc-anchor-normal-plus");
    const afterNormal = snap().recipe.accessories!.find((a) => a.id === bowId)!;
    expect(afterNormal.anchor.normal_offset > 0).toBe(true);

    await app.press("id:acc-sym-left_only");
    expect(snap().recipe.accessories!.find((a) => a.id === bowId)!.symmetry).toBe("left_only");

    // 5. Bow shape controls.
    await app.press("id:acc-shape-bow-double");
    const bowAfterShape = snap().recipe.accessories!.find((a) => a.id === bowId)!;
    expect(bowAfterShape.kind.type === "bow_ribbon" && bowAfterShape.kind.double_layer).toBe(true);

    // 6. Select compound garter belt -> test shape + primary & hardware material slots (4 sliders).
    await app.press(`id:acc-row-select-${beltId}`);
    expect(snap().selected_accessory).toBe(beltId);
    await app.press("id:acc-garter-straps-6");
    const beltAfterCount = snap().recipe.accessories!.find((a) => a.id === beltId)!;
    expect(beltAfterCount.kind.type === "garter_belt" && beltAfterCount.kind.strap_count === 6).toBe(true);

    // Primary material preset, color swatch, and 4 sliders.
    await app.press("id:acc-mat-preset-velvet");
    expect(snap().recipe.accessories!.find((a) => a.id === beltId)!.material.preset).toBe("velvet");
    await app.press("id:acc-mat-color-burgundy");
    close(snap().recipe.accessories!.find((a) => a.id === beltId)!.material.base_color[0], 0.24, 1e-3);

    const metalBefore = snap().recipe.accessories!.find((a) => a.id === beltId)!.material.metalness;
    await app.press("id:acc-mat-metalness-plus");
    expect(snap().recipe.accessories!.find((a) => a.id === beltId)!.material.metalness > metalBefore).toBe(true);

    const roughBefore = snap().recipe.accessories!.find((a) => a.id === beltId)!.material.roughness;
    await app.press("id:acc-mat-roughness-minus");
    expect(snap().recipe.accessories!.find((a) => a.id === beltId)!.material.roughness < roughBefore).toBe(true);

    const coatBefore = snap().recipe.accessories!.find((a) => a.id === beltId)!.material.coat_weight;
    await app.press("id:acc-mat-coat-plus");
    expect(snap().recipe.accessories!.find((a) => a.id === beltId)!.material.coat_weight > coatBefore).toBe(true);

    const fuzzBefore = snap().recipe.accessories!.find((a) => a.id === beltId)!.material.fuzz_weight;
    await app.press("id:acc-mat-fuzz-minus");
    expect(snap().recipe.accessories!.find((a) => a.id === beltId)!.material.fuzz_weight < fuzzBefore).toBe(true);

    // Hardware material slot on compound garter belt.
    await app.press("id:acc-mat-slot-hardware");
    await app.press("id:acc-mat-preset-rose_gold");
    const hwMeta = snap().accessories_ui.find((m) => m.id === beltId)!;
    expect(hwMeta.effective_hardware_material.preset).toBe("rose_gold");
    const hwRoughBefore = hwMeta.effective_hardware_material.roughness;
    await app.press("id:acc-mat-roughness-plus");
    const hwRoughAfter = snap().accessories_ui.find((m) => m.id === beltId)!.effective_hardware_material.roughness;
    expect(hwRoughAfter > hwRoughBefore).toBe(true);

    // Same numerical roughness in both compound slots: a stale textbox and
    // actual held drag from primary must not edit hardware after switching.
    await enter("acc-mat-roughness", "0.5");
    await app.press("id:acc-mat-slot-primary");
    await enter("acc-mat-roughness", "0.5");
    const hwRoughness = () => snap().accessories_ui.find((m) => m.id === beltId)!
      .effective_hardware_material.roughness;
    expect(item(beltId).material.roughness).toBe(0.5);
    expect(hwRoughness()).toBe(0.5);
    const slotRev = bridge.recipeRevision;
    const slotRecipe = snap().recipe;
    await typeEditor("acc-mat-roughness", "0.65");
    await app.press("id:acc-mat-slot-hardware");
    expect(app.accessibility("id:acc-mat-slot-hardware")?.selected).toBe(true);
    await refuseStaleEditor("acc-mat-roughness", slotRecipe, slotRev);
    await app.press("id:acc-mat-slot-primary");
    await app.dragAndHold("id:acc-mat-roughness-thumb", { x: 24, y: 0 });
    expect(bridge.recipeRevision).toBe(slotRev);
    await app.press("id:acc-mat-slot-hardware");
    expect(app.accessibility("id:acc-mat-slot-hardware")?.selected).toBe(true);
    await app.drop();
    expect(bridge.recipeRevision).toBe(slotRev);
    expect(snap().recipe).toEqual(slotRecipe);
    await app.drag("id:acc-mat-roughness-thumb", { x: 24, y: 0 });
    expect(bridge.recipeRevision).toBe(slotRev + 1);
    expect(item(beltId).material.roughness).toBe(0.5);
    expect(hwRoughness() > 0.5).toBe(true);

    // 7. Re-attach persistence check.
    const expectedRev = bridge.recipeRevision;
    const expectedAccessories = snap().recipe.accessories;
    const reattached = StudioBridge.attachOrCreate("studio-main");
    try {
      expect(reattached.sessionId).toBe(bridge.sessionId);
      expect(reattached.recipeRevision).toBe(expectedRev);
      expect((reattached.snapshot() as StudioSnapshot).recipe.accessories).toEqual(expectedAccessories);
    } finally {
      reattached.dispose();
    }
  } finally {
    bridge.dispose();
  }
}, 120000);
