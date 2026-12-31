import { cleanup, effect, signal, Text, View } from "nsh";
import { Button, Input, Slider } from "nsh/base";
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

// Display the shortest rounded decimal that round-trips to the native f32.
// Scientific decimal notation is allowed so even very small finite values remain editable.
function nativeDecimal(value: number): string {
  for (let digits = 1; digits <= 9; digits++) {
    const candidate = Number(value.toPrecision(digits));
    if (Math.fround(candidate) === Math.fround(value)) return String(candidate);
  }
  return String(value);
}

// Pointer events may continue after an external snapshot changes the value.
// Once invalidated, that gesture cannot reacquire a base until its release.
export function createMaterialSliderGesture() {
  let base: number | null = null;
  let cancelled = false;
  const invalidate = () => {
    if (base !== null) {
      cancelled = true;
      base = null;
    }
  };
  return {
    invalidate,
    change(current: number): boolean {
      if (cancelled) return false;
      if (base !== null && base !== current) {
        invalidate();
        return false;
      }
      if (base === null) base = current;
      return true;
    },
    release(current: number): boolean {
      const accepted = !cancelled && base !== null && base === current;
      base = null;
      cancelled = false;
      return accepted;
    },
  };
}

function MaterialValueEditor(props: {
  field: MaterialOverrideField;
  value: number;
  dispatch: (command: MaterialOverrideCommand) => void;
}) {
  const field = props.field;
  const draft = signal(nativeDecimal(props.value));
  const preview = signal(props.value);
  const error = signal<string | null>(null);
  let lastNative = props.value;
  const gesture = createMaterialSliderGesture();
  let disposed = false;
  cleanup(() => {
    disposed = true;
    gesture.invalidate();
  });
  const reset = (value: number) => {
    draft.set(nativeDecimal(value));
    preview.set(value);
    error.set(null);
  };

  // Ignore stats-only refreshes; a genuinely new authored value invalidates
  // the local draft/gesture. Disabling the slot unmounts this editor entirely.
  effect(() => {
    const value = props.value;
    if (value !== lastNative) {
      lastNative = value;
      gesture.invalidate();
      reset(value);
    }
  });

  const commit = (value: number) => {
    if (disposed) return;
    gesture.invalidate();
    if (Math.fround(value) !== Math.fround(props.value)) {
      props.dispatch({ op: "set", field, value });
    }
    // The synchronous bridge is authoritative, including f32 rounding.
    // The effect handles a later prop refresh without retaining stale drafts.
    reset(props.value);
  };
  const apply = (text: string) => {
    if (disposed) return;
    const raw = text.trim();
    // Never let coercion (empty string, hex, NaN, Infinity) or a slider
    // clamp turn an invalid typed value into a valid native mutation.
    if (!/^(?:[0-9]+(?:\.[0-9]*)?|\.[0-9]+)(?:[eE][+-]?[0-9]+)?$/.test(raw)) {
      error.set("请输入 [0,1] 内的有限十进制数");
      return;
    }
    const value = Number(raw);
    // A decimal infinitesimally above 1 can round to 1 in JS's f64 parser.
    // When it does, inspect the decimal significand and exponent before
    // accepting; values below 1 may still round normally to native f32.
    let aboveOne = false;
    if (value === 1) {
      const [mantissa, exponent = "0"] = raw.toLowerCase().split("e");
      const [whole, fraction = ""] = mantissa.split(".");
      const digits = (whole + fraction).replace(/^0+/, "");
      const position = digits.length + Number(exponent) - fraction.length;
      aboveOne = position > 1 || (position === 1 && !/^10*$/.test(digits));
    }
    if (!Number.isFinite(value) || value < 0 || value > 1 || aboveOne) {
      error.set("请输入 [0,1] 内的有限十进制数");
      return;
    }
    commit(value);
  };

  return (
    <View style={{ gap: 4 }}>
      <View style={{ flexDirection: "row", alignItems: "center", gap: 6 }}>
        <Input testID={`material-${field}-input`}
          accessibilityLabel={`Material ${field} decimal`}
          value={draft()} maxLength={64} autoCorrect={false} autoCapitalize="none"
          onChange={({ value }) => { draft.set(value); error.set(null); }}
          onSubmit={({ text }) => apply(text)}
          style={{ flex: 1, height: 28, paddingHorizontal: 6, borderWidth: 1,
            borderColor: "#444c60", borderRadius: 4, color: "#f0f2f8", backgroundColor: "#191c24" }} />
        <MaterialButton id={`material-${field}-apply`} label="应用" onPress={() => apply(draft())} />
      </View>
      {error() && <Text testID={`material-${field}-input-error`}
        style={{ color: "#f1ac83", fontSize: 11 }}>{error()}</Text>}
      <Slider testID={`material-${field}-slider`}
        accessibilityLabel={`Material ${field} slider`}
        value={preview()} min={0} max={1} step={0.01}
        style={{ height: 28 }}
        trackStyle={{ height: 28, justifyContent: "center" }}
        indicatorStyle={{ height: 6, borderRadius: 3, backgroundColor: "#191c24" }}
        rangeStyle={{ height: 6, borderRadius: 3, backgroundColor: "#7c6cf0" }}
        thumbStyle={{ width: 18, height: 18, borderRadius: 9, backgroundColor: "#f0f2f8" }}
        renderThumb={() => <View testID={`material-${field}-thumb`} style={{ width: 2, height: 2 }} />}
        onChange={({ value }) => {
          if (disposed || typeof value !== "number" || !gesture.change(props.value)) return;
          preview.set(value);
        }}
        onChangeEnd={({ value }) => {
          if (disposed) return;
          const accepted = gesture.release(props.value);
          if (typeof value !== "number" || !accepted) {
            reset(props.value);
            return;
          }
          // One controller mutation at gesture release, no expensive native
          // revisions for intermediate drag frames or an unchanged value.
          commit(value);
        }} />
      <Text style={{ color: "#b6bdcc", fontSize: 11 }}>
        {`滑块预览 ${preview().toFixed(2)}（松开应用）`}
      </Text>
      <View style={{ flexDirection: "row", gap: 6 }}>
        <MaterialButton id={`material-${field}-minus`} label="−0.02"
          onPress={() => commit(Math.max(0, props.value - 0.02))} />
        <MaterialButton id={`material-${field}-plus`} label="+0.02"
          onPress={() => commit(Math.min(1, props.value + 0.02))} />
      </View>
    </View>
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
  return (
    <View style={{ gap: 4, paddingVertical: 4 }}>
      <View style={{ flexDirection: "row", alignItems: "center", justifyContent: "space-between" }}>
        <Text style={{ color: "#f0f2f8", fontSize: 12 }}>{props.entry.label}</Text>
        <MaterialButton id={`material-${field}-toggle`} label={enabled() ? "恢复自动" : "独立覆写"}
          active={enabled()} onPress={() => props.dispatch({ op: "toggle", field })} />
      </View>
      <Text testID={`material-${field}-value`} style={{ color: "#b6bdcc", fontSize: 11 }}>
        {`${enabled() ? "覆写" : "自动"} ${nativeDecimal(authored())} · 生效 ${nativeDecimal(props.effective[props.entry.effective])}`}
      </Text>
      {enabled() && <MaterialValueEditor field={field} value={authored()} dispatch={props.dispatch} />}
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
        { "自动值由原生控制器推导；独立值保留织物局部调制。输入小数后应用，滑块步长 0.01；纤维轴的 0 与 1 等价。" }
      </Text>
      {FIELDS.map((entry) => (
        <MaterialRow entry={entry} textile={props.textile} effective={props.effective} dispatch={props.dispatch} />
      ))}
      {props.error && <Text testID="material-error" style={{ color: "#f1ac83", fontSize: 11 }}>{props.error}</Text>}
    </View>
  );
}
