import { cleanup, effect, linkedSignal, signal, Text, View } from "nsh";
import { Button, Input, Slider } from "nsh/base";
import { THEME } from "../theme";

function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

/** A gesture is valid only against the same authored value AND semantic range.
 * A cancelled drag cannot adopt a new base until its old release arrives. */
export function createStepperSliderGesture() {
  let base: string | null = null;
  let cancelled = false;
  const invalidate = () => {
    if (base !== null) { base = null; cancelled = true; }
  };
  return {
    invalidate,
    change(current: string): boolean {
      if (cancelled) return false;
      if (base !== null && base !== current) { invalidate(); return false; }
      if (base === null) base = current;
      return true;
    },
    release(current: string): boolean {
      const accepted = !cancelled && base !== null && base === current;
      base = null;
      cancelled = false;
      return accepted;
    },
  };
}

export function stepperGestureToken(value: number, min: number, max: number, key?: string): string {
  return JSON.stringify([value, min, max, key ?? null]);
}

function parseStrictFiniteDecimal(raw: string): number | null {
  const text = raw.trim();
  if (!/^[+-]?(?:[0-9]+(?:\.[0-9]*)?|\.[0-9]+)(?:[eE][+-]?[0-9]+)?$/.test(text)) return null;
  const value = Number(text);
  return Number.isFinite(value) ? value : null;
}

export function StepperSlider(props: {
  testID?: string;
  label: string;
  value: number;
  min: number;
  max: number;
  step?: number;
  buttonStep?: number;
  /** Stable semantic key for normalized values whose physical meaning can change. */
  gestureKey?: string;
  integer?: boolean;
  /** Legacy filament-count UI clamps finite integer input; other editors refuse. */
  clampTyped?: boolean;
  editable?: boolean;
  formatValue?: (value: number) => string;
  onCommit?: (next: number) => void;
  onStage?: (next: number, begin: boolean) => boolean;
  onStageCommit?: () => boolean;
  onStageCancel?: () => void;
  showStepper?: boolean;
  accessibilityLabel?: string;
}) {
  const token = () => stepperGestureToken(props.value, props.min, props.max, props.gestureKey);
  const preview = linkedSignal(() => { token(); return props.value; });
  const editing = signal(false);
  const editText = signal("");
  const inputError = signal<string | null>(null);
  let editToken = "";
  let lastNative = token();
  const gesture = createStepperSliderGesture();
  let disposed = false;
  let deferredDragging = false;
  let deferredCancelled = false;
  const cancelDeferred = () => {
    if (deferredDragging) {
      deferredDragging = false;
      deferredCancelled = true;
      props.onStageCancel?.();
    }
  };

  cleanup(() => {
    disposed = true;
    gesture.invalidate();
    cancelDeferred();
  });

  effect(() => {
    const next = token();
    if (next !== lastNative) {
      lastNative = next;
      if (!props.onStage) gesture.invalidate();
    }
  });

  const step = () => props.step ?? 0.01;
  const buttonStep = () => props.buttonStep ?? step();
  const commit = (raw: number) => {
    if (disposed || !Number.isFinite(raw)) return;
    gesture.invalidate();
    const clamped = clamp(raw, props.min, props.max);
    const next = props.integer ? Math.round(clamped) : clamped;
    // A shared slider can edit native f64 industrial values; do not compare
    // through f32 or quantize an unchanged exact decimal on opening.
    if (props.onStage) {
      cancelDeferred();
      if (next !== props.value && props.onStage(next, true)) {
        if (!props.onStageCommit?.()) props.onStageCancel?.();
      } else {
        props.onStageCancel?.();
      }
    } else if (next !== props.value) props.onCommit?.(next);
    preview.set(props.value);
  };

  const openEditor = () => {
    if (!props.editable || disposed) return;
    gesture.invalidate();
    cancelDeferred();
    editToken = token();
    editText.set(String(props.value));
    inputError.set(null);
    editing.set(true);
  };

  const submitEditor = (text: string) => {
    if (disposed) return;
    if (editToken !== token()) {
      editToken = token();
      editText.set(String(props.value));
      inputError.set("参数已变化，请重新输入");
      return;
    }
    const parsed = parseStrictFiniteDecimal(text);
    // An unchanged finite value is not a new edit. A stored f32 endpoint
    // (for example 1.2 seconds) can round just outside the UI's f64 bounds.
    if (parsed === props.value) {
      inputError.set(null);
      editing.set(false);
      return;
    }
    if (parsed === null || (!props.clampTyped && (parsed < props.min || parsed > props.max)) ||
        (props.integer && !Number.isInteger(parsed))) {
      inputError.set("请输入有效数值（范围内的有限十进制数）");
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
                value={editText()} maxLength={64} autoCorrect={false} autoCapitalize="none"
                autoFocus
                onChange={({ value }) => { editText.set(value); inputError.set(null); }}
                onSubmit={({ text }) => submitEditor(text)}
                style={{ width: 84, height: 24, paddingHorizontal: 4, borderRadius: 4,
                  borderWidth: 1, borderColor: THEME.bgAccent,
                  backgroundColor: THEME.bgAccentSoft, color: THEME.textPrimary, fontSize: 10.5 }}
              />
              <Button testID={props.testID ? `${props.testID}-apply` : undefined}
                onPress={() => submitEditor(editText())}
                style={{ paddingHorizontal: 5, paddingVertical: 3, borderRadius: 4, backgroundColor: THEME.bgAccent }}>
                <Text style={{ fontSize: 10, color: THEME.textWhite }}>确定</Text>
              </Button>
            </View>
          ) : props.editable ? (
            <Button testID={props.testID ? `${props.testID}-value-btn` : undefined}
              accessibilityLabel={`${props.label} edit value`}
              onPress={openEditor}
              style={{ paddingHorizontal: 4, paddingVertical: 2, borderRadius: 4, backgroundColor: THEME.bgWell }}>
              <Text testID={props.testID ? `${props.testID}-value` : undefined}
                style={{ fontSize: 10.5, fontWeight: "500", color: THEME.textSecondary }}>
                {formatted()}
              </Text>
            </Button>
          ) : (
            <Text testID={props.testID ? `${props.testID}-value` : undefined}
              style={{ fontSize: 10.5, fontWeight: "500", color: THEME.textSecondary }}>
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

      {inputError() && <Text testID={props.testID ? `${props.testID}-input-error` : undefined}
        style={{ fontSize: 10, color: THEME.error }}>{inputError()}</Text>}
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
            if (deferredCancelled) return;
            const next = props.integer ? Math.round(clamp(value, props.min, props.max)) : clamp(value, props.min, props.max);
            const begin = !deferredDragging;
            deferredDragging = true;
            // Even the first unchanged move obtains the guarded draft receipt.
            // A failed stage cancels this entire pointer sequence until release.
            if (!props.onStage(next, begin)) {
              cancelDeferred();
              preview.set(props.value);
              return;
            }
            preview.set(next);
            return;
          }
          if (!gesture.change(token())) return;
          preview.set(value);
        }}
        onChangeEnd={({ value }) => {
          if (disposed) return;
          if (props.onStage) {
            const accepted = deferredDragging && !deferredCancelled && typeof value === "number";
            deferredDragging = false;
            deferredCancelled = false;
            if (accepted && typeof value === "number") {
              const next = props.integer ? Math.round(clamp(value, props.min, props.max)) : clamp(value, props.min, props.max);
              // Final native stage must succeed (also checks stale guard),
              // then only its latest valid changed lease may commit.
              if (props.onStage(next, false)) {
                if (!props.onStageCommit?.()) props.onStageCancel?.();
              } else {
                props.onStageCancel?.();
              }
            } else {
              props.onStageCancel?.();
            }
            preview.set(props.value);
            return;
          }
          const accepted = gesture.release(token());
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
