import type { InspectorTabId, PosePreset, SceneCut, SceneLighting } from "./types";

/**
 * Refined Studio dark palette mirroring `apps/reachin-studio/src/ui.rs`.
 */
export const THEME = {
  bgCanvas: "#12141a",
  bgPanel: "#191c24",
  bgCard: "#20242f",
  bgWell: "#13161d",
  bgHover: "#2a2f3d",
  bgAccent: "#7c6cf0",
  bgAccentBorder: "#9b8ff5",
  bgAccentSoft: "#292544",
  textPrimary: "#f0f2f8",
  textSecondary: "#b6bdcc",
  textMuted: "#7d8596",
  textWhite: "#ffffff",
  thumbFill: "#f6f7fb",
  borderSubtle: "#2b3040",
  borderInput: "#444c60",
  warning: "#e3bd70",
  error: "#f1ac83",
} as const;

export const INSPECTOR_WIDTH = 404;

export const INSPECTOR_TABS: ReadonlyArray<{ id: InspectorTabId; label: string }> = [
  { id: "style", label: "款式" },
  { id: "material", label: "材质" },
  { id: "accessories", label: "配饰" },
  { id: "body", label: "人台" },
  { id: "export", label: "导出" },
];

export const CAMERA_PRESETS: ReadonlyArray<{ index: number; label: string }> = [
  { index: 0, label: "正面" },
  { index: 1, label: "3/4" },
  { index: 2, label: "侧面" },
  { index: 3, label: "背面" },
  { index: 4, label: "特写" },
  { index: 5, label: "纱线" },
];

export const QUICK_DENIERS = [15, 20, 40, 80, 120] as const;

export const CUT_OPTIONS: ReadonlyArray<{ value: SceneCut; label: string }> = [
  { value: "ankle", label: "船袜" },
  { value: "knee_high", label: "中筒" },
  { value: "over_knee", label: "过膝" },
  { value: "thigh_high", label: "大腿袜" },
  { value: "pantyhose", label: "连裤袜" },
];

export const POSE_OPTIONS: ReadonlyArray<{ value: PosePreset; label: string }> = [
  { value: "relaxed", label: "自然" },
  { value: "contrapposto", label: "微倾" },
  { value: "high_heel", label: "高跟" },
  { value: "walk_stride", label: "步态" },
  { value: "seated", label: "坐姿" },
  { value: "seated_crossed", label: "坐姿交叠" },
  { value: "squat", label: "蹲姿" },
  { value: "a_pose", label: "A-Pose" },
];

export const LIGHTING_OPTIONS: ReadonlyArray<{ value: SceneLighting; label: string }> = [
  { value: "fashion_softbox", label: "柔光" },
  { value: "warm_rim", label: "暖逆光" },
  { value: "high_key", label: "高亮" },
  { value: "dramatic_dark", label: "暗调" },
  { value: "anime_key", label: "二次元" },
  { value: "studio_cobalt", label: "影棚钴蓝" },
];

export const PRESET_META: Readonly<Record<string, { label: string; dot: string }>> = {
  sheer_20d_black: { label: "20D 黑丝", dot: "#1d1b20" },
  glossy_oil_15d: { label: "15D 油光", dot: "#3b2c26" },
  fishnet_thigh_high: { label: "渔网大腿", dot: "#26262e" },
  anime_jk_overknee: { label: "二次元过膝", dot: "#1f222d" },
  velvet_120d_matte: { label: "120D 天鹅绒", dot: "#141418" },
  sheer_nude_10d: { label: "10D 裸感", dot: "#d6b49e" },
  white_lace_bridal: { label: "25D 象牙白", dot: "#edeaf0" },
  jk_striped_overknee: { label: "65D 罗纹", dot: "#2c3040" },
  ripped_fishnet_punk: { label: "95D 渔网", dot: "#3a2028" },
};

export function presetMeta(id: string): { label: string; dot: string } {
  return PRESET_META[id] ?? { label: id, dot: THEME.bgAccent };
}

export function builtinMannequinLabel(mannequin: string): string {
  switch (mannequin) {
    case "cc0_female_standard":
      return "标准女性";
    case "cc0_female_generic":
      return "精修关节";
    case "cc0_female_athletic":
      return "运动体态";
    default:
      return mannequin;
  }
}
