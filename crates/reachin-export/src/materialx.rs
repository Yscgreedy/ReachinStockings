//! MaterialX 1.39 (`.mtlx`) `open_pbr_surface` shader graph emitter for offline CG pipelines
//! (Arnold, Karma, RenderMan, Blender/Hydra, USD/OpenUSD).

use reachin_core::{OpenPbrSurface, Recipe, WeaveType};

/// Emit a valid MaterialX 1.39 OpenPBR document linking `textures/BaseColor.png`,
/// `textures/Normal.png`, `textures/ORM.png`, `textures/DenierStretchAlpha.png`,
/// and `textures/Displacement16.png`.
pub fn build_materialx(recipe: &Recipe, pbr: &OpenPbrSurface) -> String {
    build_materialx_with_accessories(recipe, pbr, &[])
}

/// Emit MaterialX 1.39 `open_pbr_surface` definitions for the base stocking and
/// each accessory material slot.
pub fn build_materialx_with_accessories(
    recipe: &Recipe,
    pbr: &OpenPbrSurface,
    accessories: &[(String, OpenPbrSurface)],
) -> String {
    let disp_scale = match recipe.textile.weave_type {
        WeaveType::Fishnet => 0.0025,
        WeaveType::MicroRib => 0.0014,
        WeaveType::OpaqueVelvet => 0.0010,
        WeaveType::PlainSheerNylon => 0.0008,
    };

    let base_weight = pbr.base_weight.clamp(0.0, 1.0);
    let base_diffuse_roughness = pbr.base_diffuse_roughness.clamp(0.0, 1.0);
    let specular_weight = pbr.specular_weight.clamp(0.0, 1.0);
    let specular_anisotropy = pbr.specular_roughness_anisotropy.clamp(0.0, 1.0);
    let specular_ior = pbr.specular_ior.clamp(1.0, 2.5);
    let coat_weight = pbr.coat_weight.clamp(0.0, 1.0);
    let coat_roughness = pbr.coat_roughness.clamp(0.0, 1.0);
    let coat_darkening = pbr.coat_darkening.clamp(0.0, 1.0);
    let fuzz_weight = pbr.fuzz_weight.clamp(0.0, 1.0);
    let fuzz_roughness = pbr.fuzz_roughness.clamp(0.0, 1.0);
    let fuzz_color_r = pbr.fuzz_color[0].clamp(0.0, 1.0);
    let fuzz_color_g = pbr.fuzz_color[1].clamp(0.0, 1.0);
    let fuzz_color_b = pbr.fuzz_color[2].clamp(0.0, 1.0);
    let thin_walled = if pbr.geometry_thin_walled {
        "true"
    } else {
        "false"
    };

    format!(
        r#"<?xml version="1.0"?>
<materialx version="1.39" colorspace="lin_rec709">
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

    <image name="img_dsa" type="color4">
      <input name="file" type="filename" value="textures/DenierStretchAlpha.png" colorspace="Raw" />
      <input name="uaddressmode" type="string" value="periodic" />
      <input name="vaddressmode" type="string" value="clamp" />
    </image>
    <separate4 name="sep_dsa" type="multioutput">
      <input name="in" type="color4" nodename="img_dsa" />
    </separate4>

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
    <output name="out_opacity" type="float" nodename="sep_dsa" output="outa" />
    <output name="out_normal" type="vector3" nodename="nm_stocking" />
    <output name="out_ao" type="float" nodename="sep_orm" output="outr" />
    <output name="out_roughness" type="float" nodename="sep_orm" output="outg" />
    <output name="out_metalness" type="float" nodename="sep_orm" output="outb" />
    <output name="out_displacement" type="float" nodename="disp_centered" />
  </nodegraph>

  <open_pbr_surface name="SR_Stocking_OpenPBR" type="surfaceshader">
    <input name="base_weight" type="float" value="{base_weight:.3}" />
    <input name="base_color" type="color3" nodegraph="NG_ReachinStocking" output="out_color" />
    <input name="base_diffuse_roughness" type="float" value="{base_diffuse_roughness:.3}" />
    <input name="specular_weight" type="float" value="{specular_weight:.3}" />
    <input name="specular_roughness" type="float" nodegraph="NG_ReachinStocking" output="out_roughness" />
    <input name="specular_roughness_anisotropy" type="float" value="{specular_anisotropy:.3}" />
    <input name="specular_ior" type="float" value="{specular_ior:.3}" />
    <input name="coat_weight" type="float" value="{coat_weight:.3}" />
    <input name="coat_roughness" type="float" value="{coat_roughness:.3}" />
    <input name="coat_darkening" type="float" value="{coat_darkening:.3}" />
    <input name="fuzz_weight" type="float" value="{fuzz_weight:.3}" />
    <input name="fuzz_color" type="color3" value="{fuzz_color_r:.3}, {fuzz_color_g:.3}, {fuzz_color_b:.3}" />
    <input name="fuzz_roughness" type="float" value="{fuzz_roughness:.3}" />
    <input name="geometry_thin_walled" type="boolean" value="{thin_walled}" />
    <input name="geometry_opacity" type="float" nodegraph="NG_ReachinStocking" output="out_opacity" />
    <input name="geometry_normal" type="vector3" nodegraph="NG_ReachinStocking" output="out_normal" />
  </open_pbr_surface>

  <displacement name="DISP_Stocking_SubD" type="displacementshader">
    <input name="displacement" type="float" nodegraph="NG_ReachinStocking" output="out_displacement" />
    <input name="scale" type="float" value="{disp_scale:.4}" />
  </displacement>

  <surfacematerial name="MI_Stocking_OpenPBR" type="material">
    <input name="surfaceshader" type="surfaceshader" nodename="SR_Stocking_OpenPBR" />
    <input name="displacementshader" type="displacementshader" nodename="DISP_Stocking_SubD" />
  </surfacematerial>
{acc_xml}</materialx>
"#,
        acc_xml = {
            let mut xml = String::new();
            for (idx, (name, apbr)) in accessories.iter().enumerate() {
                let safe = format!("Acc_{idx}_{}", name.replace(|c: char| !c.is_ascii_alphanumeric(), "_"));
                xml.push_str(&format!(
                    r#"  <open_pbr_surface name="SR_{safe}" type="surfaceshader">
    <input name="base_weight" type="float" value="1.000" />
    <input name="base_color" type="color3" value="{:.3}, {:.3}, {:.3}" />
    <input name="base_metalness" type="float" value="{:.3}" />
    <input name="specular_roughness" type="float" value="{:.3}" />
    <input name="coat_weight" type="float" value="{:.3}" />
    <input name="coat_roughness" type="float" value="{:.3}" />
    <input name="fuzz_weight" type="float" value="{:.3}" />
    <input name="geometry_opacity" type="float" value="{:.3}" />
  </open_pbr_surface>
  <surfacematerial name="MI_{safe}" type="material">
    <input name="surfaceshader" type="surfaceshader" nodename="SR_{safe}" />
  </surfacematerial>
"#,
                    apbr.base_color[0].clamp(0.0, 1.0),
                    apbr.base_color[1].clamp(0.0, 1.0),
                    apbr.base_color[2].clamp(0.0, 1.0),
                    apbr.base_metalness.clamp(0.0, 1.0),
                    apbr.specular_roughness.clamp(0.04, 1.0),
                    apbr.coat_weight.clamp(0.0, 1.0),
                    apbr.coat_roughness.clamp(0.04, 1.0),
                    apbr.fuzz_weight.clamp(0.0, 1.0),
                    apbr.geometry_opacity.clamp(0.0, 1.0),
                ));
            }
            xml
        }
    )
}
