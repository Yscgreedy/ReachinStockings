import { Text, View } from "nsh";
import { ActionButton, Card } from "../components/Card";
import {
  type ColorSwatchOption,
  ColorSwatches,
  linearToHex,
} from "../components/ColorSwatches";
import { Segmented } from "../components/Segmented";
import { StepperSlider } from "../components/StepperSlider";
import { THEME } from "../theme";
import type {
  AccessoryCommand,
  AccessoryItemSnapshot,
  AccessoryMaterialPreset,
  AccessoryUiMeta,
  AnchorMode,
  ParentSocket,
  SymmetryMode,
} from "../types";
import { AccessoryShapeCard } from "./AccessoryShapeCard";

const ANCHOR_OPTIONS: ReadonlyArray<{ value: AnchorMode; label: string; testID: string }> = [
  { value: "track_welt", label: "追踪袜口", testID: "acc-anchor-mode-track_welt" },
  { value: "surface", label: "自由位置", testID: "acc-anchor-mode-surface" },
  { value: "attach_to", label: "挂载父级", testID: "acc-anchor-mode-attach_to" },
];

const SYMMETRY_OPTIONS: ReadonlyArray<{ value: SymmetryMode; label: string; testID: string }> = [
  { value: "both_mirrored", label: "双腿", testID: "acc-sym-both_mirrored" },
  { value: "left_only", label: "左腿", testID: "acc-sym-left_only" },
  { value: "right_only", label: "右腿", testID: "acc-sym-right_only" },
  { value: "waist_global", label: "腰部", testID: "acc-sym-waist_global" },
];

const SOCKET_OPTIONS: ReadonlyArray<{ value: ParentSocket; label: string }> = [
  { value: "front", label: "前中" },
  { value: "outer", label: "外侧" },
  { value: "inner", label: "内侧" },
  { value: "back", label: "后缝" },
  { value: "bottom", label: "底部" },
  { value: "clip_front", label: "前袜夹" },
  { value: "clip_back", label: "后袜夹" },
];

const MAT_PRESETS: ReadonlyArray<{ value: AccessoryMaterialPreset; label: string }> = [
  { value: "silk_satin", label: "丝缎" },
  { value: "velvet", label: "丝绒" },
  { value: "matte_leather", label: "哑光皮" },
  { value: "patent_leather", label: "漆皮" },
  { value: "lace_ribbon", label: "蕾丝" },
  { value: "gold", label: "鎏金" },
  { value: "silver", label: "亮银" },
  { value: "rose_gold", label: "玫瑰金" },
  { value: "gunmetal", label: "枪灰" },
  { value: "pearl_gem", label: "珍珠" },
];

const ACC_COLORS: ReadonlyArray<ColorSwatchOption> = [
  { id: "black", label: "黑", linear: [0.05, 0.045, 0.055], hex: linearToHex([0.05, 0.045, 0.055]) },
  { id: "white", label: "白", linear: [0.89, 0.87, 0.90], hex: linearToHex([0.89, 0.87, 0.90]) },
  { id: "burgundy", label: "酒红", linear: [0.24, 0.045, 0.075], hex: linearToHex([0.24, 0.045, 0.075]) },
  { id: "sakura", label: "樱粉", linear: [0.82, 0.50, 0.56], hex: linearToHex([0.82, 0.50, 0.56]) },
  { id: "gold", label: "鎏金", linear: [0.94, 0.72, 0.34], hex: linearToHex([0.94, 0.72, 0.34]) },
  { id: "silver", label: "亮银", linear: [0.88, 0.89, 0.92], hex: linearToHex([0.88, 0.89, 0.92]) },
  { id: "rose_gold", label: "玫瑰金", linear: [0.92, 0.62, 0.52], hex: linearToHex([0.92, 0.62, 0.52]) },
];

function anchorSConfig(anchor: AccessoryItemSnapshot["anchor"]) {
  if (anchor.mode === "surface") {
    return { value: anchor.s, min: 0.03, max: 0.96 };
  }
  if (anchor.mode === "track_welt") {
    return { value: anchor.offset_s, min: -0.35, max: 0.25 };
  }
  return { value: anchor.offset_s, min: -0.25, max: 0.25 };
}

function anchorTheta(anchor: AccessoryItemSnapshot["anchor"]): number {
  return anchor.mode === "attach_to" ? anchor.offset_theta_deg : anchor.theta_deg;
}

export function AccessoryInspector(props: {
  item: AccessoryItemSnapshot;
  meta: AccessoryUiMeta | undefined;
  allItems: ReadonlyArray<AccessoryItemSnapshot>;
  matSlotHardware: boolean;
  onChangeMatSlot: (hardware: boolean) => void;
  dispatchAccessories: (command: AccessoryCommand) => void;
}) {
  const isCompound = () => props.meta?.is_compound ?? false;
  const useHardware = () => props.matSlotHardware && isCompound();
  const activeMaterial = () =>
    useHardware() && props.meta
      ? props.meta.effective_hardware_material
      : props.item.material;

  // The same scalar/range may describe a different selected accessory,
  // anchor coordinate frame, parent/socket or material slot. Keep that
  // identity in every pointer/editor token; late releases cannot adopt it.
  const anchorGestureKey = () => {
    const anchor = props.item.anchor;
    return JSON.stringify([props.item.id, anchor.mode,
      anchor.mode === "attach_to" ? anchor.parent_id : null,
      anchor.mode === "attach_to" ? anchor.socket : null,
      props.item.symmetry]);
  };
  const materialGestureKey = () => JSON.stringify([
    props.item.id, props.item.kind.type, useHardware(), activeMaterial().preset,
  ]);
  const sCfg = () => anchorSConfig(props.item.anchor);
  const candidateParents = () =>
    props.allItems.filter((candidate) => candidate.id !== props.item.id);

  return (
    <View testID="acc-inspector" style={{ flexDirection: "column", gap: 10 }}>
      {/* Anchor & Symmetry Card */}
      <Card testID="acc-anchor-card" title={`定位与对称 · ${props.item.name}`}>
        <Segmented
          testID="acc-anchor-mode"
          fullWidth
          options={ANCHOR_OPTIONS}
          value={props.item.anchor.mode}
          onChange={(mode) =>
            props.dispatchAccessories({
              op: "set_anchor_mode",
              id: props.item.id,
              mode,
            })
          }
        />

        {props.item.anchor.mode === "attach_to" && (
          <View style={{ flexDirection: "column", gap: 5 }}>
            <Text style={{ fontSize: 10.5, color: THEME.textMuted }}>选择父级配饰</Text>
            <View style={{ flexDirection: "row", flexWrap: "wrap", gap: 4 }}>
              {candidateParents().map((cand) => (
                <ActionButton
                  testID={`acc-parent-${cand.id}`}
                  label={cand.name}
                  compact
                  active={
                    props.item.anchor.mode === "attach_to" &&
                    props.item.anchor.parent_id === cand.id
                  }
                  onPress={() =>
                    props.dispatchAccessories({
                      op: "set_anchor_parent",
                      id: props.item.id,
                      parent_id: cand.id,
                    })
                  }
                />
              ))}
            </View>
            <Text style={{ fontSize: 10.5, color: THEME.textMuted }}>父级挂点</Text>
            <View style={{ flexDirection: "row", flexWrap: "wrap", gap: 4 }}>
              {SOCKET_OPTIONS.map((sock) => (
                <ActionButton
                  testID={`acc-socket-${sock.value}`}
                  label={sock.label}
                  compact
                  active={
                    props.item.anchor.mode === "attach_to" &&
                    props.item.anchor.socket === sock.value
                  }
                  onPress={() =>
                    props.dispatchAccessories({
                      op: "set_anchor_socket",
                      id: props.item.id,
                      socket: sock.value,
                    })
                  }
                />
              ))}
            </View>
          </View>
        )}

        <StepperSlider
          testID="acc-anchor-s"
          gestureKey={anchorGestureKey()}
          editable
          label="高度 / 偏移 (s)"
          min={sCfg().min}
          max={sCfg().max}
          step={0.01}
          buttonStep={0.02}
          value={sCfg().value}
          formatValue={(v) => `${v >= 0 ? "+" : ""}${v.toFixed(2)}`}
          onCommit={(value) =>
            props.dispatchAccessories({
              op: "set_anchor_s",
              id: props.item.id,
              value,
            })
          }
        />

        <StepperSlider
          testID="acc-anchor-theta"
          gestureKey={anchorGestureKey()}
          editable
          label="环绕角度 (θ)"
          min={-180}
          max={180}
          step={5}
          value={anchorTheta(props.item.anchor)}
          formatValue={(v) => `${v.toFixed(0)}°`}
          onCommit={(value) =>
            props.dispatchAccessories({
              op: "set_anchor_theta",
              id: props.item.id,
              value,
            })
          }
        />

        <StepperSlider
          testID="acc-anchor-normal"
          gestureKey={anchorGestureKey()}
          editable
          label="贴合微距"
          min={-0.004}
          max={0.020}
          step={0.0005}
          buttonStep={0.001}
          value={props.item.anchor.normal_offset}
          formatValue={(v) => `${(v * 1000).toFixed(1)}mm`}
          onCommit={(value) =>
            props.dispatchAccessories({
              op: "set_anchor_normal_offset",
              id: props.item.id,
              value,
            })
          }
        />

        <Text style={{ fontSize: 10.5, color: THEME.textMuted }}>对称模式</Text>
        <Segmented
          testID="acc-symmetry"
          fullWidth
          options={SYMMETRY_OPTIONS}
          value={props.item.symmetry}
          onChange={(symmetry) =>
            props.dispatchAccessories({
              op: "set_symmetry",
              id: props.item.id,
              symmetry,
            })
          }
        />
      </Card>

      {/* Shape Parameters Card */}
      <AccessoryShapeCard
        itemId={props.item.id}
        kind={props.item.kind}
        onChangeParam={(param) =>
          props.dispatchAccessories({
            op: "set_shape_param",
            id: props.item.id,
            param,
          })
        }
      />

      {/* OpenPBR Material Card */}
      <Card testID="acc-material-card" title="独立 OpenPBR 材质">
        {isCompound() && (
          <Segmented
            testID="acc-mat-slot"
            fullWidth
            options={[
              { value: "primary", label: "主体材质", testID: "acc-mat-slot-primary" },
              { value: "hardware", label: "五金辅材", testID: "acc-mat-slot-hardware" },
            ]}
            value={useHardware() ? "hardware" : "primary"}
            onChange={(slot) => props.onChangeMatSlot(slot === "hardware")}
          />
        )}

        <View style={{ flexDirection: "row", flexWrap: "wrap", gap: 4 }}>
          {MAT_PRESETS.map((mp) => (
            <ActionButton
              testID={`acc-mat-preset-${mp.value}`}
              label={mp.label}
              compact
              active={activeMaterial().preset === mp.value}
              onPress={() =>
                props.dispatchAccessories({
                  op: "apply_material_preset",
                  id: props.item.id,
                  hardware: useHardware(),
                  preset: mp.value,
                })
              }
            />
          ))}
        </View>

        <ColorSwatches
          testID="acc-mat-color"
          options={ACC_COLORS}
          activeColor={activeMaterial().base_color}
          onSelect={(rgb) =>
            props.dispatchAccessories({
              op: "set_material_color",
              id: props.item.id,
              hardware: useHardware(),
              rgb,
            })
          }
        />

        <StepperSlider
          testID="acc-mat-metalness"
          gestureKey={materialGestureKey()}
          editable
          label="金属度"
          min={0.0}
          max={1.0}
          step={0.02}
          buttonStep={0.05}
          value={activeMaterial().metalness}
          formatValue={(v) => `${(v * 100).toFixed(0)}%`}
          onCommit={(value) =>
            props.dispatchAccessories({
              op: "set_material_scalar",
              id: props.item.id,
              hardware: useHardware(),
              field: "metalness",
              value,
            })
          }
        />

        <StepperSlider
          testID="acc-mat-roughness"
          gestureKey={materialGestureKey()}
          editable
          label="粗糙度"
          min={0.04}
          max={1.0}
          step={0.02}
          buttonStep={0.05}
          value={activeMaterial().roughness}
          formatValue={(v) => v.toFixed(2)}
          onCommit={(value) =>
            props.dispatchAccessories({
              op: "set_material_scalar",
              id: props.item.id,
              hardware: useHardware(),
              field: "roughness",
              value,
            })
          }
        />

        <StepperSlider
          testID="acc-mat-coat"
          gestureKey={materialGestureKey()}
          editable
          label="清漆光泽"
          min={0.0}
          max={1.0}
          step={0.02}
          buttonStep={0.05}
          value={activeMaterial().coat_weight}
          formatValue={(v) => `${(v * 100).toFixed(0)}%`}
          onCommit={(value) =>
            props.dispatchAccessories({
              op: "set_material_scalar",
              id: props.item.id,
              hardware: useHardware(),
              field: "coat_weight",
              value,
            })
          }
        />

        <StepperSlider
          testID="acc-mat-fuzz"
          gestureKey={materialGestureKey()}
          editable
          label="丝绒柔光"
          min={0.0}
          max={1.0}
          step={0.02}
          buttonStep={0.05}
          value={activeMaterial().fuzz_weight}
          formatValue={(v) => `${(v * 100).toFixed(0)}%`}
          onCommit={(value) =>
            props.dispatchAccessories({
              op: "set_material_scalar",
              id: props.item.id,
              hardware: useHardware(),
              field: "fuzz_weight",
              value,
            })
          }
        />

        <View
          style={{
            paddingHorizontal: 7,
            paddingVertical: 4,
            borderRadius: 5,
            backgroundColor: THEME.bgHover,
          }}
        >
          <Text style={{ fontSize: 9.5, color: THEME.textMuted }}>
            改色 / 改光泽不改变配饰形态参数
          </Text>
        </View>
      </Card>
    </View>
  );
}
