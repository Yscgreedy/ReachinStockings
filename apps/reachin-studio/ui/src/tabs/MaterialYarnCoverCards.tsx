import { Text, View } from "nsh";
import { Card, SwitchRow } from "../components/Card";
import { Segmented } from "../components/Segmented";
import { StepperSlider } from "../components/StepperSlider";
import { THEME } from "../theme";
import type {
  Covering,
  IndustrialDraftSnapshot,
  MaterialCommand,
  TwistHand,
} from "../types";

function parseField(text: string | undefined, fallback: number): number {
  if (!text) return fallback;
  const n = Number(text.trim());
  return Number.isFinite(n) ? n : fallback;
}

interface CoverSliderDef {
  testID: string;
  label: string;
  index: number;
  min: number;
  max: number;
  step: number;
  fallback: number;
  format: (v: number) => string;
}

const SCY_EXPERT: ReadonlyArray<CoverSliderDef> = [
  { testID: "yarn-scy-ref-mm", label: "参考长度 mm", index: 2, min: 2, max: 50, step: 1, fallback: 5, format: (v) => `${Math.round(v)} mm` },
  { testID: "yarn-scy-core-density", label: "芯丝密度 kg/m³", index: 3, min: 900, max: 1600, step: 10, fallback: 1200, format: (v) => `${Math.round(v)}` },
  { testID: "yarn-scy-cover-density", label: "外包密度 kg/m³", index: 4, min: 900, max: 1600, step: 10, fallback: 1140, format: (v) => `${Math.round(v)}` },
];

const DCY_EXPERT: ReadonlyArray<CoverSliderDef> = [
  { testID: "yarn-dcy-ref-mm", label: "参考长度 mm", index: 3, min: 2, max: 50, step: 1, fallback: 5, format: (v) => `${Math.round(v)} mm` },
  { testID: "yarn-dcy-core-density", label: "芯丝密度 kg/m³", index: 4, min: 900, max: 1600, step: 10, fallback: 1200, format: (v) => `${Math.round(v)}` },
  { testID: "yarn-dcy-inner-density", label: "内包密度 kg/m³", index: 5, min: 900, max: 1600, step: 10, fallback: 1140, format: (v) => `${Math.round(v)}` },
  { testID: "yarn-dcy-outer-density", label: "外包丝密度 kg/m³", index: 6, min: 900, max: 1600, step: 10, fallback: 1140, format: (v) => `${Math.round(v)}` },
];

const ACY_EXPERT: ReadonlyArray<CoverSliderDef> = [
  { testID: "yarn-acy-ref-mm", label: "参考长度 mm", index: 3, min: 2, max: 50, step: 1, fallback: 20, format: (v) => `${Math.round(v)} mm` },
  { testID: "yarn-acy-core-density", label: "芯丝密度 kg/m³", index: 4, min: 900, max: 1600, step: 10, fallback: 1200, format: (v) => `${Math.round(v)}` },
  { testID: "yarn-acy-cover-density", label: "外包密度 kg/m³", index: 5, min: 900, max: 1600, step: 10, fallback: 1140, format: (v) => `${Math.round(v)}` },
];

function CoverParamList(props: {
  kind: Covering;
  fields: readonly string[];
  defs: ReadonlyArray<CoverSliderDef>;
  dispatchMaterial: (command: MaterialCommand) => void;
}) {
  return (
    <View style={{ flexDirection: "column", gap: 6 }}>
      {props.defs.map((def) => (
        <StepperSlider
          testID={def.testID}
          label={def.label}
          min={def.min}
          max={def.max}
          step={def.step}
          editable
          value={parseField(props.fields[def.index], def.fallback)}
          formatValue={def.format}
          onCommit={(value) =>
            props.dispatchMaterial({
              op: "set_cover_param",
              kind: props.kind,
              index: def.index,
              value,
            })
          }
        />
      ))}
    </View>
  );
}

/** Covering process parameter card for SCY / DCY / ACY. */
export function YarnCoverProcessCard(props: {
  draft: IndustrialDraftSnapshot;
  dispatchMaterial: (command: MaterialCommand) => void;
}) {
  const d = () => props.draft;
  if (d().covering === "Plain") return null;

  return (
    <Card testID="yarn-cover-process-card" title="包覆工艺参数">
      {d().covering === "SCY" && (
        <View style={{ flexDirection: "column", gap: 6 }}>
          <SwitchRow
            testID="yarn-scy-enabled"
            label="模拟单包覆纱"
            checked={d().scy_enabled}
            onToggle={() =>
              props.dispatchMaterial({
                op: "set_cover_enabled",
                kind: "SCY",
                enabled: !d().scy_enabled,
              })
            }
          />
          {d().scy_enabled && (
            <View style={{ flexDirection: "column", gap: 6 }}>
              <CoverParamList
                kind="SCY"
                fields={d().winding}
                defs={[
                  { testID: "yarn-scy-draft", label: "芯丝预牵伸", index: 0, min: 1, max: 5, step: 0.1, fallback: 3.0, format: (v) => `${v.toFixed(1)}×` },
                  { testID: "yarn-scy-turns", label: "包覆圈数", index: 1, min: 200, max: 3500, step: 50, fallback: 1800, format: (v) => `${Math.round(v)}/m` },
                ]}
                dispatchMaterial={props.dispatchMaterial}
              />
              <Segmented
                testID="yarn-scy-hand"
                fullWidth
                options={[
                  { value: "S" as TwistHand, label: "S 捻", testID: "yarn-scy-hand-S" },
                  { value: "Z" as TwistHand, label: "Z 捻", testID: "yarn-scy-hand-Z" },
                ]}
                value={d().hand}
                onChange={(hand) =>
                  props.dispatchMaterial({ op: "set_cover_hand", kind: "SCY", layer: 0, hand })
                }
              />
            </View>
          )}
        </View>
      )}

      {d().covering === "DCY" && (
        <View style={{ flexDirection: "column", gap: 6 }}>
          <SwitchRow
            testID="yarn-dcy-enabled"
            label="模拟双包覆纱"
            checked={d().dcy_enabled}
            onToggle={() =>
              props.dispatchMaterial({
                op: "set_cover_enabled",
                kind: "DCY",
                enabled: !d().dcy_enabled,
              })
            }
          />
          {d().dcy_enabled && (
            <View style={{ flexDirection: "column", gap: 6 }}>
              <CoverParamList
                kind="DCY"
                fields={d().dcy_fields}
                defs={[
                  { testID: "yarn-dcy-draft", label: "芯丝预牵伸倍数", index: 0, min: 1, max: 5, step: 0.1, fallback: 3.0, format: (v) => `${v.toFixed(1)}×` },
                  { testID: "yarn-dcy-inner-turns", label: "内层圈数", index: 1, min: 200, max: 3500, step: 50, fallback: 1200, format: (v) => `${Math.round(v)}/m` },
                  { testID: "yarn-dcy-outer-turns", label: "外层圈数", index: 2, min: 200, max: 3500, step: 50, fallback: 1200, format: (v) => `${Math.round(v)}/m` },
                ]}
                dispatchMaterial={props.dispatchMaterial}
              />
              <View style={{ flexDirection: "row", gap: 8 }}>
                {([
                  [0, "内层捻向"],
                  [1, "外层捻向"],
                ] as const).map(([layer, title]) => (
                  <View style={{ flex: 1, gap: 3 }}>
                    <Text style={{ fontSize: 10.5, color: THEME.textMuted }}>{title}</Text>
                    <Segmented
                      fullWidth
                      options={[
                        { value: "S" as TwistHand, label: "S", testID: `yarn-dcy-hand-${layer}-S` },
                        { value: "Z" as TwistHand, label: "Z", testID: `yarn-dcy-hand-${layer}-Z` },
                      ]}
                      value={d().dcy_hands[layer]}
                      onChange={(hand) =>
                        props.dispatchMaterial({ op: "set_cover_hand", kind: "DCY", layer, hand })
                      }
                    />
                  </View>
                ))}
              </View>
            </View>
          )}
        </View>
      )}

      {d().covering === "ACY" && (
        <View style={{ flexDirection: "column", gap: 6 }}>
          <SwitchRow
            testID="yarn-acy-enabled"
            label="模拟空气包覆纱"
            checked={d().acy_enabled}
            onToggle={() =>
              props.dispatchMaterial({
                op: "set_cover_enabled",
                kind: "ACY",
                enabled: !d().acy_enabled,
              })
            }
          />
          {d().acy_enabled && (
            <CoverParamList
              kind="ACY"
              fields={d().acy_fields}
              defs={[
                { testID: "yarn-acy-draft", label: "芯丝预牵伸倍数", index: 0, min: 1, max: 5, step: 0.1, fallback: 2.8, format: (v) => `${v.toFixed(1)}×` },
                { testID: "yarn-acy-nips", label: "网络点", index: 1, min: 20, max: 300, step: 5, fallback: 120, format: (v) => `${Math.round(v)}/m` },
                { testID: "yarn-acy-entangle", label: "缠结系数", index: 2, min: 0.05, max: 1.0, step: 0.05, fallback: 0.6, format: (v) => v.toFixed(2) },
              ]}
              dispatchMaterial={props.dispatchMaterial}
            />
          )}
        </View>
      )}
    </Card>
  );
}

/** Expert-mode covering physical constants card (reference length & polymer densities). */
export function YarnExpertConstantsCard(props: {
  draft: IndustrialDraftSnapshot;
  dispatchMaterial: (command: MaterialCommand) => void;
}) {
  const d = () => props.draft;
  return (
    <Card testID="yarn-expert-constants-card" title="工程模式 · 包覆常数">
      {d().covering === "SCY" && d().scy_enabled && (
        <CoverParamList
          kind="SCY"
          fields={d().winding}
          defs={SCY_EXPERT}
          dispatchMaterial={props.dispatchMaterial}
        />
      )}
      {d().covering === "DCY" && d().dcy_enabled && (
        <CoverParamList
          kind="DCY"
          fields={d().dcy_fields}
          defs={DCY_EXPERT}
          dispatchMaterial={props.dispatchMaterial}
        />
      )}
      {d().covering === "ACY" && d().acy_enabled && (
        <CoverParamList
          kind="ACY"
          fields={d().acy_fields}
          defs={ACY_EXPERT}
          dispatchMaterial={props.dispatchMaterial}
        />
      )}
    </Card>
  );
}
