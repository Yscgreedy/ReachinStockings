import { Text, View } from "nsh";
import { ActionButton, Card, SwitchRow } from "../components/Card";
import { Segmented } from "../components/Segmented";
import { StepperSlider } from "../components/StepperSlider";
import { THEME } from "../theme";
import type {
  AccessoryKindSnapshot,
  AccessoryShapeParam,
  CharmShape,
  HardwareShape,
  StrapProfile,
} from "../types";

const STRAP_PROFILES: ReadonlyArray<{ value: StrapProfile; label: string; testID: string }> = [
  { value: "flat", label: "平带", testID: "acc-strap-profile-flat" },
  { value: "rolled", label: "圆绳", testID: "acc-strap-profile-rolled" },
  { value: "piped", label: "滚边", testID: "acc-strap-profile-piped" },
];

const HARDWARE_SHAPES: ReadonlyArray<{ value: HardwareShape; label: string }> = [
  { value: "o_ring", label: "O 环" },
  { value: "d_ring", label: "D 环" },
  { value: "heart_ring", label: "心形环" },
  { value: "pin_buckle", label: "针扣" },
  { value: "rivet_stud", label: "铆钉" },
];

const CHARM_SHAPES: ReadonlyArray<{ value: CharmShape; label: string }> = [
  { value: "pearl_drop", label: "珍珠" },
  { value: "heart", label: "爱心" },
  { value: "cross", label: "十字" },
  { value: "bell", label: "铃铛" },
  { value: "star", label: "五角星" },
  { value: "diamond", label: "菱钻" },
];

export function AccessoryShapeCard(props: {
  itemId: string;
  kind: AccessoryKindSnapshot;
  onChangeParam: (param: AccessoryShapeParam) => void;
}) {
  const sendShape = (param: AccessoryShapeParam) => props.onChangeParam(param);
  const shapeGestureKey = () => {
    const kind = props.kind;
    const variant = (() => {
      switch (kind.type) {
        case "leg_strap": return kind.profile;
        case "garter_belt": return [kind.strap_count, kind.track_welt, kind.include_hardware];
        case "cross_lacing": return kind.include_eyelets;
        case "bow_ribbon": return kind.double_layer;
        case "hardware": return kind.shape;
        case "chain_drape": return kind.full_wrap;
        case "lace_frill": return kind.layers;
        case "charm": return kind.shape;
      }
    })();
    return JSON.stringify([props.itemId, kind.type, variant]);
  };
  const renderBody = () => {
    // Read the current discriminant at render time; never retain the initial
    // item kind across a new selection or an applied shape mutation.
    const k = props.kind;
    switch (k.type) {
      case "leg_strap":
        return (
          <View style={{ flexDirection: "column", gap: 7 }}>
            <Segmented
              testID="acc-shape-strap-profile"
              fullWidth
              options={STRAP_PROFILES}
              value={k.profile}
              onChange={(value) =>
                sendShape({ kind: "leg_strap", field: { name: "profile", value } })
              }
            />
            <StepperSlider
              testID="acc-shape-leg-width"
              gestureKey={shapeGestureKey()}
              label="带宽"
              min={0.006}
              max={0.055}
              step={0.001}
              buttonStep={0.002}
              value={k.width}
              formatValue={(v) => `${(v * 1000).toFixed(0)}mm`}
              onCommit={(value) =>
                sendShape({ kind: "leg_strap", field: { name: "width", value } })
              }
            />
            <StepperSlider
              testID="acc-shape-leg-thickness"
              gestureKey={shapeGestureKey()}
              label="厚度"
              min={0.001}
              max={0.008}
              step={0.0002}
              buttonStep={0.0005}
              value={k.thickness}
              formatValue={(v) => `${(v * 1000).toFixed(1)}mm`}
              onCommit={(value) =>
                sendShape({ kind: "leg_strap", field: { name: "thickness", value } })
              }
            />
            <StepperSlider
              testID="acc-shape-leg-layers"
              gestureKey={shapeGestureKey()}
              label="叠戴层数"
              min={1}
              max={3}
              step={1}
              integer
              value={k.layers}
              formatValue={(v) => `${Math.round(v)} 层`}
              onCommit={(value) =>
                sendShape({ kind: "leg_strap", field: { name: "layers", value } })
              }
            />
            <StepperSlider
              testID="acc-shape-leg-squish"
              gestureKey={shapeGestureKey()}
              label="勒肉强度"
              min={0.0}
              max={1.0}
              step={0.05}
              value={k.squish}
              formatValue={(v) => `${(v * 100).toFixed(0)}%`}
              onCommit={(value) =>
                sendShape({ kind: "leg_strap", field: { name: "squish", value } })
              }
            />
          </View>
        );
      case "garter_belt":
        return (
          <View style={{ flexDirection: "column", gap: 7 }}>
            <Text style={{ fontSize: 10.5, color: THEME.textMuted }}>吊带数量</Text>
            <Segmented
              testID="acc-shape-garter-count"
              fullWidth
              options={[
                { value: 2, label: "2 条", testID: "acc-garter-straps-2" },
                { value: 4, label: "4 条", testID: "acc-garter-straps-4" },
                { value: 6, label: "6 条", testID: "acc-garter-straps-6" },
              ]}
              value={k.strap_count}
              onChange={(value) =>
                sendShape({ kind: "garter_belt", field: { name: "strap_count", value } })
              }
            />
            <StepperSlider
              testID="acc-shape-garter-waist"
              gestureKey={shapeGestureKey()}
              label="腰带高度"
              min={0.80}
              max={0.95}
              step={0.01}
              value={k.waist_s}
              formatValue={(v) => `${(v * 100).toFixed(0)}%`}
              onCommit={(value) =>
                sendShape({ kind: "garter_belt", field: { name: "waist_s", value } })
              }
            />
            <StepperSlider
              testID="acc-shape-garter-width"
              gestureKey={shapeGestureKey()}
              label="吊带宽度"
              min={0.005}
              max={0.024}
              step={0.001}
              value={k.strap_width}
              formatValue={(v) => `${(v * 1000).toFixed(0)}mm`}
              onCommit={(value) =>
                sendShape({ kind: "garter_belt", field: { name: "strap_width", value } })
              }
            />
            <SwitchRow
              testID="acc-shape-garter-track-welt"
              label="自动追踪袜口"
              checked={k.track_welt}
              onToggle={() =>
                sendShape({
                  kind: "garter_belt",
                  field: { name: "track_welt", value: !k.track_welt },
                })
              }
            />
            <SwitchRow
              testID="acc-shape-garter-hardware"
              label="包含金属调节扣与袜夹"
              checked={k.include_hardware}
              onToggle={() =>
                sendShape({
                  kind: "garter_belt",
                  field: { name: "include_hardware", value: !k.include_hardware },
                })
              }
            />
          </View>
        );
      case "cross_lacing":
        return (
          <View style={{ flexDirection: "column", gap: 7 }}>
            <StepperSlider
              testID="acc-shape-lacing-crossings"
              gestureKey={shapeGestureKey()}
              label="交叉圈数"
              min={2}
              max={10}
              step={1}
              integer
              value={k.crossings}
              formatValue={(v) => `${Math.round(v)} 组`}
              onCommit={(value) =>
                sendShape({ kind: "cross_lacing", field: { name: "crossings", value } })
              }
            />
            <StepperSlider
              testID="acc-shape-lacing-span"
              gestureKey={shapeGestureKey()}
              label="展开角度"
              min={20}
              max={120}
              step={2}
              value={k.span_deg}
              formatValue={(v) => `${v.toFixed(0)}°`}
              onCommit={(value) =>
                sendShape({ kind: "cross_lacing", field: { name: "span_deg", value } })
              }
            />
            <StepperSlider
              testID="acc-shape-lacing-width"
              gestureKey={shapeGestureKey()}
              label="丝带宽度"
              min={0.004}
              max={0.020}
              step={0.001}
              value={k.ribbon_width}
              formatValue={(v) => `${(v * 1000).toFixed(0)}mm`}
              onCommit={(value) =>
                sendShape({ kind: "cross_lacing", field: { name: "ribbon_width", value } })
              }
            />
            <SwitchRow
              testID="acc-shape-lacing-eyelets"
              label="包含金属气眼扣"
              checked={k.include_eyelets}
              onToggle={() =>
                sendShape({
                  kind: "cross_lacing",
                  field: { name: "include_eyelets", value: !k.include_eyelets },
                })
              }
            />
          </View>
        );
      case "bow_ribbon":
        return (
          <View style={{ flexDirection: "column", gap: 7 }}>
            <StepperSlider
              testID="acc-shape-bow-width"
              gestureKey={shapeGestureKey()}
              label="蝶环宽度"
              min={0.012}
              max={0.068}
              step={0.002}
              value={k.loop_width}
              formatValue={(v) => `${(v * 1000).toFixed(0)}mm`}
              onCommit={(value) =>
                sendShape({ kind: "bow_ribbon", field: { name: "loop_width", value } })
              }
            />
            <StepperSlider
              testID="acc-shape-bow-puff"
              gestureKey={shapeGestureKey()}
              label="饱满度"
              min={0.005}
              max={0.028}
              step={0.001}
              value={k.loop_puff}
              formatValue={(v) => `${(v * 1000).toFixed(0)}mm`}
              onCommit={(value) =>
                sendShape({ kind: "bow_ribbon", field: { name: "loop_puff", value } })
              }
            />
            <StepperSlider
              testID="acc-shape-bow-tail"
              gestureKey={shapeGestureKey()}
              label="飘带长度"
              min={0.0}
              max={0.12}
              step={0.004}
              value={k.tail_length}
              formatValue={(v) => `${(v * 1000).toFixed(0)}mm`}
              onCommit={(value) =>
                sendShape({ kind: "bow_ribbon", field: { name: "tail_length", value } })
              }
            />
            <SwitchRow
              testID="acc-shape-bow-double"
              label="双层蝶环"
              checked={k.double_layer}
              onToggle={() =>
                sendShape({
                  kind: "bow_ribbon",
                  field: { name: "double_layer", value: !k.double_layer },
                })
              }
            />
          </View>
        );
      case "hardware":
        return (
          <View style={{ flexDirection: "column", gap: 7 }}>
            <View style={{ flexDirection: "row", flexWrap: "wrap", gap: 4 }}>
              {HARDWARE_SHAPES.map((sh) => (
                <ActionButton
                  testID={`acc-hw-shape-${sh.value}`}
                  label={sh.label}
                  compact
                  active={k.shape === sh.value}
                  onPress={() =>
                    sendShape({ kind: "hardware", field: { name: "shape", value: sh.value } })
                  }
                />
              ))}
            </View>
            <StepperSlider
              testID="acc-shape-hw-radius"
              gestureKey={shapeGestureKey()}
              label="尺寸半径"
              min={0.006}
              max={0.038}
              step={0.001}
              value={k.radius}
              formatValue={(v) => `${(v * 1000).toFixed(0)}mm`}
              onCommit={(value) =>
                sendShape({ kind: "hardware", field: { name: "radius", value } })
              }
            />
            <StepperSlider
              testID="acc-shape-hw-tube"
              gestureKey={shapeGestureKey()}
              label="线材粗细"
              min={0.001}
              max={0.006}
              step={0.0002}
              buttonStep={0.0005}
              value={k.tube_radius}
              formatValue={(v) => `${(v * 1000).toFixed(1)}mm`}
              onCommit={(value) =>
                sendShape({ kind: "hardware", field: { name: "tube_radius", value } })
              }
            />
            <StepperSlider
              testID="acc-shape-hw-tilt"
              gestureKey={shapeGestureKey()}
              label="旋转倾角"
              min={-90}
              max={90}
              step={5}
              value={k.tilt_deg}
              formatValue={(v) => `${v.toFixed(0)}°`}
              onCommit={(value) =>
                sendShape({ kind: "hardware", field: { name: "tilt_deg", value } })
              }
            />
          </View>
        );
      case "chain_drape":
        return (
          <View style={{ flexDirection: "column", gap: 7 }}>
            <SwitchRow
              testID="acc-shape-chain-wrap"
              label="环绕整周（脚链/腿链）"
              checked={k.full_wrap}
              onToggle={() =>
                sendShape({
                  kind: "chain_drape",
                  field: { name: "full_wrap", value: !k.full_wrap },
                })
              }
            />
            <StepperSlider
              testID="acc-shape-chain-sag"
              gestureKey={shapeGestureKey()}
              label="下垂弧度"
              min={0.0}
              max={0.10}
              step={0.004}
              value={k.sag}
              formatValue={(v) => `${(v * 1000).toFixed(0)}mm`}
              onCommit={(value) =>
                sendShape({ kind: "chain_drape", field: { name: "sag", value } })
              }
            />
            <StepperSlider
              testID="acc-shape-chain-links"
              gestureKey={shapeGestureKey()}
              label="链节数量"
              min={8}
              max={48}
              step={2}
              integer
              value={k.link_count}
              formatValue={(v) => `${Math.round(v)} 节`}
              onCommit={(value) =>
                sendShape({ kind: "chain_drape", field: { name: "link_count", value } })
              }
            />
            <StepperSlider
              testID="acc-shape-chain-thickness"
              gestureKey={shapeGestureKey()}
              label="链条粗细"
              min={0.001}
              max={0.004}
              step={0.0002}
              buttonStep={0.0005}
              value={k.thickness}
              formatValue={(v) => `${(v * 1000).toFixed(1)}mm`}
              onCommit={(value) =>
                sendShape({ kind: "chain_drape", field: { name: "thickness", value } })
              }
            />
          </View>
        );
      case "lace_frill":
        return (
          <View style={{ flexDirection: "column", gap: 7 }}>
            <StepperSlider
              testID="acc-shape-frill-width"
              gestureKey={shapeGestureKey()}
              label="花边宽度"
              min={0.015}
              max={0.085}
              step={0.002}
              value={k.width}
              formatValue={(v) => `${(v * 1000).toFixed(0)}mm`}
              onCommit={(value) =>
                sendShape({ kind: "lace_frill", field: { name: "width", value } })
              }
            />
            <StepperSlider
              testID="acc-shape-frill-pleats"
              gestureKey={shapeGestureKey()}
              label="褶皱波数"
              min={8}
              max={36}
              step={2}
              integer
              value={k.pleats}
              formatValue={(v) => `${Math.round(v)} 褶`}
              onCommit={(value) =>
                sendShape({ kind: "lace_frill", field: { name: "pleats", value } })
              }
            />
            <StepperSlider
              testID="acc-shape-frill-flare"
              gestureKey={shapeGestureKey()}
              label="外翻张角"
              min={0}
              max={60}
              step={2}
              value={k.flare_deg}
              formatValue={(v) => `${v.toFixed(0)}°`}
              onCommit={(value) =>
                sendShape({ kind: "lace_frill", field: { name: "flare_deg", value } })
              }
            />
            <StepperSlider
              testID="acc-shape-frill-layers"
              gestureKey={shapeGestureKey()}
              label="层数"
              min={1}
              max={2}
              step={1}
              integer
              value={k.layers}
              formatValue={(v) => `${Math.round(v)} 层`}
              onCommit={(value) =>
                sendShape({ kind: "lace_frill", field: { name: "layers", value } })
              }
            />
          </View>
        );
      case "charm":
        return (
          <View style={{ flexDirection: "column", gap: 7 }}>
            <View style={{ flexDirection: "row", flexWrap: "wrap", gap: 4 }}>
              {CHARM_SHAPES.map((ch) => (
                <ActionButton
                  testID={`acc-charm-shape-${ch.value}`}
                  label={ch.label}
                  compact
                  active={k.shape === ch.value}
                  onPress={() =>
                    sendShape({ kind: "charm", field: { name: "shape", value: ch.value } })
                  }
                />
              ))}
            </View>
            <StepperSlider
              testID="acc-shape-charm-size"
              gestureKey={shapeGestureKey()}
              label="挂坠尺寸"
              min={0.005}
              max={0.028}
              step={0.001}
              value={k.size}
              formatValue={(v) => `${(v * 1000).toFixed(0)}mm`}
              onCommit={(value) =>
                sendShape({ kind: "charm", field: { name: "size", value } })
              }
            />
            <StepperSlider
              testID="acc-shape-charm-drop"
              gestureKey={shapeGestureKey()}
              label="垂挂长度"
              min={0.005}
              max={0.055}
              step={0.002}
              value={k.drop_length}
              formatValue={(v) => `${(v * 1000).toFixed(0)}mm`}
              onCommit={(value) =>
                sendShape({ kind: "charm", field: { name: "drop_length", value } })
              }
            />
          </View>
        );
    }
  };

  return (
    <Card testID="acc-shape-card" title="形态参数">
      {renderBody()}
    </Card>
  );
}
