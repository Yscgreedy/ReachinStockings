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

export type BuiltinMannequin = "cc0_female_standard" | "cc0_female_generic" | "cc0_female_athletic";
export type MannequinFinish = "natural_skin" | "studio_clay";
export type BodyInputOrientation =
  | "y_up_positive_z" | "y_up_negative_z" | "z_up_positive_y" | "z_up_negative_y";
export type BodyInputUnits = "m" | "dm" | "cm" | "mm";

export interface BodyInputDraft {
  orientation: BodyInputOrientation | null;
  units: BodyInputUnits | null;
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
  dynamics_maxima: [number, number, number];
  dynamics_defaults: [number, number, number];
  tension_defaults: [number, number, number, number, number, number, number, number];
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

export type SymmetryMode = "both_mirrored" | "left_only" | "right_only" | "waist_global";
export type ParentSocket =
  | "front" | "outer" | "inner" | "back" | "bottom" | "clip_front" | "clip_back";
export type AnchorMode = "track_welt" | "surface" | "attach_to";
export type AccessoryPrimitiveKey =
  | "leg_strap" | "garter_belt" | "cross_lacing" | "bow_ribbon"
  | "hardware" | "chain_drape" | "lace_frill" | "charm";
export type StrapProfile = "flat" | "rolled" | "piped";
export type HardwareShape = "o_ring" | "d_ring" | "heart_ring" | "pin_buckle" | "rivet_stud";
export type CharmShape = "pearl_drop" | "heart" | "cross" | "bell" | "star" | "diamond";
export type AccessoryMaterialPreset =
  | "silk_satin" | "velvet" | "matte_leather" | "patent_leather" | "lace_ribbon"
  | "gold" | "silver" | "rose_gold" | "gunmetal" | "pearl_gem";
export type AccessoryMaterialField = "metalness" | "roughness" | "coat_weight" | "fuzz_weight";

export interface AccessoryMaterialSnapshot {
  preset: AccessoryMaterialPreset;
  base_color: [number, number, number];
  metalness: number;
  roughness: number;
  coat_weight: number;
  fuzz_weight: number;
  opacity: number;
}

export type AccessoryAnchorSnapshot =
  | { mode: "surface"; s: number; theta_deg: number; normal_offset: number }
  | { mode: "track_welt"; offset_s: number; theta_deg: number; normal_offset: number }
  | {
      mode: "attach_to";
      parent_id: string;
      socket: ParentSocket;
      offset_s: number;
      offset_theta_deg: number;
      normal_offset: number;
    };

export type AccessoryKindSnapshot =
  | {
      type: "leg_strap";
      width: number;
      thickness: number;
      layers: number;
      layer_gap: number;
      profile: StrapProfile;
      squish: number;
    }
  | {
      type: "garter_belt";
      waist_s: number;
      belt_width: number;
      strap_count: number;
      strap_width: number;
      track_welt: boolean;
      target_s: number;
      include_hardware: boolean;
    }
  | {
      type: "cross_lacing";
      s_start: number;
      s_end: number;
      span_deg: number;
      crossings: number;
      ribbon_width: number;
      thickness: number;
      include_eyelets: boolean;
    }
  | {
      type: "bow_ribbon";
      loop_width: number;
      loop_puff: number;
      double_layer: boolean;
      tail_length: number;
      tail_spread_deg: number;
      knot_size: number;
      tilt_deg: number;
    }
  | {
      type: "hardware";
      shape: HardwareShape;
      radius: number;
      tube_radius: number;
      tilt_deg: number;
    }
  | {
      type: "chain_drape";
      end_s_offset: number;
      end_theta_offset_deg: number;
      full_wrap: boolean;
      link_count: number;
      sag: number;
      thickness: number;
    }
  | {
      type: "lace_frill";
      width: number;
      pleats: number;
      flare_deg: number;
      layers: number;
      scallop: number;
    }
  | {
      type: "charm";
      shape: CharmShape;
      size: number;
      drop_length: number;
    };

export interface AccessoryItemSnapshot {
  id: string;
  name: string;
  enabled: boolean;
  symmetry: SymmetryMode;
  anchor: AccessoryAnchorSnapshot;
  kind: AccessoryKindSnapshot;
  material: AccessoryMaterialSnapshot;
  hardware_material?: AccessoryMaterialSnapshot | null;
}

export interface AccessoryUiMeta {
  id: string;
  is_compound: boolean;
  effective_hardware_material: AccessoryMaterialSnapshot;
}

export interface BodyUiMeta {
  external_selected: boolean;
  has_external_path: boolean;
  body_input_label: string;
  mannequin_status_label: string;
  has_nonzero_joints: boolean;
}

export type AccessoryShapeParam =
  | {
      kind: "leg_strap";
      field:
        | { name: "profile"; value: StrapProfile }
        | { name: "width" | "thickness" | "layers" | "squish"; value: number };
    }
  | {
      kind: "garter_belt";
      field:
        | { name: "strap_count" | "waist_s" | "strap_width"; value: number }
        | { name: "track_welt" | "include_hardware"; value: boolean };
    }
  | {
      kind: "cross_lacing";
      field:
        | { name: "crossings" | "span_deg" | "ribbon_width"; value: number }
        | { name: "include_eyelets"; value: boolean };
    }
  | {
      kind: "bow_ribbon";
      field:
        | { name: "loop_width" | "loop_puff" | "tail_length"; value: number }
        | { name: "double_layer"; value: boolean };
    }
  | {
      kind: "hardware";
      field:
        | { name: "shape"; value: HardwareShape }
        | { name: "radius" | "tube_radius" | "tilt_deg"; value: number };
    }
  | {
      kind: "chain_drape";
      field:
        | { name: "full_wrap"; value: boolean }
        | { name: "sag" | "link_count" | "thickness"; value: number };
    }
  | {
      kind: "lace_frill";
      field: { name: "width" | "pleats" | "flare_deg" | "layers"; value: number };
    }
  | {
      kind: "charm";
      field:
        | { name: "shape"; value: CharmShape }
        | { name: "size" | "drop_length"; value: number };
    };

export type AccessoryCommand =
  | { op: "set_keep_on_preset"; keep: boolean }
  | { op: "apply_kit"; id: BuiltinAccessoryKit }
  | { op: "clear_all" }
  | { op: "add_primitive"; kind: AccessoryPrimitiveKey }
  | { op: "select"; id: string | null }
  | { op: "set_enabled"; id: string; enabled: boolean }
  | { op: "duplicate"; id: string }
  | { op: "delete"; id: string }
  | { op: "reorder"; id: string; to_index: number }
  | { op: "set_symmetry"; id: string; symmetry: SymmetryMode }
  | { op: "set_anchor_mode"; id: string; mode: AnchorMode }
  | { op: "set_anchor_parent"; id: string; parent_id: string }
  | { op: "set_anchor_socket"; id: string; socket: ParentSocket }
  | { op: "set_anchor_s"; id: string; value: number }
  | { op: "set_anchor_theta"; id: string; value: number }
  | { op: "set_anchor_normal_offset"; id: string; value: number }
  | { op: "set_shape_param"; id: string; param: AccessoryShapeParam }
  | { op: "apply_material_preset"; id: string; hardware: boolean; preset: AccessoryMaterialPreset }
  | { op: "set_material_color"; id: string; hardware: boolean; rgb: [number, number, number] }
  | {
      op: "set_material_scalar";
      id: string;
      hardware: boolean;
      field: AccessoryMaterialField;
      value: number;
    };

export type BodyCommand =
  | { op: "choose_builtin"; mannequin: BuiltinMannequin }
  | { op: "reset_to_builtin" }
  | { op: "set_finish"; finish: MannequinFinish }
  | { op: "refresh_local_mannequins" }
  | { op: "select_local_mannequin"; path: string }
  | { op: "stage_orientation"; orientation: BodyInputOrientation | null }
  | { op: "stage_units"; units: BodyInputUnits }
  | { op: "apply_body_input" }
  | { op: "cancel_body_input_draft" }
  | { op: "set_animate_walk"; enabled: boolean }
  | { op: "set_transition_duration"; seconds: number }
  | { op: "set_knee_bend"; value: number }
  | { op: "set_hip_shift"; value: number }
  | { op: "set_heel_arch"; value: number }
  | { op: "zero_pose_joints" };

export type NormalConvention = "direct_x" | "open_g_l";
export type ExportFitBasis = "preview_shape" | "target_neutral";
export type RenderBudgetPreset = "off" | "original" | "fourfold" | "sixteenfold";

export type RenderTriangleBudgetSnapshot =
  | { mode: "original" }
  | { mode: "4x" }
  | { mode: "16x" }
  | { mode: "custom"; triangles: number };

export interface ExportUiMeta {
  frozen_recipe_copy: boolean;
  render_budget_label: string;
  is_custom_render_budget: boolean;
  resolutions: [number, number, number, number, number];
}

export type ExportCommand =
  | { op: "set_normal_convention"; convention: NormalConvention }
  | { op: "set_fit_basis"; basis: ExportFitBasis }
  | { op: "set_macro_resolution"; resolution: number }
  | { op: "set_optics_v1"; enabled: boolean }
  | { op: "set_gltf_weighted_sheen"; enabled: boolean }
  | { op: "set_require_style_topology"; strict: boolean }
  | { op: "set_display_scene"; enabled: boolean }
  | { op: "set_render_budget_preset"; preset: RenderBudgetPreset }
  | { op: "set_render_budget_target"; text: string }
  | { op: "apply_custom_render_budget"; text: string };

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
    mannequin: BuiltinMannequin;
    mannequin_finish: MannequinFinish;
    animate_walk: boolean;
    knee_bend: number;
    hip_shift: number;
    heel_arch: number;
    transition_duration: number;
    [key: string]: unknown;
  };
  export: {
    normal_convention: NormalConvention;
    macro_resolution: number;
    micro_resolution: number;
    export_lods: boolean;
    export_body_squish_morph: boolean;
    optics_v1?: boolean;
    gltf_weighted_sheen?: boolean;
    require_style_topology?: boolean;
    display_scene?: boolean;
    fit_basis?: ExportFitBasis;
    render_triangle_budget?: RenderTriangleBudgetSnapshot | null;
    [key: string]: unknown;
  };
  industrial: Record<string, unknown>;
  accessories?: AccessoryItemSnapshot[];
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
  accessories_ui: AccessoryUiMeta[];
  body_ui: BodyUiMeta;
  export_ui: ExportUiMeta;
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
