import { Text, View } from "nsh";
import { Button } from "nsh/base";
import { ActionButton, Card, SwitchRow } from "../components/Card";
import { Segmented } from "../components/Segmented";
import { StepperSlider } from "../components/StepperSlider";
import { THEME } from "../theme";
import type {
  BodyCommand,
  BodyInputOrientation,
  BodyInputUnits,
  BuiltinMannequin,
  MannequinFinish,
  StudioSnapshot,
  WearCommand,
} from "../types";
import { WearPanel } from "../WearPanel";

const BUILTIN_MANNEQUINS: ReadonlyArray<{
  value: BuiltinMannequin;
  label: string;
  testID: string;
}> = [
  { value: "cc0_female_standard", label: "标准女性", testID: "body-builtin-cc0_female_standard" },
  { value: "cc0_female_generic", label: "精修关节", testID: "body-builtin-cc0_female_generic" },
  { value: "cc0_female_athletic", label: "运动体态", testID: "body-builtin-cc0_female_athletic" },
];

const FINISH_OPTIONS: ReadonlyArray<{
  value: MannequinFinish;
  label: string;
  testID: string;
}> = [
  { value: "natural_skin", label: "自然肤质", testID: "body-finish-natural_skin" },
  { value: "studio_clay", label: "素模灰泥", testID: "body-finish-studio_clay" },
];

const ORIENTATION_ROWS: ReadonlyArray<
  ReadonlyArray<{ value: BodyInputOrientation; label: string; testID: string }>
> = [
  [
    { value: "y_up_positive_z", label: "Y 上 / +Z 前", testID: "body-ori-y_up_positive_z" },
    { value: "y_up_negative_z", label: "Y 上 / −Z 前", testID: "body-ori-y_up_negative_z" },
  ],
  [
    { value: "z_up_positive_y", label: "Z 上 / +Y 前", testID: "body-ori-z_up_positive_y" },
    { value: "z_up_negative_y", label: "Z 上 / −Y 前", testID: "body-ori-z_up_negative_y" },
  ],
];

const UNIT_OPTIONS: ReadonlyArray<{
  value: BodyInputUnits;
  label: string;
  testID: string;
}> = [
  { value: "m", label: "m", testID: "body-unit-m" },
  { value: "dm", label: "dm", testID: "body-unit-dm" },
  { value: "cm", label: "cm", testID: "body-unit-cm" },
  { value: "mm", label: "mm", testID: "body-unit-mm" },
];

// Joint values are additive to the current pose on the current body. The
// number alone cannot identify the target of a delayed edit or drag.
function poseEditKey(snapshot: StudioSnapshot): string {
  const { pose, body_mesh_path, body_mesh_required, body_input } = snapshot.recipe;
  return JSON.stringify([
    pose.preset, pose.animate_walk, pose.mannequin,
    body_mesh_path ?? null, Boolean(body_mesh_required), body_input ?? null,
  ]);
}

export function BodyTab(props: {
  snapshot: StudioSnapshot;
  bodyError: string | null;
  wearError: string | null;
  dispatchBody: (command: BodyCommand) => void;
  dispatchWear: (command: WearCommand) => void;
  onImportBody: () => void;
}) {
  const ui = () => props.snapshot.body_ui;
  const pose = () => props.snapshot.recipe.pose;
  const draft = () => props.snapshot.body_input_draft;
  const editKey = () => poseEditKey(props.snapshot);

  const draftHint = () => {
    if (!props.snapshot.body_input_can_apply) {
      return "请先选择朝向与单位。尚未改变配方。";
    }
    if (props.snapshot.body_input_dirty) {
      return "草稿尚未应用；预览与导出仍用当前配方设置。";
    }
    return "与当前配方一致；可重新载入以重试。";
  };

  return (
    <View testID="body-tab" style={{ flexDirection: "column", gap: 10 }}>
      {/* 1. Mannequin Model & Finish */}
      <Card testID="body-mannequin-card" title="人台模型 (CC0 1.0)">
        <Segmented
          testID="body-builtin-seg"
          fullWidth
          options={BUILTIN_MANNEQUINS}
          value={ui().external_selected ? null : pose().mannequin}
          onChange={(mannequin) =>
            props.dispatchBody({ op: "choose_builtin", mannequin })
          }
        />

        <Text style={{ fontSize: 10.5, color: THEME.textMuted }}>表面材质</Text>
        <Segmented
          testID="body-finish-seg"
          fullWidth
          options={FINISH_OPTIONS}
          value={pose().mannequin_finish}
          onChange={(finish) => props.dispatchBody({ op: "set_finish", finish })}
        />

        <View style={{ flexDirection: "row", gap: 6, paddingTop: 2 }}>
          <Button
            testID="body-import-btn"
            onPress={props.onImportBody}
            style={{
              flex: 1,
              alignItems: "center",
              justifyContent: "center",
              paddingVertical: 6,
              borderRadius: 6,
              backgroundColor: THEME.bgHover,
              borderWidth: 1,
              borderColor: THEME.borderSubtle,
            }}
            activeStyle={{ opacity: 0.78 }}
          >
            <Text style={{ fontSize: 11, fontWeight: "500", color: THEME.textPrimary }}>
              导入外部人台 (OBJ / GLB)…
            </Text>
          </Button>
          {ui().external_selected && (
            <ActionButton
              testID="body-reset-builtin"
              label="恢复默认"
              onPress={() => props.dispatchBody({ op: "reset_to_builtin" })}
            />
          )}
        </View>

        <View style={{ flexDirection: "column", gap: 4, paddingTop: 2 }}>
          <View
            style={{
              flexDirection: "row",
              alignItems: "center",
              justifyContent: "space-between",
            }}
          >
            <Text style={{ fontSize: 10.5, color: THEME.textMuted }}>
              本地快速切换 (local_mannequins/)
            </Text>
            <ActionButton
              testID="body-local-refresh"
              label="刷新"
              compact
              onPress={() => props.dispatchBody({ op: "refresh_local_mannequins" })}
            />
          </View>
          {props.snapshot.local_mannequins.length === 0 ? (
            <Text style={{ fontSize: 9.8, color: THEME.textMuted }}>
              将本地 UE 5.9 (Quinn/MetaHuman) 或 Blender 导出的 OBJ/GLB 放入 local_mannequins/（已 gitignore）即可一键切换。
            </Text>
          ) : (
            <View style={{ flexDirection: "row", flexWrap: "wrap", gap: 5 }}>
              {props.snapshot.local_mannequins.map((entry, idx) => (
                <ActionButton
                  testID={`body-local-${idx}`}
                  label={entry.name}
                  compact
                  active={props.snapshot.recipe.body_mesh_path === entry.path}
                  onPress={() =>
                    props.dispatchBody({
                      op: "select_local_mannequin",
                      path: entry.path,
                    })
                  }
                />
              ))}
            </View>
          )}
        </View>

        <Text
          testID="body-status-label"
          style={{ fontSize: 10, color: THEME.textMuted }}
        >
          {ui().mannequin_status_label}
        </Text>
      </Card>

      {/* 2. Conditional External Body Coordinates & Units Draft Card */}
      {ui().has_external_path && (
        <Card testID="body-external-draft-card" title="外部人台坐标与单位">
          <Text
            testID="body-input-current-label"
            style={{ fontSize: 10.5, color: THEME.textSecondary }}
          >
            {`配方当前设置：${ui().body_input_label}`}
          </Text>

          <Text style={{ fontSize: 10.5, color: THEME.textMuted }}>
            原始坐标朝向（右手系）
          </Text>
          <View style={{ flexDirection: "column", gap: 4 }}>
            <Segmented
              fullWidth
              options={[{ value: "auto", label: "自动推断", testID: "body-ori-auto" }]}
              value={draft().orientation === null ? "auto" : null}
              onChange={() =>
                props.dispatchBody({ op: "stage_orientation", orientation: null })
              }
            />
            {ORIENTATION_ROWS.map((row) => (
              <Segmented
                fullWidth
                options={row}
                value={draft().orientation}
                onChange={(orientation) =>
                  props.dispatchBody({ op: "stage_orientation", orientation })
                }
              />
            ))}
          </View>

          <Text style={{ fontSize: 10.5, color: THEME.textMuted }}>原始长度单位</Text>
          {draft().orientation !== null ? (
            <Segmented
              testID="body-units-seg"
              fullWidth
              options={UNIT_OPTIONS}
              value={draft().units}
              onChange={(units) => props.dispatchBody({ op: "stage_units", units })}
            />
          ) : (
            <Text style={{ fontSize: 10.5, color: THEME.textMuted }}>
              单位随 Auto 自动推断
            </Text>
          )}

          <Text
            testID="body-draft-hint"
            style={{ fontSize: 10, color: THEME.textMuted }}
          >
            {draftHint()}
          </Text>

          <View style={{ flexDirection: "row", gap: 6 }}>
            {props.snapshot.body_input_can_apply && (
              <ActionButton
                testID="body-draft-apply"
                label="应用并重新载入"
                active={props.snapshot.body_input_dirty}
                onPress={() => props.dispatchBody({ op: "apply_body_input" })}
              />
            )}
            {props.snapshot.body_input_dirty && (
              <ActionButton
                testID="body-draft-cancel"
                label="取消草稿"
                onPress={() => props.dispatchBody({ op: "cancel_body_input_draft" })}
              />
            )}
          </View>

          <Text style={{ fontSize: 10, color: THEME.textMuted }}>
            GLB：设置解释原始 POSITION，不含节点变换。
          </Text>
        </Card>
      )}

      {/* 3. Animation & Transition */}
      <Card testID="body-animation-card" title="过渡与动画">
        <SwitchRow
          testID="body-animate-walk"
          label="行走循环动画"
          checked={pose().animate_walk}
          onToggle={() =>
            props.dispatchBody({
              op: "set_animate_walk",
              enabled: !pose().animate_walk,
            })
          }
        />
        <StepperSlider
          testID="body-transition-duration"
          label="动作过渡时长"
          min={0.0}
          max={1.2}
          step={0.05}
          value={pose().transition_duration}
          editable
          gestureKey={editKey()}
          formatValue={(v) => `${v.toFixed(3)}s`}
          onCommit={(seconds) =>
            props.dispatchBody({ op: "set_transition_duration", seconds })
          }
        />
      </Card>

      {/* 4. Joint Fine-Tuning */}
      <Card
        testID="body-joints-card"
        title="关节微调"
        right={
          ui().has_nonzero_joints ? (
            <ActionButton
              testID="body-joints-zero"
              label="归零"
              compact
              onPress={() => props.dispatchBody({ op: "zero_pose_joints" })}
            />
          ) : undefined
        }
      >
        <Text style={{ fontSize: 10, color: THEME.textMuted }}>
          点击数值可输入归一化比例（例如 0.237 = 23.7%）。
        </Text>
        <StepperSlider
          testID="body-knee-bend"
          label="屈膝幅度"
          min={0.0}
          max={1.0}
          step={0.05}
          value={pose().knee_bend}
          editable
          gestureKey={editKey()}
          formatValue={(v) => `${(v * 100).toFixed(2)}%`}
          onCommit={(value) => props.dispatchBody({ op: "set_knee_bend", value })}
        />
        <StepperSlider
          testID="body-hip-shift"
          label="重心偏移"
          min={-1.0}
          max={1.0}
          step={0.05}
          value={pose().hip_shift}
          editable
          gestureKey={editKey()}
          formatValue={(v) => `${v >= 0 ? "+" : ""}${(v * 100).toFixed(2)}%`}
          onCommit={(value) => props.dispatchBody({ op: "set_hip_shift", value })}
        />
        <StepperSlider
          testID="body-heel-arch"
          label="高跟足弓"
          min={0.0}
          max={1.0}
          step={0.05}
          value={pose().heel_arch}
          editable
          gestureKey={editKey()}
          formatValue={(v) => `${(v * 100).toFixed(2)}%`}
          onCommit={(value) => props.dispatchBody({ op: "set_heel_arch", value })}
        />
      </Card>

      {props.bodyError && (
        <Text testID="body-error" style={{ fontSize: 10.5, color: THEME.error }}>
          {props.bodyError}
        </Text>
      )}

      {/* 5. Unchanged WearPanel */}
      <WearPanel
        wear={props.snapshot.wear}
        bridgeError={props.wearError}
        dispatch={props.dispatchWear}
      />
    </View>
  );
}
