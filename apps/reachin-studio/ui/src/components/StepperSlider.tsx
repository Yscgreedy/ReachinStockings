import { cleanup, effect, linkedSignal, Text, View } from "nsh";
import { Button, Slider } from "nsh/base";
import { createMaterialSliderGesture } from "../MaterialPanel";
import { THEME } from "../theme";

function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

export function StepperSlider(props: {
  testID?: string;
  label: string;
  value: number;
  min: number;
  max: number;
  step?: number;
  buttonStep?: number;
  formatValue?: (value: number) => string;
  onCommit: (next: number) => void;
  showStepper?: boolean;
  accessibilityLabel?: string;
}) {
  const preview = linkedSignal(() => props.value);
  let lastNative = props.value;
  const gesture = createMaterialSliderGesture();
  let disposed = false;

  cleanup(() => {
    disposed = true;
    gesture.invalidate();
  });

  effect(() => {
    const next = props.value;
    if (next !== lastNative) {
      lastNative = next;
      gesture.invalidate();
    }
  });

  const step = () => props.step ?? 0.01;
  const buttonStep = () => props.buttonStep ?? step();
  const commit = (raw: number) => {
    if (disposed || !Number.isFinite(raw)) return;
    gesture.invalidate();
    const clamped = clamp(raw, props.min, props.max);
    if (Math.fround(clamped) !== Math.fround(props.value)) {
      props.onCommit(clamped);
    }
    preview.set(props.value);
  };

  const formatted = () =>
    props.formatValue ? props.formatValue(preview()) : preview().toFixed(2);

  return (
    <View testID={props.testID} style={{ flexDirection: "column", gap: 4 }}>
      <View
        style={{
          flexDirection: "row",
          alignItems: "center",
          justifyContent: "space-between",
          gap: 6,
        }}
      >
        <Text style={{ fontSize: 11.5, color: THEME.textPrimary }}>{props.label}</Text>
        <View style={{ flexDirection: "row", alignItems: "center", gap: 4 }}>
          <Text
            testID={props.testID ? `${props.testID}-value` : undefined}
            style={{ fontSize: 10.5, fontWeight: "500", color: THEME.textSecondary }}
          >
            {formatted()}
          </Text>
          {(props.showStepper ?? true) && (
            <View style={{ flexDirection: "row", gap: 3 }}>
              <Button
                testID={props.testID ? `${props.testID}-minus` : undefined}
                accessibilityLabel={`${props.label} decrease`}
                onPress={() => commit(props.value - buttonStep())}
                style={{
                  paddingHorizontal: 6,
                  paddingVertical: 1.5,
                  borderRadius: 4,
                  backgroundColor: THEME.bgHover,
                  borderWidth: 1,
                  borderColor: THEME.borderSubtle,
                }}
                activeStyle={{ opacity: 0.75 }}
              >
                <Text style={{ fontSize: 10.5, color: THEME.textPrimary }}>−</Text>
              </Button>
              <Button
                testID={props.testID ? `${props.testID}-plus` : undefined}
                accessibilityLabel={`${props.label} increase`}
                onPress={() => commit(props.value + buttonStep())}
                style={{
                  paddingHorizontal: 6,
                  paddingVertical: 1.5,
                  borderRadius: 4,
                  backgroundColor: THEME.bgHover,
                  borderWidth: 1,
                  borderColor: THEME.borderSubtle,
                }}
                activeStyle={{ opacity: 0.75 }}
              >
                <Text style={{ fontSize: 10.5, color: THEME.textPrimary }}>+</Text>
              </Button>
            </View>
          )}
        </View>
      </View>

      <Slider
        testID={props.testID ? `${props.testID}-slider` : undefined}
        accessibilityLabel={props.accessibilityLabel ?? props.label}
        value={preview()}
        min={props.min}
        max={props.max}
        step={step()}
        style={{ height: 22 }}
        trackStyle={{ height: 22, justifyContent: "center" }}
        indicatorStyle={{ height: 4, borderRadius: 2, backgroundColor: THEME.bgWell }}
        rangeStyle={{ height: 4, borderRadius: 2, backgroundColor: THEME.bgAccent }}
        thumbStyle={{
          width: 14,
          height: 14,
          borderRadius: 7,
          backgroundColor: THEME.thumbFill,
        }}
        renderThumb={() => (
          <View
            testID={props.testID ? `${props.testID}-thumb` : undefined}
            style={{ width: 2, height: 2 }}
          />
        )}
        onChange={({ value }) => {
          if (disposed || typeof value !== "number" || !gesture.change(props.value)) {
            return;
          }
          preview.set(value);
        }}
        onChangeEnd={({ value }) => {
          if (disposed) return;
          const accepted = gesture.release(props.value);
          if (typeof value !== "number" || !accepted) {
            preview.set(props.value);
            return;
          }
          commit(value);
        }}
      />
    </View>
  );
}
