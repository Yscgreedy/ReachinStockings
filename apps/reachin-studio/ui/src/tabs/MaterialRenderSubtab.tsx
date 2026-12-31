import { Text, View } from "nsh";
import { ActionButton, Card, SwitchRow } from "../components/Card";
import { OpenPbrIrCard } from "../components/KpiStrip";
import { Segmented } from "../components/Segmented";
import { StepperSlider } from "../components/StepperSlider";
import { MaterialPanel } from "../MaterialPanel";
import { THEME } from "../theme";
import type {
  DebugViewMode,
  MaterialCommand,
  MaterialOverrideCommand,
  StudioSnapshot,
  StyleProfile,
} from "../types";

const STYLE_PROFILES: ReadonlyArray<{ value: StyleProfile; label: string }> = [
  { value: "photoreal_pbr", label: "写实 PBR" },
  { value: "stylized_pbr", label: "风格化" },
  { value: "anime_npr", label: "二次元" },
];

const DEBUG_MODES: ReadonlyArray<{ value: DebugViewMode; label: string }> = [
  { value: "shaded", label: "正常" },
  { value: "uv_grid", label: "UV" },
  { value: "quad_wireframe", label: "线框" },
  { value: "gap", label: "间隙" },
  { value: "contact", label: "接触" },
];

const STRAIN_MODES: ReadonlyArray<{ value: DebugViewMode; label: string }> = [
  { value: "hoop_stretch", label: "环向" },
  { value: "axial_stretch", label: "轴向" },
  { value: "shear", label: "剪切" },
  { value: "area_ratio", label: "面积" },
];

export function MaterialRenderSubtab(props: {
  snapshot: StudioSnapshot;
  materialError: string | null;
  dispatchMaterial: (command: MaterialCommand) => void;
  dispatchOverride: (command: MaterialOverrideCommand) => void;
  onOpenHdri: () => void;
}) {
  const style = () => props.snapshot.recipe.style;
  const bundle = () => props.snapshot.bundle;

  return (
    <View testID="material-render-subtab" style={{ flexDirection: "column", gap: 9 }}>
      {/* Covered-bundle scattering experimental preview */}
      <Card testID="render-bundle-card" title="纤维束散射 · 实验预览">
        <SwitchRow
          testID="render-bundle-enabled"
          label="分层反射与透射"
          checked={bundle().enabled}
          onToggle={() =>
            props.dispatchMaterial({ op: "toggle_bundle", filter: false })
          }
        />
        {bundle().enabled && (
          <SwitchRow
            testID="render-bundle-filter"
            label="方向分布过滤"
            checked={bundle().filter}
            onToggle={() =>
              props.dispatchMaterial({ op: "toggle_bundle", filter: true })
            }
          />
        )}
        <Text
          testID="render-bundle-status"
          style={{ fontSize: 11, color: THEME.textMuted }}
        >
          {bundle().label}
        </Text>
        <Text style={{ fontSize: 10, color: THEME.textMuted }}>
          仅影响当前视口。需有效针织坐标，首次构建可能稍慢。
        </Text>
      </Card>

      {/* Style profile, NPR, rim & debug/strain views */}
      <Card testID="render-style-card" title="渲染风格与调试">
        <Segmented
          testID="render-style-profile"
          fullWidth
          options={STYLE_PROFILES.map((p) => ({
            value: p.value,
            label: p.label,
            testID: `render-profile-${p.value}`,
          }))}
          value={style().profile}
          onChange={(profile) =>
            props.dispatchMaterial({ op: "set_style_profile", profile })
          }
        />

        {style().profile === "anime_npr" && (
          <StepperSlider
            testID="render-npr-steps"
            label="色阶数 (NPR)"
            min={2}
            max={8}
            step={1}
            integer
            editable
            value={style().npr_steps}
            formatValue={(v) => `${Math.round(v)}`}
            onCommit={(value) =>
              props.dispatchMaterial({ op: "set_npr_steps", value })
            }
          />
        )}

        <StepperSlider
          testID="render-rim-strength"
          label="轮廓光强度"
          min={0}
          max={1}
          step={0.02}
          editable
          value={style().rim_strength}
          formatValue={(v) => `${Math.round(v * 100)}%`}
          onCommit={(value) =>
            props.dispatchMaterial({ op: "set_rim_strength", value })
          }
        />

        <Text style={{ fontSize: 10.5, fontWeight: "500", color: THEME.textMuted }}>
          调试视图
        </Text>
        <Segmented
          testID="render-debug-view"
          fullWidth
          options={DEBUG_MODES.map((m) => ({
            value: m.value,
            label: m.label,
            testID: `render-debug-${m.value}`,
          }))}
          value={style().debug_view}
          onChange={(mode) =>
            props.dispatchMaterial({ op: "set_debug_view", mode })
          }
        />

        <Text style={{ fontSize: 10.5, fontWeight: "500", color: THEME.textMuted }}>
          织物应变 · 蓝 → 红  0.5× 至 2×  ·  剪切 −1 至 +1
        </Text>
        <Segmented
          testID="render-strain-view"
          fullWidth
          options={STRAIN_MODES.map((m) => ({
            value: m.value,
            label: m.label,
            testID: `render-debug-${m.value}`,
          }))}
          value={style().debug_view}
          onChange={(mode) =>
            props.dispatchMaterial({ op: "set_debug_view", mode })
          }
        />
      </Card>

      {/* Studio optics, post-fx & local HDRI */}
      <Card
        testID="render-postfx-card"
        title="影棚光学与后处理"
        right={
          <View style={{ flexDirection: "row", gap: 4 }}>
            <ActionButton
              testID="render-postfx-on"
              label="开启电影棚效"
              compact
              onPress={() =>
                props.dispatchMaterial({ op: "set_movie_post_fx", enabled: true })
              }
            />
            <ActionButton
              testID="render-postfx-off"
              label="关闭后处理"
              compact
              onPress={() =>
                props.dispatchMaterial({ op: "set_movie_post_fx", enabled: false })
              }
            />
          </View>
        }
      >
        <StepperSlider
          testID="render-macro-dof"
          label="微距浅景深"
          min={0}
          max={1}
          step={0.05}
          editable
          value={style().macro_dof ?? 0}
          formatValue={(v) => `${Math.round(v * 100)}%`}
          onCommit={(value) =>
            props.dispatchMaterial({ op: "set_macro_dof", value })
          }
        />
        <StepperSlider
          testID="render-bloom"
          label="高光柔辉"
          min={0}
          max={1}
          step={0.05}
          editable
          value={style().bloom_strength ?? 0}
          formatValue={(v) => `${Math.round(v * 100)}%`}
          onCommit={(value) =>
            props.dispatchMaterial({ op: "set_bloom_strength", value })
          }
        />
        <StepperSlider
          testID="render-flyaway-fuzz"
          label="轮廓飞毛"
          min={0}
          max={1}
          step={0.05}
          editable
          value={style().flyaway_fuzz ?? 0}
          formatValue={(v) => `${Math.round(v * 100)}%`}
          onCommit={(value) =>
            props.dispatchMaterial({ op: "set_flyaway_fuzz", value })
          }
        />

        <View
          style={{
            flexDirection: "row",
            alignItems: "center",
            justifyContent: "space-between",
            gap: 6,
          }}
        >
          <View style={{ flexDirection: "row", gap: 4 }}>
            <ActionButton
              testID="render-hdri-load"
              label="加载 HDRI"
              compact
              onPress={props.onOpenHdri}
            />
            <ActionButton
              testID="render-hdri-clear"
              label="恢复内置"
              compact
              onPress={() => props.dispatchMaterial({ op: "clear_local_hdri" })}
            />
          </View>
          <Text
            testID="render-hdri-name"
            style={{ fontSize: 10.5, fontWeight: "500", color: THEME.textMuted }}
          >
            {props.snapshot.hdri_name ?? "内置程序化影棚 IBL"}
          </Text>
        </View>

        {props.snapshot.hdri_name !== null && (
          <View style={{ flexDirection: "column", gap: 6 }}>
            <StepperSlider
              testID="render-hdri-rotation"
              label="HDRI 旋转"
              min={0}
              max={360}
              step={15}
              editable
              value={style().env_hdri_rotation_deg ?? 0}
              formatValue={(v) => `${Math.round(v)}°`}
              onCommit={(deg) =>
                props.dispatchMaterial({ op: "set_hdri_rotation", deg })
              }
            />
            <StepperSlider
              testID="render-hdri-exposure"
              label="HDRI 曝光"
              min={0.25}
              max={3.0}
              step={0.05}
              editable
              value={style().env_hdri_exposure ?? 1.0}
              formatValue={(v) => `${v.toFixed(2)}×`}
              onCommit={(value) =>
                props.dispatchMaterial({ op: "set_hdri_exposure", value })
              }
            />
          </View>
        )}

        <Text style={{ fontSize: 10, color: THEME.textMuted }}>
          HDRI 为本地预览，不随配方导出；支持 8MP、128MiB 以内 RGBE/PFM
        </Text>
      </Card>

      {/* Preserved #429/#431 precision OpenPBR override panel (100% untouched) */}
      <MaterialPanel
        textile={props.snapshot.recipe.textile}
        effective={props.snapshot.openpbr}
        error={props.materialError}
        dispatch={props.dispatchOverride}
      />

      {/* Read-only OpenPBR 1.39 IR summary */}
      <OpenPbrIrCard openpbr={props.snapshot.openpbr} />
    </View>
  );
}
