import { cleanup, effect, linkedSignal, signal, Text, View } from "nsh";
import { Button, Input, Slider } from "nsh/base";
import { createMaterialSliderGesture } from "../MaterialPanel";
import { THEME } from "../theme";

function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

function parseStrictFiniteDecimal(text: string): number | null {
  const raw = text.trim();
  if (!/^[+-]?(?:[0-9]+(?:\.[0-9]*)?|\.[0-9]+)(?:[eE][+-]?[0-9]+)?$/.test(raw)) {
    return null;
  }
  const value = Number(raw);
  return Number.isFinite(value) ? value : null;
}

function formatEditableDefault(value: number, step: number): string {
  if (step >= 1) return String(Math.round(value));
  if (step >= 0.1) return value.toFixed(1);
  if (step >= 0.01) return value.toFixed(2);
  return value.toFixed(4);
}

export function StepperSlider(props: {
  testID?: string;
  label: string;
  value: number;
  min: number;
  max: number;
  step?: number;
  buttonStep?: number;
  integer?: boolean;
  editable?: boolean;
  formatValue?: (value: number) => string;
  formatEditValue?: (value: number) => string;
  onCommit?: (next: number) => void;
  onStage?: (next: number) => void;
  onStageCommit?: () => void;
  showStepper?: boolean;
  accessibilityLabel?: string;
}) {
  const preview = linkedSignal(() => props.value);
  const editing = signal(false);
  const editText = signal("");
  const inputError = signal<string | null>(null);
  let lastNative = props.value;
  let deferredDragging = false;
  const gesture = createMaterialSliderGesture();
  let disposed = false;

  cleanup(() => {
    disposed = true;
    deferredDragging = false;
    gesture.invalidate();
  });

  effect(() => {
    const next = props.value;
    if (next !== lastNative) {
      lastNative = next;
      if (!props.onStage) {
        gesture.invalidate();
      }
    }
  });

  const step = () => props.step ?? 0.01;
  const buttonStep = () => props.buttonStep ?? step();
  const normalize = (raw: number) => {
    const clamped = clamp(raw, props.min, props.max);
    return props.integer ? Math.round(clamped) : clamped;
  };

  const commit = (raw: number) => {
    if (disposed || !Number.isFinite(raw)) return;
    gesture.invalidate();
    deferredDragging = false;
    const next = normalize(raw);
    if (props.onStage) {
      props.onStage(next);
      props.onStageCommit?.();
    } else if (Math.fround(next) !== Math.fround(props.value)) {
      props.onCommit?.(next);
    }
    preview.set(props.value);
  };

  const openEditor = () => {
    if (!props.editable) return;
    const initial = props.formatEditValue
      ? props.formatEditValue(props.value)
      : formatEditableDefault(props.value, step());
    editText.set(initial);
    inputError.set(null);
    editing.set(true);
  };

  const submitEditor = (rawText: string) => {
    if (disposed) return;
    const parsed = parseStrictFiniteDecimal(rawText);
    if (parsed === null) {
      inputError.set("请输入有效数值");
      return;
    }
    inputError.set(null);
    editing.set(false);
    commit(parsed);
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
          {editing() ? (
            <View style={{ flexDirection: "row", alignItems: "center", gap: 3 }}>
              <Input
                testID={props.testID ? `${props.testID}-input` : undefined}
                accessibilityLabel={`${props.label} numeric input`}
                value={editText()}
                maxLength={32}
                autoCorrect={false}
                autoCapitalize="none"
                autoFocus
                onChange={({ value }) => {
                  editText.set(value);
                  inputError.set(null);
                }}
                onSubmit={({ text }) => submitEditor(text)}
                style={{
                  width: 58,
                  height: 20,
                  paddingHorizontal: 4,
                  borderRadius: 4,
                  borderWidth: 1,
                  borderColor: THEME.bgAccent,
                  backgroundColor: THEME.bgAccentSoft,
                  color: THEME.textPrimary,
                  fontSize: 10.5,
                }}
              />
              <Button
                testID={props.testID ? `${props.testID}-apply` : undefined}
                accessibilityLabel={`${props.label} apply`}
                onPress={() => submitEditor(editText())}
                style={{
                  paddingHorizontal: 5,
                  paddingVertical: 1.5,
                  borderRadius: 4,
                  backgroundColor: THEME.bgAccent,
                }}
                activeStyle={{ opacity: 0.78 }}
              >
                <Text style={{ fontSize: 10, color: THEME.textWhite }}>确定</Text>
              </Button>
            </View>
          ) : props.editable ? (
            <Button
              testID={props.testID ? `${props.testID}-value-btn` : undefined}
              accessibilityLabel={`${props.label} edit value`}
              onPress={openEditor}
              style={{
                paddingHorizontal: 4,
                paddingVertical: 1,
                borderRadius: 4,
                backgroundColor: THEME.bgWell,
              }}
              activeStyle={{ opacity: 0.78 }}
            >
              <Text
                testID={props.testID ? `${props.testID}-value` : undefined}
                style={{ fontSize: 10.5, fontWeight: "500", color: THEME.textSecondary }}
              >
                {formatted()}
              </Text>
            </Button>
          ) : (
            <Text
              testID={props.testID ? `${props.testID}-value` : undefined}
              style={{ fontSize: 10.5, fontWeight: "500", color: THEME.textSecondary }}
            >
              {formatted()}
            </Text>
          )}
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

      {inputError() && (
        <Text
          testID={props.testID ? `${props.testID}-input-error` : undefined}
          style={{ fontSize: 10, color: THEME.error }}
        >
          {inputError()}
        </Text>
      )}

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
          if (disposed || typeof value !== "number") return;
          if (props.onStage) {
            deferredDragging = true;
            const next = normalize(value);
            preview.set(next);
            props.onStage(next);
            return;
          }
          if (!gesture.change(props.value)) {
            return;
          }
          preview.set(value);
        }}
        onChangeEnd={({ value }) => {
          if (disposed) return;
          if (props.onStage) {
            const wasDragging = deferredDragging;
            deferredDragging = false;
            if (typeof value !== "number" || !wasDragging) {
              preview.set(props.value);
              return;
            }
            const next = normalize(value);
            props.onStage(next);
            props.onStageCommit?.();
            preview.set(props.value);
            return;
          }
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
