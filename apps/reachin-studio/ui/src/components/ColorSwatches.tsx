import { Text, View } from "nsh";
import { Button } from "nsh/base";
import { THEME } from "../theme";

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
