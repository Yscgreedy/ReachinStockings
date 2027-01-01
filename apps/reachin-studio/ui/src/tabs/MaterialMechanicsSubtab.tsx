import { Text, View } from "nsh";
import { TensionCurveCanvas } from "../components/CanvasChart";
import { ActionButton, Card, SwitchRow } from "../components/Card";
import { Segmented } from "../components/Segmented";
import { StepperSlider } from "../components/StepperSlider";
import { THEME } from "../theme";
import type {
  DynamicRegion,
  MaterialCommand,
  DeferredDraftControls,
  StudioSnapshot,
  TensionCurveData,
} from "../types";

function parseField(text: string | undefined, fallback: number): number {
  const trimmed = text?.trim();
  if (!trimmed) return fallback;
  const n = Number(trimmed);
  return Number.isFinite(n) ? n : fallback;
}

const REGION_OPTIONS: ReadonlyArray<{ value: DynamicRegion; label: string }> = [
  { value: "knee", label: "膝部" },
  { value: "ankle", label: "脚踝" },
];

const TENSION_PARAMS: ReadonlyArray<{
  index: number;
  label: string;
  min: number;
  max: number;
  step: number;
  format: (v: number) => string;
}> = [
  { index: 0, label: "环向刚度", min: 0.1, max: 5.0, step: 0.05, format: (v) => `${v.toFixed(2)}×` },
  { index: 1, label: "轴向刚度", min: 0.1, max: 5.0, step: 0.05, format: (v) => `${v.toFixed(2)}×` },
  { index: 2, label: "环向峰值", min: 1.0, max: 3.0, step: 0.05, format: (v) => `${v.toFixed(2)}×` },
  { index: 3, label: "轴向峰值", min: 1.0, max: 3.0, step: 0.05, format: (v) => `${v.toFixed(2)}×` },
  { index: 4, label: "耦合 N/m", min: 0.0, max: 50.0, step: 0.5, format: (v) => v.toFixed(1) },
  { index: 5, label: "半响应张力", min: 1.0, max: 120.0, step: 1.0, format: (v) => `${Math.round(v)}` },
  { index: 6, label: "剪切 N/m", min: 0.0, max: 50.0, step: 0.5, format: (v) => v.toFixed(1) },
  { index: 7, label: "泊松比", min: 0.0, max: 0.95, step: 0.01, format: (v) => v.toFixed(2) },
];

export function MaterialMechanicsSubtab(props: {
  snapshot: StudioSnapshot;
  tensionCurve: TensionCurveData;
  expertMode: boolean;
  dispatchMaterial: (command: MaterialCommand) => boolean;
  deferred: DeferredDraftControls;
}) {
  const draft = () => props.snapshot.industrial_draft;
  const meta = () => props.snapshot.industrial_ui;
  const staticContactOn = () => draft().profile?.contact === true;

  return (
    <View testID="material-mechanics-subtab" style={{ flexDirection: "column", gap: 9 }}>
      <TensionCurveCanvas data={props.tensionCurve} />

      <Card testID="mech-contact-card" title="静态接触与动态仿真 (VBD)">
        <SwitchRow
          testID="mech-static-contact"
          label="静态接触求解"
          checked={staticContactOn()}
          onToggle={() => props.dispatchMaterial({ op: "toggle_static_contact" })}
        />
        <SwitchRow
          testID="mech-dynamics-enabled"
          label="局部动态仿真 (VBD)"
          checked={draft().dynamics.enabled}
          onToggle={() =>
            props.dispatchMaterial({
              op: "set_dynamics_enabled",
              enabled: !draft().dynamics.enabled,
            })
          }
        />

        {draft().dynamics.enabled && (
          <View style={{ flexDirection: "column", gap: 6 }}>
            <Segmented
              testID="mech-region-segmented"
              fullWidth
              options={REGION_OPTIONS.map((r) => ({
                value: r.value,
                label: r.label,
                testID: `mech-region-${r.value}`,
              }))}
              value={draft().dynamics.region}
              onChange={(region) =>
                props.dispatchMaterial({ op: "set_dynamics_region", region })
              }
            />

            <StepperSlider
              testID="mech-friction"
              label="摩擦 μ"
              min={0}
              max={meta().dynamics_maxima[0]}
              step={0.05}
              editable
              value={parseField(draft().dynamics_fields[0], meta().dynamics_defaults[0])}
              formatValue={(v) => v.toFixed(2)}
              onCommit={(value) =>
                props.dispatchMaterial({ op: "set_dynamics_param", index: 0, value })
              }
            />
            <StepperSlider
              testID="mech-bending"
              label="弯曲刚度"
              min={0}
              max={meta().dynamics_maxima[1]}
              step={0.0001}
              editable
              value={parseField(draft().dynamics_fields[1], meta().dynamics_defaults[1])}
              formatValue={(v) => v.toFixed(4)}
              onCommit={(value) =>
                props.dispatchMaterial({ op: "set_dynamics_param", index: 1, value })
              }
            />
            <StepperSlider
              testID="mech-damping"
              label="数值阻尼"
              min={0}
              max={meta().dynamics_maxima[2]}
              step={0.01}
              editable
              value={parseField(draft().dynamics_fields[2], meta().dynamics_defaults[2])}
              formatValue={(v) => v.toFixed(2)}
              onCommit={(value) =>
                props.dispatchMaterial({ op: "set_dynamics_param", index: 2, value })
              }
            />
            <SwitchRow
              testID="mech-hysteresis"
              label="材料迟滞"
              checked={draft().dynamics.hysteresis}
              onToggle={() =>
                props.dispatchMaterial({
                  op: "set_dynamics_hysteresis",
                  enabled: !draft().dynamics.hysteresis,
                })
              }
            />

            <View style={{ flexDirection: "row", gap: 6 }}>
              <ActionButton
                testID="mech-play"
                label="播放序列"
                active
                onPress={() =>
                  props.dispatchMaterial({ op: "play_dynamic_sequence" })
                }
              />
              <ActionButton
                testID="mech-pause"
                label="暂停 / 继续"
                onPress={() =>
                  props.dispatchMaterial({ op: "toggle_dynamic_pause" })
                }
              />
              <ActionButton
                testID="mech-reset"
                label="重置"
                onPress={() =>
                  props.dispatchMaterial({ op: "reset_dynamic_simulation" })
                }
              />
            </View>
            <Text style={{ fontSize: 10.5, color: THEME.textMuted }}>
              仅实时局部预览 · 关闭可恢复静态预览与导出
            </Text>
          </View>
        )}
      </Card>

      {props.expertMode ? (
        <Card testID="mech-tension-card" title="工程模式 · 张力本构 8 参">
          <Text style={{ fontSize: 10.5, color: THEME.textMuted }}>
            拖动更新曲线读数，松手后自动重算接触网格
          </Text>
          {TENSION_PARAMS.map((param) => (
            <StepperSlider
              testID={`mech-tension-${param.index}`}
              label={param.label}
              min={param.min}
              max={param.max}
              step={param.step}
              editable
              value={parseField(draft().response[param.index], meta().tension_defaults[param.index])}
              formatValue={param.format}
              onStage={(value, begin) =>
                props.deferred.stage(`tension-${param.index}`, {
                  op: "stage_tension_param",
                  index: param.index,
                  value,
                }, begin)
              }
              onStageCommit={() => props.deferred.commit(`tension-${param.index}`)}
              onStageCancel={() => props.deferred.cancel(`tension-${param.index}`)}
            />
          ))}
        </Card>
      ) : (
        <Text
          testID="mech-expert-hint"
          style={{ fontSize: 10.5, color: THEME.textMuted }}
        >
          提示：切换右上角「工程」可展开完整 8 项张力本构参数
        </Text>
      )}
    </View>
  );
}
