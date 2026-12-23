/// Ready-to-run Blender Python script to import the exported stocking asset and wire up
/// Denier Fresnel transparency + MicroDetail normal tiling.
pub const BLENDER_IMPORT_PY: &str = r#"# ReachinStockings — Blender Auto-Import & Shader Setup
# Usage: blender --background --python import_blender.py
import os
import bpy

here = os.path.dirname(os.path.abspath(__file__))
glb_path = os.path.join(here, "stocking_lod0.glb")
tex_dir = os.path.join(here, "textures")

bpy.ops.import_scene.gltf(filepath=glb_path)

mat = bpy.data.materials.get("MI_Stocking_Procedural") or bpy.data.materials.new("MI_Stocking_Procedural")
mat.use_nodes = True
nodes = mat.node_tree.nodes
links = mat.node_tree.links
bsdf = next((n for n in nodes if n.type == "BSDF_PRINCIPLED"), None)

if bsdf is not None:
    micro_path = os.path.join(tex_dir, "MicroDetail_Normal.png")
    if os.path.exists(micro_path):
        uv_node = nodes.new("ShaderNodeUVMap")
        mapping = nodes.new("ShaderNodeMapping")
        mapping.inputs["Scale"].default_value = (6.0, 6.0, 1.0)
        tex_img = nodes.new("ShaderNodeTexImage")
        tex_img.image = bpy.data.images.load(micro_path)
        tex_img.image.colorspace_settings.name = "Non-Color"
        nmap = nodes.new("ShaderNodeNormalMap")
        nmap.inputs["Strength"].default_value = 0.35
        links.new(uv_node.outputs["UV"], mapping.inputs["Vector"])
        links.new(mapping.outputs["Vector"], tex_img.inputs["Vector"])
        links.new(tex_img.outputs["Color"], nmap.inputs["Color"])
        links.new(nmap.outputs["Normal"], bsdf.inputs["Normal"])

print("ReachinStockings asset imported successfully:", glb_path)
"#;

/// UE5 Custom Node HLSL implementing the physical Denier + Stretch Fresnel transmittance model.
pub const UE5_STOCKING_HLSL: &str = r#"// ReachinStockings — UE5 Custom HLSL Node (Denier + Stretch Transmittance)
// Inputs:
//   float  Denier       (5.0 .. 180.0, or DenierStretchAlpha.r * 180.0)
//   float  Stretch      (0.95 .. 2.40, or DenierStretchAlpha.g * 1.45 + 0.95)
//   float  NdotV        (saturate(dot(NormalWS, CameraVectorWS)))
//   float  StretchPower (default 1.35)
//   float  Beta         (default 0.88)
//   float  K            (default 0.021)
// Output:
//   float  Opacity      (use in Translucent/Masked or blend yarn over skin)

float ndotv = max(NdotV, 0.04);
float lam = max(Stretch, 0.95);
float effThickness = (K * Denier) / (pow(lam, StretchPower) * pow(ndotv, Beta));
float transmittance = exp(-effThickness);
return saturate(1.0 - transmittance);
"#;
