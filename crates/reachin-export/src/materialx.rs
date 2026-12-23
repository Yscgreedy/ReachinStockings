//! MaterialX 1.38 (`.mtlx`) `standard_surface` shader graph emitter for offline CG pipelines
//! (Arnold, Karma, RenderMan, Blender/Hydra, USD/OpenUSD).

use reachin_core::Recipe;

/// Emit a valid MaterialX 1.38 document linking `textures/BaseColor.png`, `textures/Normal.png`,
/// `textures/ORM.png`, and `textures/Displacement16.png`.
pub fn build_materialx(recipe: &Recipe) -> String {
    let sheen = recipe.textile.sheen.clamp(0.0, 1.0);
    let oiliness = recipe.textile.oiliness.clamp(0.0, 1.0);
    let coat = (oiliness * 0.65).clamp(0.0, 1.0);
    let coat_roughness = (0.45 - 0.35 * oiliness).clamp(0.06, 0.50);
    let disp_scale = match recipe.textile.weave_type {
        reachin_core::WeaveType::Fishnet => 0.0025,
        reachin_core::WeaveType::MicroRib => 0.0014,
        reachin_core::WeaveType::OpaqueVelvet => 0.0010,
        reachin_core::WeaveType::PlainSheerNylon => 0.0008,
    };

    format!(
        r#"<?xml version="1.0"?>
<materialx version="1.38" colorspace="lin_rec709">
  <nodegraph name="NG_ReachinStocking">
    <image name="img_base_color" type="color4">
      <input name="file" type="filename" value="textures/BaseColor.png" colorspace="srgb_texture" />
      <input name="uaddressmode" type="string" value="periodic" />
      <input name="vaddressmode" type="string" value="clamp" />
    </image>
    <separate4 name="sep_base_color" type="multioutput">
      <input name="in" type="color4" nodename="img_base_color" />
    </separate4>
    <combine3 name="comb_base_rgb" type="color3">
      <input name="in1" type="float" nodename="sep_base_color" output="outr" />
      <input name="in2" type="float" nodename="sep_base_color" output="outg" />
      <input name="in3" type="float" nodename="sep_base_color" output="outb" />
    </combine3>

    <image name="img_normal" type="vector3">
      <input name="file" type="filename" value="textures/Normal.png" colorspace="Raw" />
      <input name="uaddressmode" type="string" value="periodic" />
      <input name="vaddressmode" type="string" value="clamp" />
    </image>
    <normalmap name="nm_stocking" type="vector3">
      <input name="in" type="vector3" nodename="img_normal" />
      <input name="scale" type="float" value="1.0" />
    </normalmap>

    <image name="img_orm" type="color3">
      <input name="file" type="filename" value="textures/ORM.png" colorspace="Raw" />
      <input name="uaddressmode" type="string" value="periodic" />
      <input name="vaddressmode" type="string" value="clamp" />
    </image>
    <separate3 name="sep_orm" type="multioutput">
      <input name="in" type="color3" nodename="img_orm" />
    </separate3>

    <image name="img_displacement16" type="float">
      <input name="file" type="filename" value="textures/Displacement16.png" colorspace="Raw" />
      <input name="uaddressmode" type="string" value="periodic" />
      <input name="vaddressmode" type="string" value="clamp" />
    </image>
    <subtract name="disp_centered" type="float">
      <input name="in1" type="float" nodename="img_displacement16" />
      <input name="in2" type="float" value="0.5" />
    </subtract>

    <output name="out_color" type="color3" nodename="comb_base_rgb" />
    <output name="out_opacity" type="float" nodename="sep_base_color" output="outa" />
    <output name="out_normal" type="vector3" nodename="nm_stocking" />
    <output name="out_ao" type="float" nodename="sep_orm" output="outr" />
    <output name="out_roughness" type="float" nodename="sep_orm" output="outg" />
    <output name="out_metalness" type="float" nodename="sep_orm" output="outb" />
    <output name="out_displacement" type="float" nodename="disp_centered" />
  </nodegraph>

  <standard_surface name="SR_Stocking_Procedural" type="surfaceshader">
    <input name="base" type="float" value="1.0" />
    <input name="base_color" type="color3" nodegraph="NG_ReachinStocking" output="out_color" />
    <input name="metalness" type="float" nodegraph="NG_ReachinStocking" output="out_metalness" />
    <input name="specular" type="float" value="1.0" />
    <input name="specular_roughness" type="float" nodegraph="NG_ReachinStocking" output="out_roughness" />
    <input name="specular_anisotropy" type="float" value="0.45" />
    <input name="coat" type="float" value="{coat:.3}" />
    <input name="coat_roughness" type="float" value="{coat_roughness:.3}" />
    <input name="sheen" type="float" value="{sheen:.3}" />
    <input name="sheen_roughness" type="float" value="0.55" />
    <input name="opacity" type="color3" nodegraph="NG_ReachinStocking" output="out_opacity" />
    <input name="normal" type="vector3" nodegraph="NG_ReachinStocking" output="out_normal" />
  </standard_surface>

  <displacement name="DISP_Stocking_SubD" type="displacementshader">
    <input name="displacement" type="float" nodegraph="NG_ReachinStocking" output="out_displacement" />
    <input name="scale" type="float" value="{disp_scale:.4}" />
  </displacement>

  <surfacematerial name="MI_Stocking_Procedural" type="material">
    <input name="surfaceshader" type="surfaceshader" nodename="SR_Stocking_Procedural" />
    <input name="displacementshader" type="displacementshader" nodename="DISP_Stocking_SubD" />
  </surfacematerial>
</materialx>
"#
    )
}
