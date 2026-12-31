import { Text, View } from "nsh";
import { Button } from "nsh/base";
import type { MaterialOverrideCommand, MaterialOverrideField, OpenPbrSnapshot, RecipeSnapshot } from "./types";

type Slot =
  | "coat_weight_override" | "coat_roughness_override"
  | "specular_roughness_override" | "specular_weight_override"
  | "anisotropy_override" | "axis_rotation_override"
  | "micro_normal_override" | "roughness_variation_override";

const FIELDS: ReadonlyArray<{
  field: MaterialOverrideField;
  slot: Slot;
  effective: keyof Pick<OpenPbrSnapshot,
    "coat_weight" | "coat_roughness" | "specular_roughness" | "specular_weight" |
    "specular_roughness_anisotropy" | "axis_rotation_half_turns" |
    "micro_normal_gain" | "roughness_variation">;
  label: string;
}> = [
  { field: "CoatWeight", slot: "coat_weight_override", effective: "coat_weight", label: "基础涂层权重" },
  { field: "CoatRoughness", slot: "coat_roughness_override", effective: "coat_roughness", label: "涂层粗糙度" },
  { field: "SpecularRoughness", slot: "specular_roughness_override", effective: "specular_roughness", label: "主高光粗糙度" },
  { field: "SpecularWeight", slot: "specular_weight_override", effective: "specular_weight", label: "主镜面反射权重" },
  { field: "Anisotropy", slot: "anisotropy_override", effective: "specular_roughness_anisotropy", label: "各向异性" },
  { field: "AxisRotation", slot: "axis_rotation_override", effective: "axis_rotation_half_turns", label: "纤维轴旋转（半转）" },
  { field: "MicroNormal", slot: "micro_normal_override", effective: "micro_normal_gain", label: "微法线强度" },
  { field: "RoughnessVariation", slot: "roughness_variation_override", effective: "roughness_variation", label: "粗糙度变化" },
];

function MaterialButton(props: { id: string; label: string; active?: boolean; onPress: () => void }) {
  return (
    <Button testID={props.id} selected={props.active ?? false} onPress={props.onPress}
      style={{ paddingHorizontal: 8, paddingVertical: 5, borderRadius: 6,
        backgroundColor: props.active ? "#7c6cf0" : "#191c24" }}>
      <Text style={{ fontSize: 11, color: "#f0f2f8" }}>{props.label}</Text>
    </Button>
  );
}

function MaterialRow(props: {
  entry: (typeof FIELDS)[number];
  textile: RecipeSnapshot["textile"];
  effective: OpenPbrSnapshot;
  dispatch: (command: MaterialOverrideCommand) => void;
}) {
  const field = props.entry.field;
  const raw = () => props.textile[props.entry.slot];
  const enabled = () => typeof raw() === "number";
  const authored = () => raw() ?? props.effective[props.entry.effective];
  const adjust = (delta: number) => {
    const value = raw();
    if (typeof value === "number") {
      props.dispatch({ op: "set", field, value: Math.max(0, Math.min(1, value + delta)) });
    }
  };
  return (
    <View style={{ gap: 4, paddingVertical: 4 }}>
      <View style={{ flexDirection: "row", alignItems: "center", justifyContent: "space-between" }}>
        <Text style={{ color: "#f0f2f8", fontSize: 12 }}>{props.entry.label}</Text>
        <MaterialButton id={`material-${field}-toggle`} label={enabled() ? "恢复自动" : "独立覆写"}
          active={enabled()} onPress={() => props.dispatch({ op: "toggle", field })} />
      </View>
      <Text testID={`material-${field}-value`} style={{ color: "#b6bdcc", fontSize: 11 }}>
        {`${enabled() ? "覆写" : "自动"} ${authored().toFixed(3)} · 生效 ${props.effective[props.entry.effective].toFixed(3)}`}
      </Text>
      {enabled() && (
        <View style={{ flexDirection: "row", gap: 6 }}>
          <MaterialButton id={`material-${field}-minus`} label="−0.05" onPress={() => adjust(-0.05)} />
          <MaterialButton id={`material-${field}-plus`} label="+0.05" onPress={() => adjust(0.05)} />
        </View>
      )}
    </View>
  );
}

export function MaterialPanel(props: {
  textile: RecipeSnapshot["textile"];
  effective: OpenPbrSnapshot;
  error: string | null;
  dispatch: (command: MaterialOverrideCommand) => void;
}) {
  return (
    <View testID="material-panel" style={{ padding: 12, gap: 8, borderRadius: 10, backgroundColor: "#20242f" }}>
      <Text style={{ color: "#f0f2f8", fontWeight: "600", fontSize: 13 }}>OpenPBR 基础材质覆写</Text>
      <Text style={{ color: "#b6bdcc", fontSize: 11 }}>
        { "自动值由原生控制器推导；独立值保留织物局部调制。纤维轴的 0 与 1 等价。" }
      </Text>
      {FIELDS.map((entry) => (
        <MaterialRow entry={entry} textile={props.textile} effective={props.effective} dispatch={props.dispatch} />
      ))}
      {props.error && <Text testID="material-error" style={{ color: "#f1ac83", fontSize: 11 }}>{props.error}</Text>}
    </View>
  );
}
