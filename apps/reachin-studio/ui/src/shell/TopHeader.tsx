import { Text, View } from "nsh";
import { ActionButton } from "../components/Card";
import { Segmented } from "../components/Segmented";
import { builtinMannequinLabel, CAMERA_PRESETS, THEME } from "../theme";
import type { StudioSnapshot } from "../types";

function bodyBadgeLabel(snapshot: StudioSnapshot): string {
  const rc = snapshot.recipe;
  const externalSelected =
    rc.body_mesh_path != null || Boolean(rc.body_mesh_required);
  const hasExternalPath =
    typeof rc.body_mesh_path === "string" && rc.body_mesh_path.trim().length > 0;
  if (externalSelected && !hasExternalPath) return "人台未加载";
  if (snapshot.body_mesh_pending) return "网格更新中…";
  if (snapshot.body_mesh_error) return "人台未加载";
  if (typeof rc.body_mesh_path === "string" && rc.body_mesh_path.length > 0) {
    const parts = rc.body_mesh_path.split(/[\\/]/);
    return parts[parts.length - 1] || "自定义人台";
  }
  return builtinMannequinLabel(rc.pose.mannequin);
}

export function TopHeader(props: {
  snapshot: StudioSnapshot;
  activeCamera: number | null;
  recipeRev: number;
  cameraRev: number;
  statsText: string;
  turntableOn: boolean;
  onSelectCamera: (index: number) => void;
  onResetCamera: () => void;
  onToggleTurntable: () => void;
  onImportBody: () => void;
  onJumpExport: () => void;
}) {
  const denier = () => Math.round(props.snapshot.recipe.textile.denier);

  return (
    <View
      testID="top-header"
      style={{
        flexDirection: "column",
        backgroundColor: THEME.bgPanel,
        borderBottomWidth: 1,
        borderColor: THEME.borderSubtle,
      }}
    >
      {/* Primary toolbar row */}
      <View
        style={{
          minHeight: 44,
          paddingHorizontal: 12,
          paddingVertical: 6,
          flexDirection: "row",
          alignItems: "center",
          justifyContent: "space-between",
          flexWrap: "wrap",
          gap: 8,
        }}
      >
        <View style={{ flexDirection: "row", alignItems: "center", gap: 8 }}>
          <Text
            style={{
              fontSize: 13.5,
              fontWeight: "600",
              color: THEME.textPrimary,
            }}
          >
            ReachinStockings Studio
          </Text>
          <ActionButton
            testID="header-import-body"
            label="导入人台…"
            compact
            onPress={props.onImportBody}
          />
        </View>

        <View style={{ flexDirection: "row", alignItems: "center", gap: 5 }}>
          <Segmented
            testID="header-camera-presets"
            compact
            options={CAMERA_PRESETS.map((vp) => ({
              value: vp.index,
              label: vp.label,
            }))}
            value={props.activeCamera}
            onChange={props.onSelectCamera}
          />
          <ActionButton
            testID="header-reset-camera"
            label="Reset Camera"
            compact
            onPress={props.onResetCamera}
          />
          <ActionButton
            testID="header-turntable"
            label="旋转"
            compact
            active={props.turntableOn}
            onPress={props.onToggleTurntable}
          />
        </View>

        <ActionButton
          testID="header-export-jump"
          label="导出…"
          variant="accent"
          compact
          onPress={props.onJumpExport}
        />
      </View>

      {/* Compact telemetry & status badge strip */}
      <View
        style={{
          paddingHorizontal: 12,
          paddingVertical: 4,
          flexDirection: "row",
          alignItems: "center",
          justifyContent: "space-between",
          gap: 8,
          backgroundColor: THEME.bgCanvas,
          borderTopWidth: 1,
          borderColor: THEME.borderSubtle,
        }}
      >
        <View style={{ flexDirection: "row", alignItems: "center", gap: 8 }}>
          <View
            testID="header-body-badge"
            style={{
              paddingHorizontal: 7,
              paddingVertical: 1.5,
              borderRadius: 5,
              backgroundColor: THEME.bgWell,
              borderWidth: 1,
              borderColor: THEME.borderSubtle,
            }}
          >
            <Text style={{ fontSize: 10.5, color: THEME.textSecondary }}>
              {bodyBadgeLabel(props.snapshot)}
            </Text>
          </View>
          <Text testID="header-stats" style={{ fontSize: 10.5, color: THEME.textMuted }}>
            {props.statsText}
          </Text>
        </View>

        <Text
          testID="header-status-badge"
          style={{ fontSize: 11, fontWeight: "500", color: THEME.bgAccentBorder }}
        >
          {`Denier: ${denier()}D · recipe_rev=${props.recipeRev} · cam_rev=${props.cameraRev}`}
        </Text>
      </View>
    </View>
  );
}
