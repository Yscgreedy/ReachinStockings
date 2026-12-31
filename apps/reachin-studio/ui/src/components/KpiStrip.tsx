import { Text, View } from "nsh";
import { THEME } from "../theme";
import type { MetricKpiSnapshot, OpenPbrSnapshot } from "../types";
import { Card } from "./Card";

function KpiPill(props: { testID: string; label: string; value: string }) {
  return (
    <View
      testID={props.testID}
      style={{
        flex: 1,
        flexDirection: "column",
        alignItems: "center",
        gap: 1,
        paddingHorizontal: 6,
        paddingVertical: 4.5,
        borderRadius: 6,
        backgroundColor: THEME.bgWell,
        borderWidth: 1,
        borderColor: THEME.borderSubtle,
      }}
    >
      <Text style={{ fontSize: 9.5, color: THEME.textMuted }}>{props.label}</Text>
      <Text
        testID={`${props.testID}-value`}
        style={{ fontSize: 10.5, fontWeight: "600", color: THEME.textPrimary }}
      >
        {props.value}
      </Text>
    </View>
  );
}

/** Persistent 5-pill physical/optical KPI strip derived 100% in Rust (`snapshot.kpi`). */
export function MetricKpiStrip(props: { kpi: MetricKpiSnapshot }) {
  return (
    <View
      testID="metric-kpi-strip"
      style={{ flexDirection: "row", width: "100%", gap: 5 }}
    >
      <KpiPill
        testID="kpi-denier"
        label="成纱 D"
        value={props.kpi.finished_denier_label}
      />
      <KpiPill
        testID="kpi-dpf"
        label="DPF"
        value={props.kpi.outer_dpf_label}
      />
      <KpiPill
        testID="kpi-gsm"
        label="克重"
        value={props.kpi.areal_density_label}
      />
      <KpiPill
        testID="kpi-cover-factor"
        label="紧度 K"
        value={props.kpi.cover_factor_label}
      />
      <KpiPill
        testID="kpi-ior"
        label="IOR"
        value={props.kpi.specular_ior_label}
      />
    </View>
  );
}

function IrRow(props: { testID: string; label: string; value: string }) {
  return (
    <View
      testID={props.testID}
      style={{
        flexDirection: "row",
        alignItems: "center",
        justifyContent: "space-between",
        paddingVertical: 1.5,
      }}
    >
      <Text style={{ fontSize: 10.5, color: THEME.textMuted }}>{props.label}</Text>
      <Text
        testID={`${props.testID}-value`}
        style={{ fontSize: 10.5, fontWeight: "500", color: THEME.textPrimary }}
      >
        {props.value}
      </Text>
    </View>
  );
}

/** Read-only OpenPBR 1.39 IR summary mirroring `src/ui/material_tab.rs`. */
export function OpenPbrIrCard(props: { openpbr: OpenPbrSnapshot }) {
  const m = () => props.openpbr;
  return (
    <Card testID="openpbr-ir-card" title="OpenPBR 1.39 只读 IR">
      <IrRow
        testID="openpbr-ir-base-roughness"
        label="Base Roughness"
        value={m().base_diffuse_roughness.toFixed(2)}
      />
      <IrRow
        testID="openpbr-ir-spec-aniso"
        label="Spec Rough / Aniso"
        value={`${m().specular_roughness.toFixed(2)} / ${m().specular_roughness_anisotropy.toFixed(2)}`}
      />
      <IrRow
        testID="openpbr-ir-coat"
        label="Coat / Darkening"
        value={`${m().coat_weight.toFixed(2)} / ${m().coat_darkening.toFixed(2)}`}
      />
      <IrRow
        testID="openpbr-ir-fuzz"
        label="Fuzz / Roughness"
        value={`${m().fuzz_weight.toFixed(2)} / ${m().fuzz_roughness.toFixed(2)}`}
      />
      <IrRow
        testID="openpbr-ir-ior"
        label="Yarn IOR / Thin-Walled"
        value={`${m().specular_ior.toFixed(2)} / ${m().geometry_thin_walled ? "ON" : "OFF"}`}
      />
      <IrRow
        testID="openpbr-ir-opacity"
        label="Opacity"
        value={`${Math.round(m().geometry_opacity * 100)}%`}
      />
      <IrRow
        testID="openpbr-ir-beer-lambert"
        label="Beer-Lambert k / β"
        value={`${m().absorption_k.toFixed(3)} / ${m().fresnel_beta.toFixed(2)}`}
      />
    </Card>
  );
}
