import { Canvas, Text, View } from "nsh";
import { THEME } from "../theme";
import type { TensionCurveData, YarnCrossSectionData } from "../types";

function clamp(v: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, v));
}

function polymerColor(material: string): string {
  switch (material.trim().toUpperCase()) {
    case "PU":
    case "SPANDEX":
    case "ELASTANE":
      return "#f59e0b";
    case "PET":
    case "POLYESTER":
      return "#22d3ee";
    case "SILK":
    case "MULBERRY":
      return "#fde68a";
    case "COTTON":
    case "MODAL":
      return "#f1f5f9";
    case "WOOL":
      return "#fca5a5";
    default:
      return "#818cf8";
  }
}

/** Live native NSH `<Canvas>` yarn cross-section schematic (core + packed cover filament rings). */
export function YarnCrossSectionCanvas(props: { data: YarnCrossSectionData }) {
  return (
    <View
      testID="yarn-cross-section-card"
      style={{
        flexDirection: "row",
        alignItems: "center",
        gap: 10,
        padding: 8,
        borderRadius: 9,
        backgroundColor: THEME.bgCard,
        borderWidth: 1,
        borderColor: THEME.borderSubtle,
      }}
    >
      <Canvas
        testID="yarn-cross-section-canvas"
        style={{ width: 104, height: 104, borderRadius: 7 }}
        draw={(cx) => {
          const data = props.data;
          const size = 104;
          const center = 52;
          const maxDrawR = 40;

          cx.fillStyle = THEME.bgWell;
          cx.fillRect(0, 0, size, size);

          cx.strokeStyle = "rgba(71,85,105,0.4)";
          cx.lineWidth = 1;
          cx.beginPath();
          cx.moveTo(center, 6);
          cx.lineTo(center, size - 6);
          cx.moveTo(6, center);
          cx.lineTo(size - 6, center);
          cx.stroke();

          cx.beginPath();
          cx.arc(center, center, maxDrawR, 0, Math.PI * 2);
          cx.stroke();

          for (const circle of data.circles) {
            const x = center + circle.x_norm * maxDrawR;
            const y = center + circle.y_norm * maxDrawR;
            const minR = circle.layer_index === 0 && data.is_covered_bundle ? 3.5 : 1.5;
            const r = Math.max(minR, circle.r_norm * maxDrawR);
            cx.fillStyle = polymerColor(circle.material);
            cx.beginPath();
            cx.arc(x, y, r, 0, Math.PI * 2);
            cx.fill();
          }
        }}
      />
      <View style={{ flex: 1, flexDirection: "column", gap: 4 }}>
        <Text
          testID="yarn-cross-section-title"
          style={{ fontSize: 11, fontWeight: "600", color: THEME.textPrimary }}
        >
          {`截面模型示意 · ${props.data.mode_label}`}
        </Text>
        <Text
          testID="yarn-cross-section-summary"
          style={{ fontSize: 10, color: THEME.textSecondary }}
        >
          {props.data.summary}
        </Text>
        <Text style={{ fontSize: 9, color: THEME.textMuted }}>
          ● 琥珀 PU · 紫蓝 PA · 青 PET · 金 Silk · 白 Cotton
        </Text>
      </View>
    </View>
  );
}

/** Live native NSH `<Canvas>` plot of biaxial hoop/axial tension vs stretch (1.0×–2.5×). */
export function TensionCurveCanvas(props: { data: TensionCurveData }) {
  return (
    <View
      testID="tension-curve-card"
      style={{
        flexDirection: "column",
        gap: 5,
        padding: 8,
        borderRadius: 9,
        backgroundColor: THEME.bgCard,
        borderWidth: 1,
        borderColor: THEME.borderSubtle,
      }}
    >
      <View
        style={{
          flexDirection: "row",
          alignItems: "center",
          justifyContent: "space-between",
        }}
      >
        <Text style={{ fontSize: 11, fontWeight: "600", color: THEME.textPrimary }}>
          双向张力-拉伸曲线 (1.0×–2.5×)
        </Text>
        <Text style={{ fontSize: 9.5, color: THEME.textMuted }}>
          — 环向   — 轴向   -- 卸载
        </Text>
      </View>

      <Canvas
        testID="tension-curve-canvas"
        style={{ width: "100%", height: 116, borderRadius: 6 }}
        draw={(cx, size) => {
          const data = props.data;
          const w = size.width > 0 ? size.width : 356;
          const h = 116;
          const padL = 12;
          const padR = 12;
          const padT = 10;
          const padB = 14;
          const pw = w - padL - padR;
          const ph = h - padT - padB;

          cx.fillStyle = THEME.bgWell;
          cx.fillRect(0, 0, w, h);

          cx.strokeStyle = "rgba(51,65,85,0.6)";
          cx.lineWidth = 1;
          for (let i = 0; i <= 4; i++) {
            const y = padT + ph * (i / 4);
            cx.beginPath();
            cx.moveTo(padL, y);
            cx.lineTo(w - padR, y);
            cx.stroke();
          }
          for (let i = 0; i <= 3; i++) {
            const x = padL + pw * (i / 3);
            cx.beginPath();
            cx.moveTo(x, padT);
            cx.lineTo(x, h - padB);
            cx.stroke();
          }

          // 1.5× reference marker
          const refX = padL + pw * (0.5 / 1.5);
          cx.strokeStyle = "rgba(234,179,8,0.53)";
          cx.setLineDash([3, 3]);
          cx.beginPath();
          cx.moveTo(refX, padT);
          cx.lineTo(refX, h - padB);
          cx.stroke();
          cx.setLineDash([]);

          if (data.enabled && data.stretches.length > 0) {
            const maxLoad = Math.max(data.max_load_n_m, 1e-6);
            const mapPt = (s: number, l: number): [number, number] => [
              padL + pw * ((s - 1.0) / 1.5),
              padT + ph * (1 - clamp(l / maxLoad, 0, 1)),
            ];

            // Hoop curve (accent purple)
            cx.strokeStyle = "#7c6cf0";
            cx.lineWidth = 2;
            cx.beginPath();
            for (let i = 0; i < data.stretches.length; i++) {
              const [x, y] = mapPt(data.stretches[i], data.hoop_loads_n_m[i]);
              if (i === 0) cx.moveTo(x, y);
              else cx.lineTo(x, y);
            }
            cx.stroke();

            // Axial curve (teal)
            cx.strokeStyle = "#38bdf8";
            cx.lineWidth = 2;
            cx.beginPath();
            for (let i = 0; i < data.stretches.length; i++) {
              const [x, y] = mapPt(data.stretches[i], data.axial_loads_n_m[i]);
              if (i === 0) cx.moveTo(x, y);
              else cx.lineTo(x, y);
            }
            cx.stroke();

            // Unloading dashed indicator when hysteresis peak > 1.05
            if (data.unload_segment !== null) {
              const [[s0, l0], [s1, l1]] = data.unload_segment;
              const [x0, y0] = mapPt(s0, l0);
              const [x1, y1] = mapPt(s1, l1);
              cx.strokeStyle = "rgba(196,181,253,0.8)";
              cx.lineWidth = 1.2;
              cx.setLineDash([4, 3]);
              cx.beginPath();
              cx.moveTo(x0, y0);
              cx.lineTo(x1, y1);
              cx.stroke();
              cx.setLineDash([]);
            }
          }
        }}
      />

      <Text
        testID="tension-curve-summary"
        style={{ fontSize: 10, color: THEME.textSecondary }}
      >
        {props.data.summary_text}
      </Text>
    </View>
  );
}
