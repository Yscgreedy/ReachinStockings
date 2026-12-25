//! Portable, opt-in display pose and view data. Engineering assets stay in bind pose.

use glam::{Mat4, Quat, Vec3};
use reachin_body::{MAX_JOINTS, Skeleton, evaluate_pose};
use reachin_core::{LightingPreset, PosePreset, Recipe};
use serde_json::{Value, json};

pub(crate) const SIDECAR_FILE: &str = "display_scene.json";
pub(crate) const DISPLAY_GLB: &str = "stocking_display.glb";
pub(crate) const CAMERA_NAME: &str = "ReachinDisplayCamera";
pub(crate) const POSE_ACTION: &str = "ReachinStaticDisplayPose";
pub(crate) const POSE_HOLD_SECONDS: f32 = 1.0 / 30.0;
pub(crate) const VERTICAL_FOV: f32 = 40.0_f32.to_radians();
pub(crate) const NEAR_METERS: f32 = 0.015;
pub(crate) const FAR_METERS: f32 = 25.0;

/// Perspective camera in the exported model's right-handed Y-up metre space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DisplayCamera {
    pub eye_m: [f32; 3],
    pub target_m: [f32; 3],
}

impl Default for DisplayCamera {
    fn default() -> Self {
        let target = Vec3::new(0.0, 0.50, 0.02);
        let (sy, cy) = 0.36_f32.sin_cos();
        let (sp, cp) = 0.14_f32.sin_cos();
        let eye = target + 1.52 * Vec3::new(cp * sy, sp, cp * cy);
        Self {
            eye_m: eye.to_array(),
            target_m: target.to_array(),
        }
    }
}

impl DisplayCamera {
    fn rotation(self) -> Result<Quat, String> {
        let eye = Vec3::from(self.eye_m);
        let target = Vec3::from(self.target_m);
        let offset = target - eye;
        let forward = offset.normalize_or_zero();
        if !eye.is_finite()
            || !target.is_finite()
            || eye.abs().max_element().max(target.abs().max_element()) > 100.0
            || offset.length_squared() < 0.01_f32.powi(2)
            || forward.cross(Vec3::Y).length_squared() < 1e-6
        {
            return Err("Display camera needs finite eye and target coordinates within ±100 m, separated by at least 1 cm, with a nonvertical view direction".into());
        }
        Ok(Quat::from_mat4(&Mat4::look_at_rh(eye, target, Vec3::Y).inverse()).normalize())
    }
}

pub(crate) struct DisplayJoint {
    pub(crate) name: &'static str,
    pub(crate) parent: Option<usize>,
    pub(crate) translation_m: [f32; 3],
    pub(crate) rotation_xyzw: [f32; 4],
}

pub(crate) struct DisplayScene {
    pub(crate) camera: DisplayCamera,
    pub(crate) camera_rotation_xyzw: [f32; 4],
    pub(crate) joints: Vec<DisplayJoint>,
    preset: PosePreset,
    lighting: LightingPreset,
}

impl DisplayScene {
    pub(crate) fn new(recipe: &Recipe, skeleton: &Skeleton, camera: DisplayCamera) -> Result<Self, String> {
        if recipe.pose.animate_walk {
            return Err("Display scene exports a static pose; turn off Walk Cycle first".into());
        }
        if skeleton.joint_count() == 0 || skeleton.joint_count() > MAX_JOINTS {
            return Err("Unsupported display skeleton joint count".into());
        }
        let camera_rotation_xyzw = camera.rotation()?.to_array();
        let palette = evaluate_pose(skeleton, &recipe.pose, 0.0);
        let posed_world: Vec<_> = skeleton.joints.iter().zip(palette.matrices).map(|(joint, skin)| {
            Mat4::from_cols_array_2d(&skin) * joint.inverse_bind_matrix.inverse()
        }).collect();
        let joints = skeleton.joints.iter().enumerate().map(|(index, joint)| {
            let matrix = match joint.parent {
                Some(parent) if parent < index => posed_world[parent].inverse() * posed_world[index],
                Some(_) => return Err("Display skeleton must list parents before children".to_owned()),
                None => posed_world[index],
            };
            if !matrix.is_finite() || matrix.determinant() <= 0.0 {
                return Err(format!("Invalid display transform for {}", joint.name));
            }
            let (scale, rotation, translation) = matrix.to_scale_rotation_translation();
            if !scale.abs_diff_eq(Vec3::ONE, 1e-4) || !rotation.is_finite() || !translation.is_finite() {
                return Err(format!("Display transform for {} is not a finite rigid transform", joint.name));
            }
            Ok(DisplayJoint {
                name: joint.name,
                parent: joint.parent,
                translation_m: translation.to_array(),
                rotation_xyzw: rotation.normalize().to_array(),
            })
        }).collect::<Result<_, _>>()?;
        Ok(Self {
            camera,
            camera_rotation_xyzw,
            joints,
            preset: recipe.pose.preset,
            lighting: recipe.style.lighting,
        })
    }

    pub(crate) fn sidecar(&self) -> Value {
        let joints: Vec<_> = self.joints.iter().map(|joint| json!({
            "name": joint.name,
            "parent_index": joint.parent,
            "translation_m": joint.translation_m,
            "rotation_xyzw": joint.rotation_xyzw,
        })).collect();
        json!({
            "schema": "reachin.display_scene",
            "version": 1,
            "coordinates": {
                "handedness": "right",
                "up": "+Y",
                "length_unit": "metre",
                "transform_space": "parent_local",
            },
            "assets": {
                "engineering_glb": "stocking_lod0.glb",
                "display_glb": DISPLAY_GLB,
                "includes_body_mesh": false,
            },
            "camera": {
                "name": CAMERA_NAME,
                "projection": "perspective",
                "eye_m": self.camera.eye_m,
                "target_m": self.camera.target_m,
                "rotation_xyzw": self.camera_rotation_xyzw,
                "vertical_fov_rad": VERTICAL_FOV,
                "near_m": NEAR_METERS,
                "far_m": FAR_METERS,
            },
            "pose": {
                "kind": "static_preview_fk",
                "preset": self.preset,
                "action": POSE_ACTION,
                "hold_seconds": POSE_HOLD_SECONDS,
                "simulation_included": false,
                "joints": joints,
            },
            "lighting": {
                "studio_preset": self.lighting,
                "application": "advisory_only",
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reachin_body::Skeleton;

    #[test]
    fn camera_looks_at_target_and_rejects_invalid_views() {
        let camera = DisplayCamera::default();
        let expected = (Vec3::from(camera.target_m) - Vec3::from(camera.eye_m)).normalize();
        assert!((camera.rotation().unwrap() * Vec3::NEG_Z).abs_diff_eq(expected, 1e-6));
        for (eye_m, target_m) in [
            ([0.; 3], [0.; 3]),
            ([0., 1., 0.], [0.; 3]),
            ([f32::NAN, 1., 1.], [0.; 3]),
            ([101., 1., 1.], [0.; 3]),
        ] {
            assert!(DisplayCamera { eye_m, target_m }.rotation().is_err());
        }
    }

    #[test]
    fn portable_pose_reconstructs_the_exact_preview_palette() {
        let skeleton = Skeleton::ue5_lower_body_reference();
        let mut recipe = Recipe::default();
        for preset in PosePreset::ALL {
            recipe.pose.preset = preset;
            recipe.pose.knee_bend = if preset == PosePreset::APose { 0.0 } else { 0.12 };
            recipe.pose.hip_shift = if preset == PosePreset::APose { 0.0 } else { -0.35 };
            let display = DisplayScene::new(&recipe, &skeleton, DisplayCamera::default()).unwrap();
            let palette = evaluate_pose(&skeleton, &recipe.pose, 0.0);
            let mut world = Vec::new();
            for (i, joint) in display.joints.iter().enumerate() {
                let mut pose = Mat4::from_rotation_translation(
                    Quat::from_array(joint.rotation_xyzw),
                    Vec3::from_array(joint.translation_m),
                );
                if let Some(parent) = joint.parent {
                    pose = world[parent] * pose;
                }
                let skin = pose * skeleton.joints[i].inverse_bind_matrix;
                assert!(skin.abs_diff_eq(Mat4::from_cols_array_2d(&palette.matrices[i]), 2e-6));
                world.push(pose);
            }
        }
    }
}
