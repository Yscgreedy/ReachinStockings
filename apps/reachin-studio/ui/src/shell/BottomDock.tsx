import { Text, View } from "nsh";
import { ActionButton } from "../components/Card";
import { Segmented } from "../components/Segmented";
import { LIGHTING_OPTIONS, POSE_OPTIONS, THEME } from "../theme";
import type { PosePreset, SceneLighting } from "../types";

export function BottomDock(props: {
  pose: PosePreset;
  animateWalk: boolean;
  lighting: SceneLighting;
  onSelectPose: (preset: PosePreset) => void;
  onToggleWalk: () => void;
  onSelectLighting: (lighting: SceneLighting) => void;
}) {
  return (
    <View testID="bottom-dock" style={{ flexDirection: "column" }}>
      <View
        style={{
          minHeight: 42,
          paddingHorizontal: 12,
          paddingVertical: 5,
          flexDirection: "row",
          alignItems: "center",
          justifyContent: "space-between",
          flexWrap: "wrap",
          gap: 8,
          backgroundColor: THEME.bgPanel,
          borderTopWidth: 1,
          borderColor: THEME.borderSubtle,
        }}
      >
        <View
          style={{
            flexDirection: "row",
            alignItems: "center",
            flexWrap: "wrap",
            gap: 6,
          }}
        >
          <Text style={{ fontSize: 10.5, fontWeight: "500", color: THEME.textMuted }}>
            姿势
          </Text>
          <Segmented
            testID="dock-pose-segmented"
            compact
            wrap
            options={POSE_OPTIONS.map((p) => ({
              value: p.value,
              label: p.label,
              testID: `dock-pose-${p.value}`,
            }))}
            value={props.animateWalk ? null : props.pose}
            onChange={props.onSelectPose}
          />
          <ActionButton
            testID="dock-walk-toggle"
            label="行走"
            compact
            active={props.animateWalk}
            onPress={props.onToggleWalk}
          />
        </View>

        <View
          style={{
            flexDirection: "row",
            alignItems: "center",
            flexWrap: "wrap",
            gap: 6,
          }}
        >
          <Text style={{ fontSize: 10.5, fontWeight: "500", color: THEME.textMuted }}>
            灯光
          </Text>
          <Segmented
            testID="dock-lighting-segmented"
            compact
            wrap
            options={LIGHTING_OPTIONS.map((l) => ({
              value: l.value,
              label: l.label,
              testID: `dock-light-${l.value}`,
            }))}
            value={props.lighting}
            onChange={props.onSelectLighting}
          />
        </View>
      </View>

      <View
        testID="shortcut-footer"
        style={{
          height: 22,
          paddingHorizontal: 12,
          flexDirection: "row",
          alignItems: "center",
          backgroundColor: THEME.bgCanvas,
          borderTopWidth: 1,
          borderColor: THEME.borderSubtle,
        }}
      >
        <Text style={{ fontSize: 10, color: THEME.textMuted }}>
          拖动旋转 · Shift+拖动平移 · 滚轮缩放 · R 重置视角 · P 切换姿势 · Space 行走 · 1/2/3 风格 · W 线框
        </Text>
      </View>
    </View>
  );
}
