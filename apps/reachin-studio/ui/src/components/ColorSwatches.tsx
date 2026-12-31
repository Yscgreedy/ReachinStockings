import { Text, View } from "nsh";
import { Button } from "nsh/base";
import { THEME } from "../theme";
import { SwitchRow } from "./Card";
import { StepperSlider } from "./StepperSlider";

export function linearToSrgbByte(linear: number): number {
  const c = Math.min(1, Math.max(0, linear));
  const v = c <= 0.0031308 ? 12.92 * c : 1.055 * Math.pow(c, 1 / 2.4) - 0.055;
  return Math.round(255 * v);
}

export function srgbByteToLinear(byte: number): number {
  const v = Math.min(255, Math.max(0, Math.round(byte))) / 255;
  return v <= 0.04045 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4);
}

export function linearToHex(rgb: readonly [number, number, number]): string {
  const hex = (n: number) => linearToSrgbByte(n).toString(16).padStart(2, "0");
  return `#${hex(rgb[0])}${hex(rgb[1])}${hex(rgb[2])}`;
}

export interface ColorSwatchOption {
  id: string;
  label: string;
  hex: string;
  linear: [number, number, number];
}

export const YARN_COLOR_SWATCHES: ReadonlyArray<ColorSwatchOption> = [
  { id: "black", label: "黑", hex: "#434047", linear: [0.055, 0.05, 0.062] },
  { id: "coffee", label: "咖", hex: "#6f5950", linear: [0.16, 0.10, 0.08] },
  { id: "nude", label: "肤", hex: "#d6b8a6", linear: [0.68, 0.48, 0.38] },
  { id: "white", label: "白", hex: "#edeaf0", linear: [0.85, 0.83, 0.87] },
  { id: "burgundy", label: "酒红", hex: "#814352", linear: [0.22, 0.055, 0.085] },
];

export const SKIN_TONE_SWATCHES: ReadonlyArray<ColorSwatchOption> = [
  { id: "cool_fair", label: "冷白", hex: "#f5d7c6", linear: [0.92, 0.72, 0.58] },
  { id: "natural", label: "自然", hex: "#e8c0a8", linear: [0.89, 0.72, 0.62] },
  { id: "warm_tan", label: "暖麦", hex: "#c98e68", linear: [0.58, 0.30, 0.16] },
  { id: "deep", label: "深肤", hex: "#6b402a", linear: [0.16, 0.065, 0.032] },
];

export function colorClose(
  a: readonly [number, number, number],
  b: readonly [number, number, number],
  tol = 0.015,
): boolean {
  return (
    Math.abs(a[0] - b[0]) < tol &&
    Math.abs(a[1] - b[1]) < tol &&
    Math.abs(a[2] - b[2]) < tol
  );
}

export function ColorSwatches(props: {
  testID?: string;
  options: ReadonlyArray<ColorSwatchOption>;
  activeColor: readonly [number, number, number];
  onSelect: (linear: [number, number, number]) => void;
}) {
  return (
    <View
      testID={props.testID}
      style={{ flexDirection: "row", flexWrap: "wrap", gap: 10 }}
    >
      {props.options.map((opt) => (
        <Button
          testID={props.testID ? `${props.testID}-${opt.id}` : undefined}
          accessibilityLabel={opt.label}
          selected={colorClose(props.activeColor, opt.linear)}
          onPress={() => props.onSelect(opt.linear)}
          style={{
            flexDirection: "column",
            alignItems: "center",
            gap: 2.5,
          }}
          activeStyle={{ opacity: 0.78 }}
        >
          <View
            style={{
              width: 24,
              height: 24,
              borderRadius: 12,
              borderWidth: 2,
              borderColor: colorClose(props.activeColor, opt.linear)
                ? THEME.bgAccent
                : THEME.borderSubtle,
              backgroundColor: opt.hex,
            }}
          />
          <Text style={{ fontSize: 9.5, color: THEME.textMuted }}>{opt.label}</Text>
        </Button>
      ))}
    </View>
  );
}

export function RgbEditor(props: {
  testID?: string;
  color: readonly [number, number, number];
  onChange: (linear: [number, number, number]) => void;
}) {
  const channels = [
    { index: 0 as const, label: "R" },
    { index: 1 as const, label: "G" },
    { index: 2 as const, label: "B" },
  ];

  return (
    <View
      testID={props.testID}
      style={{ flexDirection: "row", alignItems: "center", gap: 8 }}
    >
      <View
        style={{
          width: 22,
          height: 30,
          borderRadius: 5,
          borderWidth: 1,
          borderColor: "rgba(255,255,255,0.22)",
          backgroundColor: linearToHex(props.color),
        }}
      />
      {channels.map((ch) => (
        <View style={{ flex: 1 }}>
          <StepperSlider
            testID={props.testID ? `${props.testID}-${ch.label.toLowerCase()}` : undefined}
            label={ch.label}
            min={0}
            max={255}
            step={1}
            integer
            showStepper={false}
            value={linearToSrgbByte(props.color[ch.index])}
            formatValue={(v) => `${Math.round(v)}`}
            onCommit={(byteVal) => {
              const next: [number, number, number] = [
                props.color[0],
                props.color[1],
                props.color[2],
              ];
              next[ch.index] = srgbByteToLinear(byteVal);
              props.onChange(next);
            }}
          />
        </View>
      ))}
    </View>
  );
}

export function OptionalColorEditor(props: {
  testID?: string;
  label: string;
  color: readonly [number, number, number] | null;
  fallback: readonly [number, number, number];
  onToggle: () => void;
  onChange: (linear: [number, number, number]) => void;
}) {
  return (
    <View style={{ flexDirection: "column", gap: 5 }}>
      <SwitchRow
        testID={props.testID ? `${props.testID}-toggle` : undefined}
        label={props.label}
        checked={props.color !== null}
        onToggle={props.onToggle}
      />
      {props.color !== null && (
        <RgbEditor
          testID={props.testID ? `${props.testID}-rgb` : undefined}
          color={props.color ?? props.fallback}
          onChange={props.onChange}
        />
      )}
    </View>
  );
}
