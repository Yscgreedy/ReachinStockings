import { Text, View } from "nsh";
import { YarnCrossSectionCanvas } from "../components/CanvasChart";
import { ActionButton, Card } from "../components/Card";
import { Segmented } from "../components/Segmented";
import { StepperSlider } from "../components/StepperSlider";
import { THEME } from "../theme";
import type {
  Covering,
  FabricSource,
  MaterialCommand,
  DeferredDraftControls,
  StudioSnapshot,
  YarnCrossSectionData,
  YarnUnit,
} from "../types";
import {
  YarnCoverProcessCard,
  YarnExpertConstantsCard,
} from "./MaterialYarnCoverCards";

const COVERING_OPTIONS: ReadonlyArray<{ value: Covering; label: string }> = [
  { value: "Plain", label: "无包覆" },
  { value: "SCY", label: "SCY" },
  { value: "DCY", label: "DCY" },
  { value: "ACY", label: "ACY" },
];

const COMP_LABELS = ["主纱 / 芯丝", "外包丝 1", "外包丝 2"] as const;
const POLYMER_ROW_1 = ["PU", "PA66", "PA6", "PA"] as const;
const POLYMER_ROW_2 = ["PET", "Silk", "Cotton"] as const;
const ALL_POLYMERS: readonly string[] = [...POLYMER_ROW_1, ...POLYMER_ROW_2];

const UNIT_OPTIONS: ReadonlyArray<{ value: YarnUnit; label: string }> = [
  { value: "D", label: "D" },
  { value: "dtex", label: "dtex" },
];

const SOURCE_OPTIONS: ReadonlyArray<{ value: FabricSource; label: string }> = [
  { value: "nominal", label: "标称 (自动耦合力学)" },
  { value: "measured", label: "实测 (锁定标定曲线)" },
];

const NEEDLE_PRESETS: ReadonlyArray<{ value: number | null; label: string; id: string }> = [
  { value: null, label: "无", id: "none" },
  { value: 200, label: "200", id: "200" },
  { value: 400, label: "400", id: "400" },
  { value: 600, label: "600", id: "600" },
  { value: 800, label: "800", id: "800" },
  { value: 1000, label: "1000", id: "1000" },
];

const CYLINDER_PRESETS: ReadonlyArray<{ value: number | null; label: string; id: string }> = [
  { value: null, label: "无", id: "none" },
  { value: 3.5, label: '3.5"', id: "3_5" },
  { value: 3.75, label: '3.75"', id: "3_75" },
  { value: 4.0, label: '4"', id: "4" },
  { value: 4.5, label: '4.5"', id: "4_5" },
];

function parseField(text: string | undefined, fallback: number): number {
  if (!text) return fallback;
  const n = Number(text.trim());
  return Number.isFinite(n) ? n : fallback;
}

function parseOptionalInt(text: string | undefined): number | null {
  if (!text || text.trim() === "") return null;
  const n = Number(text.trim());
  return Number.isFinite(n) && n >= 1 ? Math.round(n) : null;
}

function parseOptionalFloat(text: string | undefined): number | null {
  if (!text || text.trim() === "") return null;
  const n = Number(text.trim());
  return Number.isFinite(n) ? n : null;
}

export function MaterialYarnSubtab(props: {
  snapshot: StudioSnapshot;
  yarnCrossSection: YarnCrossSectionData;
  activeComp: number;
  onSelectComp: (index: number) => void;
  expertMode: boolean;
  dispatchMaterial: (command: MaterialCommand) => boolean;
  deferred: DeferredDraftControls;
}) {
  const draft = () => props.snapshot.industrial_draft;
  const ui = () => props.snapshot.industrial_ui;
  const compIdx = () =>
    props.activeComp < ui().covering_count ? props.activeComp : 0;
  const activeYarn = () => draft().yarns[compIdx()];
  const isCustomMaterial = () => {
    const mat = activeYarn().material;
    return mat.length > 0 && !ALL_POLYMERS.includes(mat);
  };

  const currentNeedles = () => parseOptionalInt(draft().fabric[5]);
  const currentCylinder = () => parseOptionalFloat(draft().fabric[6]);
  const needleSliderVal = () => currentNeedles() ?? 0;

  return (
    <View testID="material-yarn-subtab" style={{ flexDirection: "column", gap: 9 }}>
      <YarnCrossSectionCanvas data={props.yarnCrossSection} />

      {/* Covering & Component Editor */}
      <Card testID="yarn-covering-card" title="包覆与组分纱线">
        <Segmented
          testID="yarn-covering-segmented"
          fullWidth
          options={COVERING_OPTIONS.map((c) => ({
            value: c.value,
            label: c.label,
            testID: `yarn-covering-${c.value}`,
          }))}
          value={draft().covering}
          onChange={(covering) =>
            props.dispatchMaterial({ op: "set_covering", covering })
          }
        />

        {ui().covering_count > 1 && (
          <Segmented
            testID="yarn-comp-tabs"
            fullWidth
            options={COMP_LABELS.slice(0, ui().covering_count).map((label, i) => ({
              value: i,
              label,
              testID: `yarn-comp-tab-${i}`,
            }))}
            value={compIdx()}
            onChange={(i) => props.onSelectComp(i)}
          />
        )}

        <View
          style={{
            flexDirection: "row",
            alignItems: "center",
            justifyContent: "space-between",
            gap: 6,
          }}
        >
          <Text style={{ fontSize: 10.5, fontWeight: "500", color: THEME.textMuted }}>
            聚合物 / 材质（影响 IOR、粗糙度与绒光）
          </Text>
          <Segmented
            testID="yarn-unit-segmented"
            compact
            options={UNIT_OPTIONS.map((u) => ({
              value: u.value,
              label: u.label,
              testID: `yarn-unit-${u.value}`,
            }))}
            value={activeYarn().unit}
            onChange={(unit) =>
              props.dispatchMaterial({
                op: "switch_yarn_unit",
                index: compIdx(),
                unit,
              })
            }
          />
        </View>

        <Segmented
          fullWidth
          options={POLYMER_ROW_1.map((mat) => ({
            value: mat,
            label: mat,
            testID: `yarn-mat-${mat}`,
          }))}
          value={activeYarn().material}
          onChange={(material) =>
            props.dispatchMaterial({
              op: "set_yarn_material",
              index: compIdx(),
              material,
            })
          }
        />
        <Segmented
          fullWidth
          options={POLYMER_ROW_2.map((mat) => ({
            value: mat,
            label: mat,
            testID: `yarn-mat-${mat}`,
          }))}
          value={activeYarn().material}
          onChange={(material) =>
            props.dispatchMaterial({
              op: "set_yarn_material",
              index: compIdx(),
              material,
            })
          }
        />

        {isCustomMaterial() && (
          <Text
            testID="yarn-custom-material"
            style={{ fontSize: 10.5, color: THEME.textMuted }}
          >
            {`自定义材料：${activeYarn().material}`}
          </Text>
        )}

        <StepperSlider
          testID="yarn-density"
          label="线密度"
          min={5}
          max={120}
          step={1}
          editable
          value={ui().component_densities[compIdx()] ?? parseField(activeYarn().density, 5)}
          gestureKey={JSON.stringify([draft().covering, compIdx(), activeYarn().unit])}
          formatValue={(v) =>
            activeYarn().unit === "D" ? `${Math.round(v)}D` : `${Math.round(v)}tx`
          }
          onCommit={(value) =>
            props.dispatchMaterial({
              op: "set_yarn_density",
              index: compIdx(),
              value,
            })
          }
        />

        <StepperSlider
          testID="yarn-filaments"
          label="单丝数 F"
          min={1}
          max={96}
          step={1}
          integer
          editable
          clampTyped
          value={parseField(activeYarn().filaments, 1)}
          gestureKey={JSON.stringify([draft().covering, compIdx(), activeYarn().unit])}
          formatValue={(v) => `${Math.round(v)}F`}
          onCommit={(value) =>
            props.dispatchMaterial({
              op: "set_yarn_filaments",
              index: compIdx(),
              value: Math.round(value),
            })
          }
        />

        <Text
          testID="yarn-comp-summary"
          style={{ fontSize: 10.5, color: THEME.textSecondary }}
        >
          {ui().component_summaries[compIdx()] ?? ""}
        </Text>
      </Card>

      {/* Covering Process Card */}
      {draft().covering !== "Plain" && (
        <YarnCoverProcessCard
          draft={draft()}
          dispatchMaterial={props.dispatchMaterial}
        />
      )}

      {/* Relaxed Fabric & Density Card */}
      <Card testID="yarn-fabric-card" title="松弛态织物与密度">
        <Segmented
          testID="yarn-source-segmented"
          fullWidth
          options={SOURCE_OPTIONS.map((s) => ({
            value: s.value,
            label: s.label,
            testID: `yarn-source-${s.value}`,
          }))}
          value={draft().source}
          onChange={(source) =>
            props.dispatchMaterial({ op: "set_fabric_source", source })
          }
        />

        {/* 2 DEFERRED sliders: stage while dragging, commit once on release/submit */}
        <StepperSlider
          testID="yarn-fabric-circumference"
          label="松弛周长 mm"
          min={100}
          max={360}
          step={5}
          editable
          value={parseField(draft().fabric[0], 240)}
          formatValue={(v) => `${Math.round(v)}mm`}
          onStage={(value, begin) =>
            props.deferred.stage("fabric-circumference", { op: "stage_fabric_deferred", index: 0, value }, begin)
          }
          onStageCommit={() => props.deferred.commit("fabric-circumference")}
          onStageCancel={() => props.deferred.cancel("fabric-circumference")}
        />
        <StepperSlider
          testID="yarn-fabric-length"
          label="松弛长度 mm"
          min={300}
          max={1000}
          step={10}
          editable
          value={parseField(draft().fabric[1], 600)}
          formatValue={(v) => `${Math.round(v)}mm`}
          onStage={(value, begin) =>
            props.deferred.stage("fabric-length", { op: "stage_fabric_deferred", index: 1, value }, begin)
          }
          onStageCommit={() => props.deferred.commit("fabric-length")}
          onStageCancel={() => props.deferred.cancel("fabric-length")}
        />

        {/* 3 live fabric density sliders */}
        <StepperSlider
          testID="yarn-fabric-wales"
          label="纵行数 / cm"
          min={0.5}
          max={80}
          step={0.5}
          editable
          value={parseField(draft().fabric[2], 20)}
          formatValue={(v) => (v < 3 ? v.toFixed(2) : v.toFixed(1))}
          onCommit={(value) =>
            props.dispatchMaterial({ op: "set_fabric_param", index: 2, value })
          }
        />
        <StepperSlider
          testID="yarn-fabric-courses"
          label="横列数 / cm"
          min={0.3}
          max={100}
          step={0.5}
          editable
          value={parseField(draft().fabric[3], 36)}
          formatValue={(v) => (v < 3 ? v.toFixed(2) : v.toFixed(1))}
          onCommit={(value) =>
            props.dispatchMaterial({ op: "set_fabric_param", index: 3, value })
          }
        />
        <StepperSlider
          testID="yarn-fabric-loop"
          label="线圈长度 mm"
          min={0.8}
          max={20}
          step={0.1}
          editable
          value={parseField(draft().fabric[4], 1.8)}
          formatValue={(v) => `${v.toFixed(1)} mm`}
          onCommit={(value) =>
            props.dispatchMaterial({ op: "set_fabric_param", index: 4, value })
          }
        />

        <View style={{ flexDirection: "row", gap: 6, paddingTop: 2 }}>
          <ActionButton
            testID="yarn-apply-sample"
            label="填入标称示例"
            onPress={() => props.dispatchMaterial({ op: "apply_industrial_sample" })}
          />
          <ActionButton
            testID="yarn-reset-default"
            label="恢复织法默认"
            onPress={() =>
              props.dispatchMaterial({ op: "reset_industrial_weave_default" })
            }
          />
        </View>
      </Card>

      {/* Knitting Machine Metadata Card */}
      <Card
        testID="yarn-machine-card"
        title="针织机元数据"
        right={
          ui().has_needle_count ? (
            <ActionButton
              testID="yarn-sync-wales"
              label="按针数同步纵密"
              compact
              onPress={() =>
                props.dispatchMaterial({ op: "sync_wales_from_machine" })
              }
            />
          ) : undefined
        }
      >
        <Text style={{ fontSize: 10.5, fontWeight: "500", color: THEME.textMuted }}>
          总针数
        </Text>
        <View style={{ flexDirection: "row", gap: 3 }}>
          {NEEDLE_PRESETS.map((preset) => (
            <View style={{ flex: 1 }}>
              <ActionButton
                testID={`yarn-needle-preset-${preset.id}`}
                label={preset.label}
                compact
                active={currentNeedles() === preset.value}
                onPress={() =>
                  props.dispatchMaterial({
                    op: "set_machine_needles",
                    count: preset.value,
                  })
                }
              />
            </View>
          ))}
        </View>
        <StepperSlider
          testID="yarn-machine-needles"
          label="精确总针数"
          min={0}
          max={1000}
          step={20}
          integer
          editable
          value={needleSliderVal()}
          formatValue={(v) => (v < 1 ? "未设置" : `${Math.round(v)} 针`)}
          onCommit={(v) =>
            props.dispatchMaterial({
              op: "set_machine_needles",
              count: v < 1 ? null : Math.round(v),
            })
          }
        />

        <Text style={{ fontSize: 10.5, fontWeight: "500", color: THEME.textMuted }}>
          针筒直径 in
        </Text>
        <View style={{ flexDirection: "row", gap: 3 }}>
          {CYLINDER_PRESETS.map((preset) => (
            <View style={{ flex: 1 }}>
              <ActionButton
                testID={`yarn-cylinder-preset-${preset.id}`}
                label={preset.label}
                compact
                active={
                  preset.value === null
                    ? currentCylinder() === null
                    : currentCylinder() !== null &&
                      Math.abs((currentCylinder() as number) - preset.value) < 1e-4
                }
                onPress={() =>
                  props.dispatchMaterial({
                    op: "set_machine_cylinder",
                    diameter_in: preset.value,
                  })
                }
              />
            </View>
          ))}
        </View>

        <View
          style={{
            flexDirection: "row",
            alignItems: "center",
            justifyContent: "space-between",
          }}
        >
          <Text style={{ fontSize: 10.5, color: THEME.textMuted }}>
            推导机号 / 理论纵密
          </Text>
          <Text
            testID="yarn-machine-gauge"
            style={{ fontSize: 10.5, fontWeight: "500", color: THEME.textPrimary }}
          >
            {ui().machine_gauge_label}
          </Text>
        </View>
      </Card>

      {/* Expert Mode: Covering Physical Constants */}
      {props.expertMode && draft().covering !== "Plain" && (
        <YarnExpertConstantsCard
          draft={draft()}
          dispatchMaterial={props.dispatchMaterial}
        />
      )}
    </View>
  );
}
