/**
 * Strict TypeScript DTOs mirroring `apps/reachin-studio/src/controller/{mod,charts,wear}.rs`.
 */

export interface BundleUiSnapshot {
  enabled: boolean;
  filter: boolean;
  status: string | null;
  label: string;
}

export interface LocalMannequinEntry {
  name: string;
  path: string;
}

export interface BodyInputDraft {
  orientation: string | null;
  units: string | null;
}

export interface MetricKpiSnapshot {
  finished_denier: number | null;
  finished_denier_label: string;
  outer_dpf: number | null;
  outer_dpf_label: string;
  areal_density_gsm: number;
  areal_density_label: string;
  cover_factor: number;
  cover_factor_label: string;
  specular_ior: number;
  specular_ior_label: string;
}

export interface OpenPbrSnapshot {
  base_diffuse_roughness: number;
  specular_roughness: number;
  specular_weight: number;
  specular_roughness_anisotropy: number;
  coat_weight: number;
  coat_roughness: number;
  axis_rotation_half_turns: number;
  micro_normal_gain: number;
  roughness_variation: number;
  coat_darkening: number;
  fuzz_weight: number;
  fuzz_roughness: number;
  specular_ior: number;
  geometry_thin_walled: boolean;
  geometry_opacity: number;
  absorption_k: number;
  fresnel_beta: number;
}

export interface WearSnapshot {
  selected: number;
  paths: [string, string, string];
  output: string;
  command: string;
  status: string;
  summary: string;
  quantities: string;
  warnings: string;
  loaded: [boolean, boolean];
}

export interface YarnCircle {
  x_norm: number;
  y_norm: number;
  r_norm: number;
  material: string;
  layer_index: number;
}

export interface YarnCrossSectionData {
  covering: string;
  mode_label: string;
  summary: string;
  summary_lines: string[];
  is_covered_bundle: boolean;
  circles: YarnCircle[];
}

export interface TensionCurveData {
  enabled: boolean;
  max_load_n_m: number;
  stretches: number[];
  hoop_loads_n_m: number[];
  axial_loads_n_m: number[];
  unload_segment: [[number, number], [number, number]] | null;
  load_at_1_5x: [number, number] | null;
  stiffness_scale: number;
  summary_text: string;
}

export type BuiltinMannequin = "cc0_female_standard" | "cc0_female_generic" | "cc0_female_athletic";
export type SceneCut = "ankle" | "knee_high" | "over_knee" | "thigh_high" | "pantyhose";
export type SceneLighting = "fashion_softbox" | "warm_rim" | "high_key" | "dramatic_dark" | "anime_key" | "studio_cobalt";
export type SceneWeave = "plain_sheer_nylon" | "micro_rib" | "fishnet" | "opaque_velvet";
export type ScenePattern = "none" | "top_stripes" | "polka_dot" | "argyle" | "heart_motif" | "diamond_jacquard" | "eyelet_lace";
export type SceneStyleProfile = "photoreal_pbr" | "stylized_pbr" | "anime_npr";
export type ScenePose = "a_pose" | "relaxed" | "contrapposto" | "seated" | "seated_crossed" | "squat";
export type ScenePoseAdjustment = "knee_bend" | "hip_shift" | "heel_arch" | "transition_duration";
export type BuiltinAccessoryKit = "french_garter" | "tech_harness_chain" | "lolita_frill_bow" | "ballet_lacing";
export type PosePreset =
  | "relaxed" | "contrapposto" | "high_heel" | "walk_stride"
  | "seated" | "seated_crossed" | "squat" | "a_pose";
export type ReinforcedZone = "toe" | "heel" | "gusset";
export type InspectorTabId = "style" | "material" | "accessories" | "body" | "export";

export type WeaveType = SceneWeave;
export type PatternType = ScenePattern;
export type Covering = "Plain" | "SCY" | "DCY" | "ACY";
export type FabricSource = "nominal" | "measured";
export type YarnUnit = "D" | "dtex";
export type TwistHand = "S" | "Z";
export type DynamicRegion = "knee" | "ankle";
export type StyleProfile = SceneStyleProfile;
export type DebugViewMode =
  | "shaded" | "uv_grid" | "quad_wireframe" | "hoop_stretch"
  | "axial_stretch" | "shear" | "area_ratio" | "gap" | "contact";
export type MaterialSubTabId = "look" | "yarn" | "mechanics" | "render";

export interface IndustrialUiMeta {
  component_summaries: string[];
  component_densities: number[];
  covering_count: number;
  has_needle_count: boolean;
  machine_gauge_label: string;
}

export interface YarnDraftSnapshot {
  material: string;
  density: string;
  filaments: string;
  unit: YarnUnit;
  original: [number, YarnUnit] | null;
}

export interface IndustrialDraftSnapshot {
  yarns: [YarnDraftSnapshot, YarnDraftSnapshot, YarnDraftSnapshot];
  covering: Covering;
  source: FabricSource;
  fabric: [string, string, string, string, string, string, string];
  scy_enabled: boolean;
  winding: [string, string, string, string, string];
  hand: TwistHand;
  dcy_enabled: boolean;
  dcy_fields: [string, string, string, string, string, string, string];
  dcy_hands: [TwistHand, TwistHand];
  acy_enabled: boolean;
  acy_fields: [string, string, string, string, string, string];
  profile: { contact: boolean; [key: string]: unknown } | null;
  response: [string, string, string, string, string, string, string, string];
  dynamics: {
    enabled: boolean;
    region: DynamicRegion;
    hysteresis: boolean;
    friction: number;
    bending_stiffness: number;
    damping: number;
    [key: string]: unknown;
  };
  dynamics_fields: [string, string, string];
  had_dynamics: boolean;
}

export interface DeferredDraftGuard {
  recipe_revision: number;
  draft: IndustrialDraftSnapshot;
}
export type DeferredStageCommand =
  | { op: "stage_fabric_deferred"; index: number; value: number; expected?: DeferredDraftGuard }
  | { op: "stage_tension_param"; index: number; value: number; expected?: DeferredDraftGuard };
export interface DeferredDraftControls {
  stage: (owner: string, command: DeferredStageCommand, begin: boolean) => boolean;
  commit: (owner: string) => boolean;
  cancel: (owner: string) => void;
  cancelActive: () => void;
}

export type MaterialCommand =
  | { op: "set_weave"; weave: WeaveType }
  | { op: "apply_yarn_craft_preset"; id: string }
  | { op: "apply_reference_look"; id: string }
  | { op: "set_pattern"; pattern: PatternType }
  | { op: "set_pattern_scale"; value: number }
  | { op: "set_pattern_opacity"; value: number }
  | { op: "set_base_color"; rgb: [number, number, number] }
  | { op: "set_skin_color"; rgb: [number, number, number] }
  | { op: "toggle_top_color" }
  | { op: "set_top_color"; rgb: [number, number, number] }
  | { op: "toggle_pattern_color" }
  | { op: "set_pattern_color"; rgb: [number, number, number] }
  | { op: "set_denier_linked"; linked: boolean }
  | { op: "set_manual_denier"; value: number }
  | { op: "set_oiliness"; value: number }
  | { op: "set_sheen"; value: number }
  | { op: "set_stretch_power"; value: number }
  | { op: "set_fiber_relief"; value: number }
  | { op: "set_yarn_variation"; value: number }
  | { op: "set_covering"; covering: Covering }
  | { op: "set_fabric_source"; source: FabricSource }
  | { op: "set_yarn_material"; index: number; material: string }
  | { op: "switch_yarn_unit"; index: number; unit: YarnUnit }
  | { op: "set_yarn_density"; index: number; value: number }
  | { op: "set_yarn_filaments"; index: number; value: number }
  | { op: "set_cover_enabled"; kind: Covering; enabled: boolean }
  | { op: "set_cover_hand"; kind: Covering; layer: number; hand: TwistHand }
  | { op: "set_cover_param"; kind: Covering; index: number; value: number }
  | DeferredStageCommand
  | { op: "set_fabric_param"; index: number; value: number }
  | { op: "set_machine_needles"; count: number | null }
  | { op: "set_machine_cylinder"; diameter_in: number | null }
  | { op: "apply_industrial_sample" }
  | { op: "reset_industrial_weave_default" }
  | { op: "sync_wales_from_machine" }
  | { op: "toggle_static_contact" }
  | { op: "set_dynamics_enabled"; enabled: boolean }
  | { op: "set_dynamics_region"; region: DynamicRegion }
  | { op: "set_dynamics_hysteresis"; enabled: boolean }
  | { op: "set_dynamics_param"; index: number; value: number }
  | { op: "play_dynamic_sequence" }
  | { op: "toggle_dynamic_pause" }
  | { op: "reset_dynamic_simulation" }
  | { op: "commit_staged_industrial_draft"; expected?: DeferredDraftGuard }
  | { op: "cancel_staged_industrial_draft"; expected: DeferredDraftGuard;
      restore: IndustrialDraftSnapshot; committed: Record<string, unknown> }
  | { op: "toggle_bundle"; filter: boolean }
  | { op: "set_style_profile"; profile: StyleProfile }
  | { op: "set_npr_steps"; value: number }
  | { op: "set_rim_strength"; value: number }
  | { op: "set_debug_view"; mode: DebugViewMode }
  | { op: "set_movie_post_fx"; enabled: boolean }
  | { op: "set_macro_dof"; value: number }
  | { op: "set_bloom_strength"; value: number }
  | { op: "set_flyaway_fuzz"; value: number }
  | { op: "clear_local_hdri" }
  | { op: "set_hdri_rotation"; deg: number }
  | { op: "set_hdri_exposure"; value: number };

export interface StyleUiMeta {
  has_legacy_decoration: boolean;
  has_welt: boolean;
  coverage_bounds: [number, number];
  coverage_start_edit_bounds: [number, number];
  coverage_end_edit_bounds: [number, number];
  coverage_start_fraction: number;
  coverage_end_fraction: number;
  presets: string[];
}

export type StyleCommand =
  | { op: "apply_preset"; id: string }
  | { op: "set_keep_accessories_on_preset"; keep: boolean }
  | { op: "clear_legacy_decoration" }
  | { op: "set_cut"; cut: SceneCut }
  | { op: "set_coverage_start_fraction"; fraction: number }
  | { op: "set_coverage_end_fraction"; fraction: number }
  | { op: "set_thigh_squish"; value: number }
  | { op: "set_welt_height"; value: number }
  | { op: "set_open_toe"; enabled: boolean }
  | { op: "set_reinforced"; zone: ReinforcedZone; enabled: boolean }
  | { op: "set_pose_preset"; preset: PosePreset }
  | { op: "set_animate_walk"; enabled: boolean }
  | { op: "set_lighting"; lighting: SceneLighting };

export type SceneCommand =
  | { op: "choose_builtin"; mannequin: BuiltinMannequin }
  | { op: "set_cut"; cut: SceneCut }
  | { op: "set_lighting"; lighting: SceneLighting }
  | { op: "set_weave"; weave: SceneWeave }
  | { op: "set_pattern"; pattern: ScenePattern }
  | { op: "set_style_profile"; profile: SceneStyleProfile }
  | { op: "set_pose_preset"; preset: ScenePose }
  | { op: "set_pose_adjustment"; field: ScenePoseAdjustment; value: number }
  | { op: "set_walk"; enabled: boolean }
  | { op: "zero_pose_joints" }
  | { op: "apply_kit"; id: BuiltinAccessoryKit }
  | { op: "clear_accessories" };

export interface RecipeSnapshot {
  body_mesh_path?: string | null;
  body_mesh_required?: boolean;
  body_input?: unknown | null;
  silhouette: {
    cut_type: SceneCut;
    s_start: number;
    s_end: number;
    open_toe: boolean;
    welt_height: number;
    lace_welt: boolean;
    back_seam: boolean;
    thigh_squish: number;
    [key: string]: unknown;
  };
  textile: {
    denier: number;
    weave_type: WeaveType;
    sheen: number;
    oiliness: number;
    stretch_power: number;
    fiber_relief: number;
    yarn_variation: number;
    pattern: PatternType;
    pattern_scale: number;
    pattern_opacity: number;
    reinforced_toe: boolean;
    reinforced_heel: boolean;
    reinforced_gusset: boolean;
    coat_weight_override?: number | null;
    coat_roughness_override?: number | null;
    specular_roughness_override?: number | null;
    specular_weight_override?: number | null;
    anisotropy_override?: number | null;
    axis_rotation_override?: number | null;
    micro_normal_override?: number | null;
    roughness_variation_override?: number | null;
    base_color: [number, number, number];
    skin_color: [number, number, number];
    top_color: [number, number, number] | null;
    pattern_color: [number, number, number] | null;
    [key: string]: unknown;
  };
  style: {
    profile: StyleProfile;
    npr_steps: number;
    rim_strength: number;
    debug_view: DebugViewMode;
    lighting: SceneLighting;
    macro_dof?: number;
    bloom_strength?: number;
    flyaway_fuzz?: number;
    env_hdri_rotation_deg?: number;
    env_hdri_exposure?: number;
    [key: string]: unknown;
  };
  pose: {
    preset: PosePreset;
    mannequin: string;
    animate_walk: boolean;
    knee_bend: number;
    hip_shift: number;
    heel_arch: number;
    transition_duration: number;
    [key: string]: unknown;
  };
  export: {
    macro_resolution: number;
    optics_v1?: boolean;
    render_triangle_budget?: unknown;
    [key: string]: unknown;
  };
  industrial: Record<string, unknown>;
  accessories?: Array<Record<string, unknown>>;
  [key: string]: unknown;
}

export interface StudioSnapshot {
  recipe: RecipeSnapshot;
  active_preset: string | null;
  active_camera: number | null;
  keep_accessories_on_preset: boolean;
  selected_accessory: string | null;
  denier_linked: boolean;
  bundle: BundleUiSnapshot;
  stats_compact: string;
  stats_detail: string;
  body_mesh_pending: boolean;
  body_mesh_error: string | null;
  hdri_name: string | null;
  body_input_draft: BodyInputDraft;
  body_input_can_apply: boolean;
  body_input_dirty: boolean;
  industrial_draft: IndustrialDraftSnapshot;
  industrial_ui: IndustrialUiMeta;
  export_status: string;
  exporting: boolean;
  render_budget_target: string;
  render_budget_error: string | null;
  optics_export_hint: string;
  optics_resolution_valid: boolean;
  kpi: MetricKpiSnapshot;
  openpbr: OpenPbrSnapshot;
  style_ui: StyleUiMeta;
  local_mannequins: LocalMannequinEntry[];
  wear: WearSnapshot;
}

export interface ViewportStats {
  lod0_tris: number;
  lod0_quads: number;
  lod1_tris: number;
  lod2_tris: number;
  body_mesh_error: string | null;
  body_mesh_pending: boolean;
}

export interface SyncStatsResult {
  changed: boolean;
  snapshot: StudioSnapshot;
}

export interface DialogResult {
  cancelled: boolean;
  ok?: boolean;
  accepted?: boolean;
  path?: string;
  error?: string | null;
  snapshot: StudioSnapshot;
}

export type WearCommand =
  | { op: "set_path"; index: number; value: string }
  | { op: "set_output" | "set_command"; value: string }
  | { op: "select"; index: number }
  | { op: "step" | "height_mm" | "twist_deg"; delta: number }
  | { op: "open" | "reset" | "command" | "snapshot" | "report" };

export interface WearDispatchResult {
  ok: boolean;
  message: string | null;
  error: string | null;
  wear: WearSnapshot;
}

export type MaterialOverrideField =
  | "CoatWeight" | "CoatRoughness" | "SpecularRoughness" | "SpecularWeight"
  | "Anisotropy" | "AxisRotation" | "MicroNormal" | "RoughnessVariation";

export type MaterialOverrideCommand =
  | { op: "toggle"; field: MaterialOverrideField }
  | { op: "set"; field: MaterialOverrideField; value: number };
