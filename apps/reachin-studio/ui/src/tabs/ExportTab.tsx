import { Text, View } from "nsh";
import { Button, Input } from "nsh/base";
import { ActionButton, Card, SwitchRow } from "../components/Card";
import { Segmented } from "../components/Segmented";
import { THEME } from "../theme";
import type {
  ExportCommand,
  ExportFitBasis,
  NormalConvention,
  RenderBudgetPreset,
  RenderTriangleBudgetSnapshot,
  StudioSnapshot,
} from "../types";

const AMBER_WARNING = "#e3b36f";
const EXPORTING_DIM_BG = "#4d457c";

const NORMAL_OPTIONS: ReadonlyArray<{
  value: NormalConvention;
  label: string;
  testID: string;
}> = [
  { value: "direct_x", label: "DirectX (UE5)", testID: "export-normal-direct_x" },
  { value: "open_g_l", label: "OpenGL (Blender)", testID: "export-normal-open_g_l" },
];

const FIT_BASIS_OPTIONS: ReadonlyArray<{
  value: ExportFitBasis;
  label: string;
  testID: string;
}> = [
  { value: "preview_shape", label: "按预览形状", testID: "export-fit-preview_shape" },
  { value: "target_neutral", label: "匹配原人台", testID: "export-fit-target_neutral" },
];

const OPTICS_OPTIONS: ReadonlyArray<{
  value: "static" | "optics_v1";
  label: string;
  testID: string;
}> = [
  { value: "static", label: "静态（默认）", testID: "export-optics-static" },
  { value: "optics_v1", label: "Optics V1", testID: "export-optics-v1" },
];

const TOPOLOGY_OPTIONS: ReadonlyArray<{
  value: "warn" | "strict";
  label: string;
  testID: string;
}> = [
  { value: "warn", label: "保留选定几何 / 提示", testID: "export-topology-warn" },
  { value: "strict", label: "严格（不符拒绝）", testID: "export-topology-strict" },
];

const BUDGET_PRESETS: ReadonlyArray<{
  value: RenderBudgetPreset;
  label: string;
  testID: string;
}> = [
  { value: "off", label: "关闭", testID: "export-budget-off" },
  { value: "original", label: "原始", testID: "export-budget-original" },
  { value: "fourfold", label: "4×", testID: "export-budget-fourfold" },
  { value: "sixteenfold", label: "16×", testID: "export-budget-sixteenfold" },
];

function budgetPresetValue(
  budget: RenderTriangleBudgetSnapshot | null | undefined,
): RenderBudgetPreset | null {
  if (!budget) return "off";
  switch (budget.mode) {
    case "original":
      return "original";
    case "4x":
      return "fourfold";
    case "16x":
      return "sixteenfold";
    case "custom":
      return null;
  }
}

function RenderBudgetControls(props: {
  snapshot: StudioSnapshot;
  dispatchExport: (command: ExportCommand) => void;
}) {
  const ui = () => props.snapshot.export_ui;
  const activePreset = () =>
    budgetPresetValue(props.snapshot.recipe.export.render_triangle_budget);

  return (
    <View testID="export-budget-controls" style={{ flexDirection: "column", gap: 5 }}>
      <Text style={{ fontSize: 10.5, color: THEME.textMuted }}>静态 LOD0 面数预算</Text>
      <Segmented
        testID="export-budget-preset-seg"
        fullWidth
        options={BUDGET_PRESETS}
        value={activePreset()}
        onChange={(preset) =>
          props.dispatchExport({ op: "set_render_budget_preset", preset })
        }
      />

      <View style={{ flexDirection: "row", alignItems: "center", gap: 5 }}>
        <View style={{ flex: 1 }}>
          <Input
            testID="export-budget-input"
            accessibilityLabel="自定义 LOD0 三角面数"
            value={props.snapshot.render_budget_target}
            maxLength={16}
            autoCorrect={false}
            autoCapitalize="none"
            onChange={({ value }) =>
              props.dispatchExport({ op: "set_render_budget_target", text: value })
            }
            onSubmit={({ text }) =>
              props.dispatchExport({ op: "apply_custom_render_budget", text })
            }
            style={{
              height: 26,
              paddingHorizontal: 5,
              borderRadius: 5,
              backgroundColor: THEME.bgWell,
              borderWidth: 1,
              borderColor: THEME.borderSubtle,
              fontSize: 11,
              color: THEME.textPrimary,
            }}
          />
        </View>
        <ActionButton
          testID="export-budget-apply"
          label="应用自定义"
          active={ui().is_custom_render_budget}
          onPress={() =>
            props.dispatchExport({
              op: "apply_custom_render_budget",
              text: props.snapshot.render_budget_target,
            })
          }
        />
      </View>

      <Text
        testID="export-budget-current"
        style={{ fontSize: 10.5, color: THEME.textSecondary }}
      >
        {`当前已应用：${ui().render_budget_label}`}
      </Text>

      {props.snapshot.render_budget_error && (
        <Text
          testID="export-budget-error"
          style={{ fontSize: 10.5, color: AMBER_WARNING }}
        >
          {props.snapshot.render_budget_error}
        </Text>
      )}

      <Text style={{ fontSize: 10.5, color: THEME.textMuted }}>
        仅导出整套袜体的 LOD0 三角面（不含人台与配饰）。自定义输入 1–131072；是否可达以实际导出网格及回执为准。
      </Text>
      <Text style={{ fontSize: 10.5, color: THEME.textMuted }}>
        实时预览、原始拟合、贴图、低阶 LOD 与动态解算不变；线性细分不恢复曲率或保证拟真质量。
      </Text>
    </View>
  );
}

export function ExportTab(props: {
  snapshot: StudioSnapshot;
  exportError: string | null;
  dispatchExport: (command: ExportCommand) => void;
  onOpenExportFolder: () => void;
  onOpenRecipe: () => void;
  onSaveRecipe: () => void;
  onOpenFrozenProduct: () => void;
}) {
  const exp = () => props.snapshot.recipe.export;
  const ui = () => props.snapshot.export_ui;
  const fitBasis = (): ExportFitBasis => exp().fit_basis ?? "preview_shape";
  const opticsOn = () => Boolean(exp().optics_v1);
  const weightedSheen = () => Boolean(exp().gltf_weighted_sheen);
  const strictTopology = () => Boolean(exp().require_style_topology);
  const displayScene = () => Boolean(exp().display_scene);

  return (
    <View testID="export-tab" style={{ flexDirection: "column", gap: 10 }}>
      {/* 1. Engineering Asset Export */}
      <Card testID="export-package-card" title="工程资产导出">
        <Text style={{ fontSize: 10.5, color: THEME.textMuted }}>
          包含蒙皮 GLB、SubD OBJ、OpenPBR 1.39 (.mtlx)、全套 PBR 贴图及 UE5 / Blender / Unity / Godot 模板。
        </Text>

        <Text style={{ fontSize: 10.5, color: THEME.textMuted }}>法线规范</Text>
        <Segmented
          testID="export-normal-seg"
          fullWidth
          options={NORMAL_OPTIONS}
          value={exp().normal_convention}
          onChange={(convention) =>
            props.dispatchExport({ op: "set_normal_convention", convention })
          }
        />

        <Text style={{ fontSize: 10.5, color: THEME.textMuted }}>导出贴合基准</Text>
        <Segmented
          testID="export-fit-basis-seg"
          fullWidth
          options={FIT_BASIS_OPTIONS}
          value={fitBasis()}
          onChange={(basis) =>
            props.dispatchExport({ op: "set_fit_basis", basis })
          }
        />
        <Text style={{ fontSize: 10.5, color: THEME.textMuted }}>
          匹配原人台：导出时关闭解析压痕，预览和设计配方不变。仍需在目标体与姿态中检查穿插。
        </Text>

        <Text style={{ fontSize: 10.5, color: THEME.textMuted }}>贴图分辨率</Text>
        <Segmented
          testID="export-resolution-seg"
          fullWidth
          options={ui().resolutions.map((resolution) => ({
            value: resolution,
            label: `${resolution}`,
            testID: `export-res-${resolution}`,
          }))}
          value={exp().macro_resolution}
          onChange={(resolution) =>
            props.dispatchExport({ op: "set_macro_resolution", resolution })
          }
        />

        <Text style={{ fontSize: 10.5, color: THEME.textMuted }}>透明度方案</Text>
        <Segmented
          testID="export-optics-seg"
          fullWidth
          options={OPTICS_OPTIONS}
          value={opticsOn() ? "optics_v1" : "static"}
          onChange={(mode) =>
            props.dispatchExport({
              op: "set_optics_v1",
              enabled: mode === "optics_v1",
            })
          }
        />
        <Text
          testID="export-optics-hint"
          style={{
            fontSize: 10.5,
            color: props.snapshot.optics_resolution_valid
              ? THEME.textMuted
              : AMBER_WARNING,
          }}
        >
          {props.snapshot.optics_export_hint}
        </Text>

        <SwitchRow
          testID="export-weighted-sheen"
          label="GLB 绒光按权重"
          checked={weightedSheen()}
          onToggle={() =>
            props.dispatchExport({
              op: "set_gltf_weighted_sheen",
              enabled: !weightedSheen(),
            })
          }
        />
        <Text style={{ fontSize: 10.5, color: THEME.textMuted }}>
          关闭沿用旧版 GLB；开启时将纱线丝光权重计入 glTF 绒光颜色。贴图、MaterialX 和 Blender 配套导入脚本不变。
        </Text>

        <RenderBudgetControls
          snapshot={props.snapshot}
          dispatchExport={props.dispatchExport}
        />

        <Text style={{ fontSize: 10.5, color: THEME.textMuted }}>版型拓扑校验</Text>
        <Segmented
          testID="export-topology-seg"
          fullWidth
          options={TOPOLOGY_OPTIONS}
          value={strictTopology() ? "strict" : "warn"}
          onChange={(mode) =>
            props.dispatchExport({
              op: "set_require_style_topology",
              strict: mode === "strict",
            })
          }
        />

        <SwitchRow
          testID="export-display-scene"
          label="附导出展示姿势与镜头"
          checked={displayScene()}
          onToggle={() =>
            props.dispatchExport({
              op: "set_display_scene",
              enabled: !displayScene(),
            })
          }
        />
        <Text style={{ fontSize: 10.5, color: THEME.textMuted }}>
          另存静态姿势与当前镜头，不改变工程 GLB。人台不随包导出，布光仅作记录，不含动态解算。
        </Text>

        <Button
          testID="export-package-btn"
          disabled={props.snapshot.exporting}
          onPress={() => {
            if (!props.snapshot.exporting) {
              props.onOpenExportFolder();
            }
          }}
          style={{
            height: 36,
            width: "100%",
            borderRadius: 7,
            backgroundColor: props.snapshot.exporting
              ? EXPORTING_DIM_BG
              : THEME.bgAccent,
            alignItems: "center",
            justifyContent: "center",
          }}
          activeStyle={{ opacity: 0.82 }}
        >
          <Text
            style={{
              fontSize: 12,
              fontWeight: "600",
              color: THEME.textWhite,
            }}
          >
            {props.snapshot.exporting ? "正在导出…" : "导出 GLB + PBR 资产包…"}
          </Text>
        </Button>

        <Text
          testID="export-status"
          style={{ fontSize: 10.5, color: THEME.textSecondary }}
        >
          {props.snapshot.export_status}
        </Text>
      </Card>

      {/* 2. Recipe Files & Frozen Product Copy (#426) */}
      <Card
        testID="export-recipe-card"
        title="配方文件 (.rsk.json)"
        right={
          ui().frozen_recipe_copy ? (
            <Text
              testID="export-frozen-badge"
              style={{ fontSize: 10, fontWeight: "600", color: AMBER_WARNING }}
            >
              冻结副本（仅新存）
            </Text>
          ) : undefined
        }
      >
        <View style={{ flexDirection: "row", gap: 6 }}>
          <Button
            testID="export-open-recipe-btn"
            onPress={props.onOpenRecipe}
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
              打开配方…
            </Text>
          </Button>
          <Button
            testID="export-save-recipe-btn"
            onPress={props.onSaveRecipe}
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
              保存配方…
            </Text>
          </Button>
        </View>

        <Button
          testID="export-open-frozen-btn"
          onPress={props.onOpenFrozenProduct}
          style={{
            alignItems: "center",
            justifyContent: "center",
            paddingVertical: 6,
            borderRadius: 6,
            backgroundColor: THEME.bgHover,
            borderWidth: 1,
            borderColor: ui().frozen_recipe_copy
              ? AMBER_WARNING
              : THEME.borderSubtle,
          }}
          activeStyle={{ opacity: 0.78 }}
        >
          <Text style={{ fontSize: 11, fontWeight: "500", color: THEME.textPrimary }}>
            导入冻结产品为编辑副本…
          </Text>
        </Button>

        <Text
          testID="export-frozen-note"
          style={{
            fontSize: 10.5,
            color: ui().frozen_recipe_copy
              ? AMBER_WARNING
              : THEME.textSecondary,
          }}
        >
          冻结快照只读；保存为新配方，再打开配方即可恢复普通保存。
        </Text>
      </Card>

      {/* 3. Mesh Budget Summary */}
      <Card
        testID="export-stats-card"
        title="模型面数预算"
        right={
          <Text style={{ fontSize: 10, fontWeight: "600", color: THEME.bgAccent }}>
            OpenPBR 1.39
          </Text>
        }
      >
        <Text
          testID="export-stats-detail"
          style={{ fontSize: 10.5, color: THEME.textSecondary }}
        >
          {props.snapshot.stats_detail}
        </Text>
      </Card>

      {props.exportError && !props.snapshot.render_budget_error && (
        <Text testID="export-error" style={{ fontSize: 10.5, color: THEME.error }}>
          {props.exportError}
        </Text>
      )}
    </View>
  );
}
