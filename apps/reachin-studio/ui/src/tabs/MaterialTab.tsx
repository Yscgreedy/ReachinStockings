import { linkedSignal, signal, Text, View } from "nsh";
import { ActionButton, Card, SwitchRow } from "../components/Card";
import {
  ColorSwatches,
  OptionalColorEditor,
  RgbEditor,
  SKIN_TONE_SWATCHES,
  YARN_COLOR_SWATCHES,
} from "../components/ColorSwatches";
import { MetricKpiStrip } from "../components/KpiStrip";
import { Segmented } from "../components/Segmented";
import { StepperSlider } from "../components/StepperSlider";
import { THEME } from "../theme";
import type {
  MaterialCommand,
  DeferredDraftControls,
  MaterialOverrideCommand,
  MaterialSubTabId,
  PatternType,
  StudioSnapshot,
  TensionCurveData,
  WeaveType,
  YarnCrossSectionData,
} from "../types";
import { MaterialMechanicsSubtab } from "./MaterialMechanicsSubtab";
import { MaterialRenderSubtab } from "./MaterialRenderSubtab";
import { MaterialYarnSubtab } from "./MaterialYarnSubtab";

const DEFAULT_TOP_COLOR: [number, number, number] = [0.22, 0.055, 0.085];
const DEFAULT_PATTERN_COLOR: [number, number, number] = [0.12, 0.10, 0.11];

const SUB_TABS: ReadonlyArray<{ value: MaterialSubTabId; label: string }> = [
  { value: "look", label: "外观" },
  { value: "yarn", label: "纱线" },
  { value: "mechanics", label: "力学" },
  { value: "render", label: "渲染" },
];

const WEAVE_OPTIONS: ReadonlyArray<{ value: WeaveType; label: string }> = [
  { value: "plain_sheer_nylon", label: "平纹" },
  { value: "micro_rib", label: "罗纹" },
  { value: "fishnet", label: "渔网" },
  { value: "opaque_velvet", label: "天鹅绒" },
];

const YARN_CRAFT_PRESETS: ReadonlyArray<{ id: string; label: string }> = [
  { id: "crystal_10d", label: "10D 水晶单丝" },
  { id: "classic_scy_20d", label: "20D 经典SCY" },
  { id: "double_dcy_40d", label: "40D 双包DCY" },
  { id: "air_velvet_80d", label: "80D 空气包绒" },
  { id: "coarse_fishnet", label: "粗纱渔网" },
];

const REFERENCE_LOOK_PRESETS: ReadonlyArray<{ id: string; label: string }> = [
  { id: "diamond_glint_20d", label: "菱格微闪 20D" },
  { id: "white_eyelet_25d", label: "白丝镂空 25D" },
  { id: "studio_cobalt_30d", label: "影棚黑丝 30D" },
];

const PATTERN_OPTIONS: ReadonlyArray<{ value: PatternType; label: string }> = [
  { value: "none", label: "无" },
  { value: "top_stripes", label: "条纹" },
  { value: "polka_dot", label: "波点" },
  { value: "argyle", label: "菱格" },
  { value: "heart_motif", label: "爱心" },
  { value: "diamond_jacquard", label: "菱格提花" },
  { value: "eyelet_lace", label: "镂空蕾丝" },
];

function formatDenierTier(v: number): string {
  const tier = v < 25 ? "薄透" : v < 60 ? "半透" : "厚密";
  return `${Math.round(v)}D · ${tier}`;
}

export function MaterialTab(props: {
  snapshot: StudioSnapshot;
  yarnCrossSection: YarnCrossSectionData;
  tensionCurve: TensionCurveData;
  materialError: string | null;
  materialTabError: string | null;
  dispatchMaterial: (command: MaterialCommand) => boolean;
  deferred: DeferredDraftControls;
  dispatchOverride: (command: MaterialOverrideCommand) => void;
  onOpenHdri: () => void;
}) {
  const subtab = signal<MaterialSubTabId>("look");
  const expertMode = signal(false);
  let lastComp = 0;
  const activeComp = linkedSignal(() => {
    const count = props.snapshot.industrial_ui.covering_count;
    lastComp = lastComp < count ? lastComp : 0;
    return lastComp;
  });
  const selectComp = (idx: number) => {
    lastComp = idx;
    activeComp.set(idx);
  };

  const tex = () => props.snapshot.recipe.textile;

  return (
    <View testID="material-tab" style={{ flexDirection: "column", gap: 9 }}>
      {/* Sub-tab bar + Expert mode toggle */}
      <View
        testID="material-subtab-bar"
        style={{ flexDirection: "row", alignItems: "center", gap: 6 }}
      >
        <View style={{ flex: 1 }}>
          <Segmented
            fullWidth
            options={SUB_TABS.map((t) => ({
              value: t.value,
              label: t.label,
              testID: `material-subtab-${t.value}`,
            }))}
            value={subtab()}
            onChange={(next) => { if (next !== subtab()) props.deferred.cancelActive(); subtab.set(next); }}
          />
        </View>
        <ActionButton
          testID="material-expert-toggle"
          label="工程"
          active={expertMode()}
          onPress={() => { props.deferred.cancelActive(); expertMode.set(!expertMode()); }}
        />
      </View>

      {/* Persistent 5-pill physical/optical KPI strip */}
      <MetricKpiStrip kpi={props.snapshot.kpi} />

      {/* Sub-tab 1: Look (外观) */}
      {subtab() === "look" && (
        <View testID="material-look-subtab" style={{ flexDirection: "column", gap: 9 }}>
          <Card testID="material-weave-card" title="织法与工艺快选">
            <Segmented
              testID="material-weave-segmented"
              fullWidth
              options={WEAVE_OPTIONS.map((w) => ({
                value: w.value,
                label: w.label,
                testID: `material-weave-${w.value}`,
              }))}
              value={tex().weave_type}
              onChange={(weave) => props.dispatchMaterial({ op: "set_weave", weave })}
            />
            <Text style={{ fontSize: 10.5, fontWeight: "500", color: THEME.textMuted }}>
              纱线工艺快捷预设
            </Text>
            <View style={{ flexDirection: "row", flexWrap: "wrap", gap: 5 }}>
              {YARN_CRAFT_PRESETS.map((p) => (
                <ActionButton
                  testID={`material-craft-${p.id}`}
                  label={p.label}
                  onPress={() =>
                    props.dispatchMaterial({ op: "apply_yarn_craft_preset", id: p.id })
                  }
                />
              ))}
            </View>
            <Text style={{ fontSize: 10.5, fontWeight: "500", color: THEME.textMuted }}>
              参考质感样板（一键复现）
            </Text>
            <View style={{ flexDirection: "row", flexWrap: "wrap", gap: 5 }}>
              {REFERENCE_LOOK_PRESETS.map((p) => (
                <ActionButton
                  testID={`material-reflook-${p.id}`}
                  label={p.label}
                  onPress={() =>
                    props.dispatchMaterial({ op: "apply_reference_look", id: p.id })
                  }
                />
              ))}
            </View>
          </Card>

          <Card testID="material-pattern-card" title="织物组织与提花">
            <View style={{ flexDirection: "row", flexWrap: "wrap", gap: 5 }}>
              {PATTERN_OPTIONS.map((p) => (
                <ActionButton
                  testID={`material-pattern-${p.value}`}
                  label={p.label}
                  active={tex().pattern === p.value}
                  onPress={() =>
                    props.dispatchMaterial({ op: "set_pattern", pattern: p.value })
                  }
                />
              ))}
            </View>
            {tex().pattern !== "none" && (
              <View style={{ flexDirection: "column", gap: 6 }}>
                <StepperSlider
                  testID="material-pattern-scale"
                  label="花型缩放"
                  min={0.25}
                  max={4.0}
                  step={0.1}
                  editable
                  value={tex().pattern_scale}
                  formatValue={(v) => `${v.toFixed(2)}×`}
                  onCommit={(value) =>
                    props.dispatchMaterial({ op: "set_pattern_scale", value })
                  }
                />
                <StepperSlider
                  testID="material-pattern-opacity"
                  label="花型强度"
                  min={0}
                  max={1}
                  step={0.02}
                  editable
                  value={tex().pattern_opacity}
                  formatValue={(v) => `${Math.round(v * 100)}%`}
                  onCommit={(value) =>
                    props.dispatchMaterial({ op: "set_pattern_opacity", value })
                  }
                />
                <OptionalColorEditor
                  testID="material-pattern-color"
                  label="自定义花型纱线色"
                  color={tex().pattern_color}
                  fallback={DEFAULT_PATTERN_COLOR}
                  onToggle={() => props.dispatchMaterial({ op: "toggle_pattern_color" })}
                  onChange={(rgb) =>
                    props.dispatchMaterial({ op: "set_pattern_color", rgb })
                  }
                />
              </View>
            )}
          </Card>

          <Card testID="material-color-card" title="色彩与肤色">
            <Text style={{ fontSize: 10.5, fontWeight: "500", color: THEME.textMuted }}>
              纱线颜色
            </Text>
            <ColorSwatches
              testID="material-base-swatch"
              options={YARN_COLOR_SWATCHES}
              activeColor={tex().base_color}
              onSelect={(rgb) => props.dispatchMaterial({ op: "set_base_color", rgb })}
            />
            <RgbEditor
              testID="material-base-rgb"
              color={tex().base_color}
              onChange={(rgb) => props.dispatchMaterial({ op: "set_base_color", rgb })}
            />
            <OptionalColorEditor
              testID="material-top-color"
              label="渐变至袜口颜色"
              color={tex().top_color}
              fallback={DEFAULT_TOP_COLOR}
              onToggle={() => props.dispatchMaterial({ op: "toggle_top_color" })}
              onChange={(rgb) => props.dispatchMaterial({ op: "set_top_color", rgb })}
            />
            <Text style={{ fontSize: 10.5, fontWeight: "500", color: THEME.textMuted }}>
              人台肤色
            </Text>
            <ColorSwatches
              testID="material-skin-swatch"
              options={SKIN_TONE_SWATCHES}
              activeColor={tex().skin_color}
              onSelect={(rgb) => props.dispatchMaterial({ op: "set_skin_color", rgb })}
            />
          </Card>

          <Card testID="material-optical-card" title="光学外观">
            <SwitchRow
              testID="material-denier-linked"
              label="旦数随纱线联动"
              checked={props.snapshot.denier_linked}
              onToggle={() =>
                props.dispatchMaterial({
                  op: "set_denier_linked",
                  linked: !props.snapshot.denier_linked,
                })
              }
            />
            <StepperSlider
              testID="material-manual-denier"
              label="光学等效旦数"
              min={5}
              max={180}
              step={1}
              integer
              editable
              value={tex().denier}
              formatValue={formatDenierTier}
              onCommit={(value) =>
                props.dispatchMaterial({ op: "set_manual_denier", value })
              }
            />
            <Text
              testID="material-denier-hint"
              style={{ fontSize: 10, color: THEME.textMuted }}
            >
              {props.snapshot.denier_linked
                ? "已联动 · 随组分/包覆结构实时更新成纱估算 D"
                : "手动覆盖 · 拖动纱线参数不再改写光学旦数"}
            </Text>
            <StepperSlider
              testID="material-oiliness"
              label="油光亮泽"
              min={0}
              max={1}
              step={0.02}
              editable
              value={tex().oiliness}
              formatValue={(v) => `${Math.round(v * 100)}%`}
              onCommit={(value) => props.dispatchMaterial({ op: "set_oiliness", value })}
            />
            <StepperSlider
              testID="material-sheen"
              label="微纤维丝光"
              min={0}
              max={1}
              step={0.02}
              editable
              value={tex().sheen}
              formatValue={(v) => `${Math.round(v * 100)}%`}
              onCommit={(value) => props.dispatchMaterial({ op: "set_sheen", value })}
            />
            <StepperSlider
              testID="material-stretch-power"
              label="透肤敏感度"
              min={0.2}
              max={3.0}
              step={0.05}
              editable
              value={tex().stretch_power}
              formatValue={(v) => v.toFixed(2)}
              onCommit={(value) =>
                props.dispatchMaterial({ op: "set_stretch_power", value })
              }
            />
            <StepperSlider
              testID="material-fiber-relief"
              label="纤维起伏"
              min={0}
              max={2.0}
              step={0.05}
              editable
              value={tex().fiber_relief}
              formatValue={(v) => `${v.toFixed(2)}×`}
              onCommit={(value) =>
                props.dispatchMaterial({ op: "set_fiber_relief", value })
              }
            />
            <StepperSlider
              testID="material-yarn-variation"
              label="纱线不均度"
              min={0}
              max={1}
              step={0.02}
              editable
              value={tex().yarn_variation}
              formatValue={(v) => `${Math.round(v * 100)}%`}
              onCommit={(value) =>
                props.dispatchMaterial({ op: "set_yarn_variation", value })
              }
            />
            <Text style={{ fontSize: 10, color: THEME.textMuted }}>
              写实模式下默认启用单丝方向散射与聚合物光学耦合
            </Text>
          </Card>
        </View>
      )}

      {/* Sub-tab 2: Yarn (纱线) */}
      {subtab() === "yarn" && (
        <MaterialYarnSubtab
          snapshot={props.snapshot}
          yarnCrossSection={props.yarnCrossSection}
          activeComp={activeComp()}
          onSelectComp={selectComp}
          expertMode={expertMode()}
          deferred={props.deferred}
          dispatchMaterial={props.dispatchMaterial}
        />
      )}

      {/* Sub-tab 3: Mechanics (力学) */}
      {subtab() === "mechanics" && (
        <MaterialMechanicsSubtab
          snapshot={props.snapshot}
          tensionCurve={props.tensionCurve}
          expertMode={expertMode()}
          deferred={props.deferred}
          dispatchMaterial={props.dispatchMaterial}
        />
      )}

      {/* Sub-tab 4: Render (渲染) */}
      {subtab() === "render" && (
        <MaterialRenderSubtab
          snapshot={props.snapshot}
          materialError={props.materialError}
          dispatchMaterial={props.dispatchMaterial}
          dispatchOverride={props.dispatchOverride}
          onOpenHdri={props.onOpenHdri}
        />
      )}

      {props.materialTabError && (
        <Text testID="material-tab-error" style={{ color: THEME.error, fontSize: 11 }}>
          {props.materialTabError}
        </Text>
      )}
    </View>
  );
}
