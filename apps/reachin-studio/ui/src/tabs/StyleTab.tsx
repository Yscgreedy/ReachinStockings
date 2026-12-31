import { Text, View } from "nsh";
import { Button } from "nsh/base";
import { ActionButton, Card, CollapsibleCard, SwitchRow } from "../components/Card";
import { Segmented } from "../components/Segmented";
import { StepperSlider } from "../components/StepperSlider";
import { ScenePanel } from "../ScenePanel";
import { CUT_OPTIONS, presetMeta, QUICK_DENIERS, THEME } from "../theme";
import type { SceneCommand, StudioSnapshot, StyleCommand } from "../types";

function lerpBound([min, max]: readonly [number, number], fraction: number): number {
  const t = Math.min(1, Math.max(0, fraction));
  return min + (max - min) * t;
}

/** Normalized coverage fractions can retain their number while the cut and
 * anatomical bounds change. Those edits must invalidate an old drag. */
export function coverageGestureKey(snapshot: StudioSnapshot): string {
  const sil = snapshot.recipe.silhouette;
  const meta = snapshot.style_ui;
  return JSON.stringify([sil.cut_type, sil.open_toe, snapshot.recipe.pose.mannequin,
    meta.coverage_start_edit_bounds, meta.coverage_end_edit_bounds]);
}

export function StyleTab(props: {
  snapshot: StudioSnapshot;
  styleError: string | null;
  sceneError: string | null;
  onApplyDenier: (denier: number) => void;
  dispatchStyle: (command: StyleCommand) => void;
  dispatchScene: (command: SceneCommand) => void;
}) {
  const denier = () => Math.round(props.snapshot.recipe.textile.denier);
  const meta = () => props.snapshot.style_ui;
  const sil = () => props.snapshot.recipe.silhouette;
  const tex = () => props.snapshot.recipe.textile;
  const startEditable = () =>
    meta().coverage_start_edit_bounds[0] < meta().coverage_start_edit_bounds[1];

  return (
    <View testID="style-tab" style={{ flexDirection: "column", gap: 10 }}>
      {/* Quick Denier */}
      <Card
        testID="style-denier-card"
        title="快速旦数 Denier"
        right={
          <Text style={{ fontSize: 11.5, fontWeight: "700", color: THEME.bgAccentBorder }}>
            {`${denier()}D`}
          </Text>
        }
      >
        <StepperSlider testID="style-denier" label="光学旦数 Denier"
          accessibilityLabel="Optical Denier" value={props.snapshot.recipe.textile.denier}
          min={5} max={180} step={1} buttonStep={1} editable
          formatValue={(v) => `${v}D`} onCommit={props.onApplyDenier} />
        <View style={{ flexDirection: "row", flexWrap: "wrap", gap: 6 }}>
          {QUICK_DENIERS.map((d) => (
            <ActionButton
              testID={`style-denier-${d}`}
              label={`${d}D`}
              active={denier() === d}
              onPress={() => props.onApplyDenier(d)}
            />
          ))}
        </View>
      </Card>

      {/* Quick Presets */}
      <Card
        testID="style-presets-card"
        title="快速预设"
        right={
          <ActionButton
            testID="style-keep-accessories"
            label={
              props.snapshot.keep_accessories_on_preset
                ? "保留配饰: 开"
                : "保留配饰: 关"
            }
            active={props.snapshot.keep_accessories_on_preset}
            onPress={() =>
              props.dispatchStyle({
                op: "set_keep_accessories_on_preset",
                keep: !props.snapshot.keep_accessories_on_preset,
              })
            }
          />
        }
      >
        <View style={{ flexDirection: "row", flexWrap: "wrap", gap: 5 }}>
          {meta().presets.map((id) => {
            const info = presetMeta(id);
            return (
              <Button
                testID={`style-preset-${id}`}
                selected={props.snapshot.active_preset === id}
                onPress={() => props.dispatchStyle({ op: "apply_preset", id })}
                style={{
                  flexDirection: "row",
                  alignItems: "center",
                  gap: 5,
                  paddingHorizontal: 8,
                  paddingVertical: 5,
                  borderRadius: 6,
                  borderWidth: 1,
                  borderColor:
                    props.snapshot.active_preset === id
                      ? THEME.bgAccent
                      : THEME.borderSubtle,
                  backgroundColor:
                    props.snapshot.active_preset === id
                      ? THEME.bgAccentSoft
                      : THEME.bgWell,
                }}
                activeStyle={{ opacity: 0.78 }}
              >
                <View
                  style={{
                    width: 9,
                    height: 9,
                    borderRadius: 4.5,
                    backgroundColor: info.dot,
                    borderWidth: 1,
                    borderColor: "rgba(255, 255, 255, 0.22)",
                  }}
                />
                <Text
                  style={{
                    fontSize: 11,
                    fontWeight: "500",
                    color:
                      props.snapshot.active_preset === id
                        ? THEME.textWhite
                        : THEME.textPrimary,
                  }}
                >
                  {info.label}
                </Text>
              </Button>
            );
          })}
        </View>
      </Card>

      {/* Conditional Legacy Decoration */}
      {meta().has_legacy_decoration && (
        <Card testID="style-legacy-decoration-card" title="旧版装饰">
          <Text style={{ fontSize: 10.5, color: THEME.textMuted }}>
            此配方的旧版装饰仍会预览和导出。
          </Text>
          <ActionButton
            testID="style-clear-legacy-decoration"
            label="只移除装饰"
            onPress={() => props.dispatchStyle({ op: "clear_legacy_decoration" })}
          />
        </Card>
      )}

      {/* Length & Silhouette */}
      <Card testID="style-cut-card" title="长度与版型">
        <Segmented
          testID="style-cut-segmented"
          fullWidth
          options={CUT_OPTIONS.map((c) => ({
            value: c.value,
            label: c.label,
            testID: `style-cut-${c.value}`,
          }))}
          value={sil().cut_type}
          onChange={(cut) => props.dispatchStyle({ op: "set_cut", cut })}
        />

        {startEditable() ? (
          <StepperSlider
            testID="style-coverage-start"
            label="下缘高度"
            min={0}
            max={1}
            step={0.01}
            buttonStep={0.05}
            value={meta().coverage_start_fraction}
            gestureKey={coverageGestureKey(props.snapshot)}
            formatValue={(f) =>
              `${(lerpBound(meta().coverage_start_edit_bounds, f) * 100).toFixed(1)}%`
            }
            onCommit={(fraction) =>
              props.dispatchStyle({ op: "set_coverage_start_fraction", fraction })
            }
          />
        ) : (
          <Text
            testID="style-coverage-start-locked"
            style={{ fontSize: 10.5, color: THEME.textSecondary }}
          >
            {`下缘高度 ${(meta().coverage_bounds[0] * 100).toFixed(1)}%（当前长度限制）`}
          </Text>
        )}

        <StepperSlider
          testID="style-coverage-end"
          label="袜口高度"
          min={0}
          max={1}
          step={0.01}
          buttonStep={0.05}
          value={meta().coverage_end_fraction}
          gestureKey={coverageGestureKey(props.snapshot)}
          formatValue={(f) =>
            `${(lerpBound(meta().coverage_end_edit_bounds, f) * 100).toFixed(1)}%`
          }
          onCommit={(fraction) =>
            props.dispatchStyle({ op: "set_coverage_end_fraction", fraction })
          }
        />

        {meta().has_welt && (
          <View
            testID="style-welt-section"
            style={{ flexDirection: "column", gap: 7, paddingTop: 2 }}
          >
            <StepperSlider
              testID="style-thigh-squish"
              label="大腿勒肉感"
              min={0}
              max={1}
              step={0.01}
              buttonStep={0.05}
              value={sil().thigh_squish}
              formatValue={(v) => `${Math.round(v * 100)}%`}
              onCommit={(value) =>
                props.dispatchStyle({ op: "set_thigh_squish", value })
              }
            />
            <StepperSlider
              testID="style-welt-height"
              label="袜口宽度"
              min={0.015}
              max={0.14}
              step={0.005}
              buttonStep={0.01}
              value={sil().welt_height}
              formatValue={(v) => `${(v * 100).toFixed(1)}% 全长`}
              onCommit={(value) =>
                props.dispatchStyle({ op: "set_welt_height", value })
              }
            />
          </View>
        )}
      </Card>

      {/* Detail Switches */}
      <Card testID="style-details-card" title="细节开关">
        <SwitchRow
          testID="style-open-toe"
          label="露趾设计"
          checked={sil().open_toe}
          onToggle={() =>
            props.dispatchStyle({ op: "set_open_toe", enabled: !sil().open_toe })
          }
        />
      </Card>

      {/* Collapsible Reinforcement Controls */}
      <CollapsibleCard
        testID="style-reinforcement-card"
        toggleTestID="style-reinforcement-toggle"
        title="加固区设置"
        badge="脚尖 · 脚跟 · 腰头"
      >
        <View style={{ flexDirection: "column", gap: 5 }}>
          <SwitchRow
            testID="style-reinf-toe"
            label="脚尖阴影加固"
            checked={tex().reinforced_toe}
            onToggle={() =>
              props.dispatchStyle({
                op: "set_reinforced",
                zone: "toe",
                enabled: !tex().reinforced_toe,
              })
            }
          />
          <SwitchRow
            testID="style-reinf-heel"
            label="脚跟水滴加固"
            checked={tex().reinforced_heel}
            onToggle={() =>
              props.dispatchStyle({
                op: "set_reinforced",
                zone: "heel",
                enabled: !tex().reinforced_heel,
              })
            }
          />
          <SwitchRow
            testID="style-reinf-gusset"
            label="腰头加固"
            checked={tex().reinforced_gusset}
            onToggle={() =>
              props.dispatchStyle({
                op: "set_reinforced",
                zone: "gusset",
                enabled: !tex().reinforced_gusset,
              })
            }
          />
        </View>
      </CollapsibleCard>

      {/* Collapsible Built-in Scene Controls (preserves ScenePanel.test.tsx) */}
      <CollapsibleCard
        testID="style-scene-card"
        toggleTestID="style-scene-toggle"
        title="内置场景"
        badge="人台 · 灯光 · 套装"
      >
        <ScenePanel
          snapshot={props.snapshot}
          error={props.sceneError}
          dispatch={props.dispatchScene}
        />
      </CollapsibleCard>

      {props.styleError && (
        <Text testID="style-error" style={{ color: THEME.error, fontSize: 11 }}>
          {props.styleError}
        </Text>
      )}
    </View>
  );
}
