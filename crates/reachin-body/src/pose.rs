//! Real-time 14-bone Forward Kinematics (FK) pose solver for the UE5/MetaHuman
//! lower-body skeleton. Produces GPU skinning matrices (`world * inverse_bind`)
//! plus posed foot XZ coordinates for dynamic floor contact shadows.

use std::f32::consts::TAU;

use glam::{EulerRot, Mat4, Quat, Vec3};
use reachin_core::{PoseParams, PosePreset};

use crate::skeleton::{Skeleton, bones};

/// Fixed GPU skinning palette size matching `stocking.wgsl` (`array<mat4x4<f32>, 16>`).
pub const MAX_JOINTS: usize = 16;

/// Evaluated GPU skinning palette, dynamic floor shadow anchors, and normalized joint flexion.
#[derive(Debug, Clone, Copy)]
pub struct SkinPalette {
    pub matrices: [[[f32; 4]; 4]; MAX_JOINTS],
    pub foot_l_xz: [f32; 2],
    pub foot_r_xz: [f32; 2],
    /// Normalized joint flexion driving dynamic stocking stretch:
    /// `[knee_l, knee_r, hip_l, hip_r]`, each in `[0.0, 1.0]`.
    pub joint_flex: [f32; 4],
    /// Normalized ankle flexion driving anterior/posterior micro-wrinkles:
    /// `[dorsi_l, dorsi_r, plantar_l, plantar_r]`, each in `[0.0, 1.0]`.
    pub ankle_flex: [f32; 4],
    /// World-space leg capsule joints `[l_hip, l_knee, l_ankle, r_hip, r_knee, r_ankle]`.
    /// `xyz` = world position, `w` = reference capsule radius (metres).
    pub leg_joints: [[f32; 4]; 6],
}

impl Default for SkinPalette {
    fn default() -> Self {
        Self {
            matrices: [Mat4::IDENTITY.to_cols_array_2d(); MAX_JOINTS],
            foot_l_xz: [0.092, 0.088],
            foot_r_xz: [-0.092, 0.088],
            joint_flex: [0.0; 4],
            ankle_flex: [0.0; 4],
            leg_joints: [
                [0.092, 0.88, 0.0, 0.078],
                [0.092, 0.48, 0.0, 0.052],
                [0.092, 0.08, 0.0, 0.036],
                [-0.092, 0.88, 0.0, 0.078],
                [-0.092, 0.48, 0.0, 0.052],
                [-0.092, 0.08, 0.0, 0.036],
            ],
        }
    }
}

#[inline]
fn quintic_smoothstep(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    x * x * x * (x * (x * 6.0 - 15.0) + 10.0)
}

/// Snapshot of evaluated local joint rotations, pelvis offset, and normalized flexion.
#[derive(Debug, Clone)]
pub struct LocalPose {
    pub rotations: Vec<Quat>,
    pub pelvis_offset: Vec3,
    pub joint_flex: [f32; 4],
    pub ankle_flex: [f32; 4],
    pub is_pure_apose: bool,
}

/// Evaluate local-space joint pose data for `pose` at `time_sec`.
pub fn sample_local_pose(skeleton: &Skeleton, pose: &PoseParams, time_sec: f32) -> LocalPose {
    let n = skeleton.joint_count().min(MAX_JOINTS);
    let (rotations, pelvis_offset, joint_flex, ankle_flex, is_pure_apose) =
        eval_local_pose(n, pose, time_sec, 1e-4);
    LocalPose {
        rotations,
        pelvis_offset,
        joint_flex,
        ankle_flex,
        is_pure_apose,
    }
}

/// Smoothly blend two [`LocalPose`] snapshots using quintic ease-in-out and per-bone slerp.
pub fn blend_local_poses(from: &LocalPose, to: &LocalPose, blend_t: f32) -> LocalPose {
    let t = blend_t.clamp(0.0, 1.0);
    if t <= 0.0 {
        return from.clone();
    }
    if t >= 1.0 {
        return to.clone();
    }
    let alpha = quintic_smoothstep(t);
    let n = from.rotations.len().min(to.rotations.len());
    let mut rotations = Vec::with_capacity(n);
    for i in 0..n {
        rotations.push(from.rotations[i].slerp(to.rotations[i], alpha));
    }
    let pelvis_offset = from.pelvis_offset.lerp(to.pelvis_offset, alpha);
    let joint_flex = [
        from.joint_flex[0] + (to.joint_flex[0] - from.joint_flex[0]) * alpha,
        from.joint_flex[1] + (to.joint_flex[1] - from.joint_flex[1]) * alpha,
        from.joint_flex[2] + (to.joint_flex[2] - from.joint_flex[2]) * alpha,
        from.joint_flex[3] + (to.joint_flex[3] - from.joint_flex[3]) * alpha,
    ];
    let ankle_flex = [
        from.ankle_flex[0] + (to.ankle_flex[0] - from.ankle_flex[0]) * alpha,
        from.ankle_flex[1] + (to.ankle_flex[1] - from.ankle_flex[1]) * alpha,
        from.ankle_flex[2] + (to.ankle_flex[2] - from.ankle_flex[2]) * alpha,
        from.ankle_flex[3] + (to.ankle_flex[3] - from.ankle_flex[3]) * alpha,
    ];
    LocalPose {
        rotations,
        pelvis_offset,
        joint_flex,
        ankle_flex,
        is_pure_apose: from.is_pure_apose && to.is_pure_apose,
    }
}

/// Run FK + auto floor-grounding on a [`LocalPose`] snapshot to produce a GPU [`SkinPalette`].
pub fn solve_local_pose(skeleton: &Skeleton, local: &LocalPose) -> SkinPalette {
    solve_fk(
        skeleton,
        &local.rotations,
        local.pelvis_offset,
        local.joint_flex,
        local.ankle_flex,
        (!local.is_pure_apose).then_some(0.022),
    )
}

/// Use a single ground plane throughout a simulated motion. Switching from the
/// unshifted bind pose to the preview floor injects a velocity impulse at rest.
pub fn evaluate_motion(skeleton: &Skeleton, pose: &PoseParams) -> SkinPalette {
    let n = skeleton.joint_count().min(MAX_JOINTS);
    let (rotations, offset, flex, ankle_flex, _) = eval_local_pose(n, pose, 0., 0.);
    let height = [bones::FOOT_L, bones::BALL_L, bones::FOOT_R, bones::BALL_R]
        .into_iter()
        .filter_map(|i| skeleton.joints.get(i).map(|joint| joint.world_position.y))
        .reduce(f32::min);
    solve_fk(skeleton, &rotations, offset, flex, ankle_flex, height)
}

/// Smoothly blend two motion poses using the same single bind-pose ground plane
/// as [`evaluate_motion`], avoiding floor-shift velocity impulses at `t = 0`.
pub fn evaluate_motion_blended(
    skeleton: &Skeleton,
    from: &PoseParams,
    to: &PoseParams,
    blend_t: f32,
) -> SkinPalette {
    let n = skeleton.joint_count().min(MAX_JOINTS);
    let (rot_a, off_a, flex_a, ankle_a, pure_a) = eval_local_pose(n, from, 0., 0.);
    let (rot_b, off_b, flex_b, ankle_b, pure_b) = eval_local_pose(n, to, 0., 0.);
    let from_local = LocalPose {
        rotations: rot_a,
        pelvis_offset: off_a,
        joint_flex: flex_a,
        ankle_flex: ankle_a,
        is_pure_apose: pure_a,
    };
    let to_local = LocalPose {
        rotations: rot_b,
        pelvis_offset: off_b,
        joint_flex: flex_b,
        ankle_flex: ankle_b,
        is_pure_apose: pure_b,
    };
    let blended = blend_local_poses(&from_local, &to_local, blend_t);
    let height = [bones::FOOT_L, bones::BALL_L, bones::FOOT_R, bones::BALL_R]
        .into_iter()
        .filter_map(|i| skeleton.joints.get(i).map(|joint| joint.world_position.y))
        .reduce(f32::min);
    solve_fk(
        skeleton,
        &blended.rotations,
        blended.pelvis_offset,
        blended.joint_flex,
        blended.ankle_flex,
        height,
    )
}

/// Smoothly blend between two [`PoseParams`] using quintic ease-in-out, per-bone
/// quaternion slerp, blended pelvis offset, blended `joint_flex`, and auto floor-grounding.
pub fn evaluate_pose_blended(
    skeleton: &Skeleton,
    from: &PoseParams,
    to: &PoseParams,
    blend_t: f32,
    time_sec: f32,
) -> SkinPalette {
    let t = blend_t.clamp(0.0, 1.0);
    if t <= 0.0 {
        return evaluate_pose(skeleton, from, time_sec);
    }
    if t >= 1.0 {
        return evaluate_pose(skeleton, to, time_sec);
    }
    let from_local = sample_local_pose(skeleton, from, time_sec);
    let to_local = sample_local_pose(skeleton, to, time_sec);
    let blended = blend_local_poses(&from_local, &to_local, t);
    solve_local_pose(skeleton, &blended)
}

#[inline]
fn deg(d: f32) -> f32 {
    d.to_radians()
}

/// Evaluate local bone rotations, root pelvis offset, normalized joint flexion
/// `[knee_l, knee_r, hip_l, hip_r]`, ankle flexion `[dorsi_l, dorsi_r, plantar_l, plantar_r]`,
/// and whether the pose is pure identity A-Pose.
fn eval_local_pose(
    n: usize,
    pose: &PoseParams,
    time_sec: f32,
    dead_zone: f32,
) -> (Vec<Quat>, Vec3, [f32; 4], [f32; 4], bool) {
    let mut local_rot = vec![Quat::IDENTITY; n];
    let mut pelvis_offset = Vec3::ZERO;
    let mut thigh_l_deg = 0.0f32;
    let mut thigh_r_deg = 0.0f32;
    let mut knee_l_deg = 0.0f32;
    let mut knee_r_deg = 0.0f32;

    let set_rot = |rots: &mut [Quat], idx: usize, pitch_x: f32, yaw_y: f32, roll_z: f32| {
        if idx < rots.len() {
            rots[idx] = Quat::from_euler(EulerRot::XYZ, pitch_x, yaw_y, roll_z);
        }
    };

    if pose.animate_walk {
        let phase = time_sec * 1.15 * TAU;
        let s = phase.sin();
        let c = phase.cos();

        // Natural runway walk cycle.
        thigh_l_deg = -26.0 * s - 4.0;
        thigh_r_deg = 26.0 * s - 4.0;
        knee_l_deg = 18.0 + 28.0 * (-c).max(0.0);
        knee_r_deg = 18.0 + 28.0 * c.max(0.0);
        let thigh_l_x = deg(thigh_l_deg);
        let thigh_r_x = deg(thigh_r_deg);
        let knee_l_x = deg(knee_l_deg);
        let knee_r_x = deg(knee_r_deg);
        let ankle_l_x = deg(12.0 * s + 10.0 * c.max(0.0));
        let ankle_r_x = deg(-12.0 * s + 10.0 * (-c).max(0.0));

        pelvis_offset = Vec3::new(0.018 * s, 0.014 * (2.0 * phase).cos().abs(), 0.0);
        set_rot(&mut local_rot, bones::PELVIS, deg(2.5), deg(6.5 * s), deg(-4.0 * s));

        set_rot(&mut local_rot, bones::THIGH_L, thigh_l_x, deg(3.0), deg(-3.0));
        set_rot(&mut local_rot, bones::CALF_L, knee_l_x, 0.0, 0.0);
        set_rot(&mut local_rot, bones::FOOT_L, ankle_l_x, deg(4.0), 0.0);
        set_rot(&mut local_rot, bones::BALL_L, deg(-ankle_l_x.max(0.0) * 0.45), 0.0, 0.0);

        set_rot(&mut local_rot, bones::THIGH_R, thigh_r_x, deg(-3.0), deg(3.0));
        set_rot(&mut local_rot, bones::CALF_R, knee_r_x, 0.0, 0.0);
        set_rot(&mut local_rot, bones::FOOT_R, ankle_r_x, deg(-4.0), 0.0);
        set_rot(&mut local_rot, bones::BALL_R, deg(-ankle_r_x.max(0.0) * 0.45), 0.0, 0.0);
    } else {
        match pose.preset {
            PosePreset::APose => {
                // Bind pose identity.
            }
            PosePreset::Relaxed => {
                pelvis_offset = Vec3::new(0.010, 0.0, 0.0);
                set_rot(&mut local_rot, bones::PELVIS, deg(1.5), deg(-2.0), deg(-2.5));
                // Left leg carries slightly more weight.
                thigh_l_deg = -2.5;
                knee_l_deg = 4.5;
                set_rot(&mut local_rot, bones::THIGH_L, deg(thigh_l_deg), deg(4.0), deg(1.5));
                set_rot(&mut local_rot, bones::CALF_L, deg(knee_l_deg), 0.0, 0.0);
                set_rot(&mut local_rot, bones::FOOT_L, deg(-2.0), deg(5.0), 0.0);
                // Right leg softly bent & turned out.
                thigh_r_deg = -7.5;
                knee_r_deg = 12.0;
                set_rot(&mut local_rot, bones::THIGH_R, deg(thigh_r_deg), deg(-8.0), deg(-2.5));
                set_rot(&mut local_rot, bones::CALF_R, deg(knee_r_deg), 0.0, 0.0);
                set_rot(&mut local_rot, bones::FOOT_R, deg(-4.0), deg(-7.0), 0.0);
            }
            PosePreset::Contrapposto => {
                pelvis_offset = Vec3::new(0.028, -0.010, 0.0);
                set_rot(&mut local_rot, bones::PELVIS, deg(3.0), deg(-7.0), deg(-6.5));
                // Supporting left leg.
                thigh_l_deg = -3.0;
                knee_l_deg = 4.0;
                set_rot(&mut local_rot, bones::THIGH_L, deg(thigh_l_deg), deg(5.0), deg(5.5));
                set_rot(&mut local_rot, bones::CALF_L, deg(knee_l_deg), 0.0, 0.0);
                set_rot(&mut local_rot, bones::FOOT_L, deg(-1.0), deg(6.0), 0.0);
                // Poised right leg bent forward on ball of foot.
                thigh_r_deg = -20.0;
                knee_r_deg = 32.0;
                set_rot(&mut local_rot, bones::THIGH_R, deg(thigh_r_deg), deg(-10.0), deg(-4.0));
                set_rot(&mut local_rot, bones::CALF_R, deg(knee_r_deg), 0.0, 0.0);
                set_rot(&mut local_rot, bones::FOOT_R, deg(22.0), deg(-8.0), 0.0);
                set_rot(&mut local_rot, bones::BALL_R, deg(-24.0), 0.0, 0.0);
            }
            PosePreset::HighHeel => {
                set_rot(&mut local_rot, bones::PELVIS, deg(4.0), deg(-3.0), deg(-2.0));
                // Graceful arched high-heel stance.
                thigh_l_deg = -6.0;
                knee_l_deg = 10.0;
                set_rot(&mut local_rot, bones::THIGH_L, deg(thigh_l_deg), deg(4.0), deg(2.0));
                set_rot(&mut local_rot, bones::CALF_L, deg(knee_l_deg), 0.0, 0.0);
                set_rot(&mut local_rot, bones::FOOT_L, deg(34.0), deg(5.0), 0.0);
                set_rot(&mut local_rot, bones::BALL_L, deg(-32.0), 0.0, 0.0);

                thigh_r_deg = -10.0;
                knee_r_deg = 15.0;
                set_rot(&mut local_rot, bones::THIGH_R, deg(thigh_r_deg), deg(-6.0), deg(-1.5));
                set_rot(&mut local_rot, bones::CALF_R, deg(knee_r_deg), 0.0, 0.0);
                set_rot(&mut local_rot, bones::FOOT_R, deg(36.0), deg(-6.0), 0.0);
                set_rot(&mut local_rot, bones::BALL_R, deg(-34.0), 0.0, 0.0);
            }
            PosePreset::WalkStride => {
                pelvis_offset = Vec3::new(0.014, 0.0, 0.0);
                set_rot(&mut local_rot, bones::PELVIS, deg(3.5), deg(9.0), deg(-4.0));
                // Leading left leg.
                thigh_l_deg = -28.0;
                knee_l_deg = 16.0;
                set_rot(&mut local_rot, bones::THIGH_L, deg(thigh_l_deg), deg(2.0), deg(-2.0));
                set_rot(&mut local_rot, bones::CALF_L, deg(knee_l_deg), 0.0, 0.0);
                set_rot(&mut local_rot, bones::FOOT_L, deg(-8.0), deg(3.0), 0.0);
                // Trailing right leg pushing off ball.
                thigh_r_deg = 20.0;
                knee_r_deg = 24.0;
                set_rot(&mut local_rot, bones::THIGH_R, deg(thigh_r_deg), deg(-4.0), deg(2.0));
                set_rot(&mut local_rot, bones::CALF_R, deg(knee_r_deg), 0.0, 0.0);
                set_rot(&mut local_rot, bones::FOOT_R, deg(28.0), deg(-4.0), 0.0);
                set_rot(&mut local_rot, bones::BALL_R, deg(-26.0), 0.0, 0.0);
            }
            PosePreset::Seated => {
                set_rot(&mut local_rot, bones::PELVIS, deg(2.0), deg(-2.0), 0.0);
                // Upright seated posture: near-horizontal thighs, vertical shins, feet flat.
                thigh_l_deg = -88.0;
                knee_l_deg = 91.0;
                set_rot(&mut local_rot, bones::THIGH_L, deg(thigh_l_deg), deg(2.0), deg(-4.5));
                set_rot(&mut local_rot, bones::CALF_L, deg(knee_l_deg), 0.0, deg(2.5));
                set_rot(&mut local_rot, bones::FOOT_L, deg(-5.0), deg(3.0), 0.0);

                thigh_r_deg = -89.5;
                knee_r_deg = 94.0;
                set_rot(&mut local_rot, bones::THIGH_R, deg(thigh_r_deg), deg(-2.0), deg(4.5));
                set_rot(&mut local_rot, bones::CALF_R, deg(knee_r_deg), 0.0, deg(-2.5));
                set_rot(&mut local_rot, bones::FOOT_R, deg(-6.5), deg(-3.0), 0.0);
            }
            PosePreset::SeatedCrossed => {
                // High-stool seated crossed posture (Ref 2): slightly tilted pelvis,
                // trailing right leg extended diagonally, forward left leg raised and crossed cleanly in front.
                set_rot(&mut local_rot, bones::PELVIS, deg(4.0), deg(-10.0), deg(-3.0));
                thigh_l_deg = -80.0;
                knee_l_deg = 94.0;
                set_rot(&mut local_rot, bones::THIGH_L, deg(thigh_l_deg), deg(4.0), deg(-6.0));
                set_rot(&mut local_rot, bones::CALF_L, deg(knee_l_deg), deg(-3.0), deg(4.0));
                set_rot(&mut local_rot, bones::FOOT_L, deg(-12.0), deg(4.0), 0.0);

                thigh_r_deg = -58.0;
                knee_r_deg = 62.0;
                set_rot(&mut local_rot, bones::THIGH_R, deg(thigh_r_deg), deg(-4.0), deg(6.0));
                set_rot(&mut local_rot, bones::CALF_R, deg(knee_r_deg), deg(2.0), deg(-3.0));
                set_rot(&mut local_rot, bones::FOOT_R, deg(-14.0), deg(-5.0), 0.0);
            }
            PosePreset::Squat => {
                set_rot(&mut local_rot, bones::PELVIS, deg(16.0), 0.0, 0.0);
                thigh_l_deg = -102.0;
                knee_l_deg = 116.0;
                set_rot(&mut local_rot, bones::THIGH_L, deg(thigh_l_deg), deg(12.0), deg(-5.0));
                set_rot(&mut local_rot, bones::CALF_L, deg(knee_l_deg), 0.0, 0.0);
                set_rot(&mut local_rot, bones::FOOT_L, deg(-28.0), deg(6.0), 0.0);
                set_rot(&mut local_rot, bones::BALL_L, deg(4.0), 0.0, 0.0);

                thigh_r_deg = -102.0;
                knee_r_deg = 116.0;
                set_rot(&mut local_rot, bones::THIGH_R, deg(thigh_r_deg), deg(-12.0), deg(5.0));
                set_rot(&mut local_rot, bones::CALF_R, deg(knee_r_deg), 0.0, 0.0);
                set_rot(&mut local_rot, bones::FOOT_R, deg(-28.0), deg(-6.0), 0.0);
                set_rot(&mut local_rot, bones::BALL_R, deg(4.0), 0.0, 0.0);
            }
        }
    }

    // Additive user fine-tuning sliders (no-op in pure A-Pose with zero overrides).
    let kb = pose.knee_bend.clamp(0.0, 1.0);
    if kb > dead_zone {
        thigh_l_deg -= kb * 38.0;
        thigh_r_deg -= kb * 38.0;
        knee_l_deg += kb * 56.0;
        knee_r_deg += kb * 56.0;
        let extra_thigh = Quat::from_rotation_x(deg(-kb * 38.0));
        let extra_calf = Quat::from_rotation_x(deg(kb * 56.0));
        local_rot[bones::THIGH_L] *= extra_thigh;
        local_rot[bones::THIGH_R] *= extra_thigh;
        local_rot[bones::CALF_L] *= extra_calf;
        local_rot[bones::CALF_R] *= extra_calf;
    }

    let hs = pose.hip_shift.clamp(-1.0, 1.0);
    if hs.abs() > dead_zone {
        pelvis_offset.x += hs * 0.045;
        local_rot[bones::PELVIS] *= Quat::from_rotation_z(deg(-hs * 8.0));
        local_rot[bones::THIGH_L] *= Quat::from_rotation_z(deg(hs * 6.5));
        local_rot[bones::THIGH_R] *= Quat::from_rotation_z(deg(hs * 6.5));
    }

    let ha = pose.heel_arch.clamp(0.0, 1.0);
    if ha > dead_zone {
        let extra_foot = Quat::from_rotation_x(deg(ha * 34.0));
        let extra_ball = Quat::from_rotation_x(deg(-ha * 30.0));
        local_rot[bones::FOOT_L] *= extra_foot;
        local_rot[bones::FOOT_R] *= extra_foot;
        local_rot[bones::BALL_L] *= extra_ball;
        local_rot[bones::BALL_R] *= extra_ball;
    }

    let joint_flex = [
        (knee_l_deg / 120.0).clamp(0.0, 1.0),
        (knee_r_deg / 120.0).clamp(0.0, 1.0),
        (-thigh_l_deg / 100.0).clamp(0.0, 1.0),
        (-thigh_r_deg / 100.0).clamp(0.0, 1.0),
    ];

    let ankle_x_deg = |idx: usize| -> f32 {
        if idx < local_rot.len() {
            local_rot[idx].to_euler(EulerRot::XYZ).0.to_degrees()
        } else {
            0.0
        }
    };
    let foot_l_deg = ankle_x_deg(bones::FOOT_L);
    let foot_r_deg = ankle_x_deg(bones::FOOT_R);
    let ankle_flex = [
        ((-foot_l_deg) / 22.0).clamp(0.0, 1.0),
        ((-foot_r_deg) / 22.0).clamp(0.0, 1.0),
        (foot_l_deg / 36.0).clamp(0.0, 1.0),
        (foot_r_deg / 36.0).clamp(0.0, 1.0),
    ];

    let is_pure_apose = !pose.animate_walk
        && matches!(pose.preset, PosePreset::APose)
        && kb <= dead_zone
        && hs.abs() <= dead_zone
        && ha <= dead_zone;

    (
        local_rot,
        pelvis_offset,
        joint_flex,
        if is_pure_apose { [0.0; 4] } else { ankle_flex },
        is_pure_apose,
    )
}

/// Evaluate Forward Kinematics, auto floor-grounding, and GPU skinning matrices.
fn solve_fk(
    skeleton: &Skeleton,
    local_rot: &[Quat],
    pelvis_offset: Vec3,
    joint_flex: [f32; 4],
    ankle_flex: [f32; 4],
    ground_height: Option<f32>,
) -> SkinPalette {
    let n = skeleton.joint_count().min(MAX_JOINTS).min(local_rot.len());
    let mut world = vec![Mat4::IDENTITY; n];
    for (i, j) in skeleton.joints.iter().take(n).enumerate() {
        let t = j.local_translation
            + if i == bones::PELVIS {
                pelvis_offset
            } else {
                Vec3::ZERO
            };
        let local = Mat4::from_rotation_translation(local_rot[i], t);
        world[i] = match j.parent {
            Some(p) if p < i => world[p] * local,
            _ => local,
        };
    }

    let ground_shift = ground_height.map_or(0., |height| {
        let foot_ys = [bones::FOOT_L, bones::BALL_L, bones::FOOT_R, bones::BALL_R]
            .into_iter()
            .filter(|&i| i < n)
            .map(|i| world[i].w_axis.y);
        let min_y = foot_ys.fold(f32::INFINITY, f32::min);
        if min_y.is_finite() {
            height - min_y
        } else {
            0.0
        }
    });

    let mut matrices = [Mat4::IDENTITY.to_cols_array_2d(); MAX_JOINTS];
    if ground_shift.abs() > 1e-6 {
        let shift_mat = Mat4::from_translation(Vec3::new(0.0, ground_shift, 0.0));
        for wm in &mut world {
            *wm = shift_mat * *wm;
        }
    }

    for (i, j) in skeleton.joints.iter().take(n).enumerate() {
        let skin_mat = world[i] * j.inverse_bind_matrix;
        matrices[i] = skin_mat.to_cols_array_2d();
    }

    let foot_pos = |a: usize, b: usize| -> [f32; 2] {
        if a < n && b < n {
            let p = (world[a].w_axis + world[b].w_axis) * 0.5;
            [p.x, p.z]
        } else {
            [0.0, 0.088]
        }
    };

    let joint_pt = |idx: usize, radius: f32, fallback: [f32; 3]| -> [f32; 4] {
        if idx < n {
            let p = world[idx].w_axis;
            [p.x, p.y, p.z, radius]
        } else {
            [fallback[0], fallback[1], fallback[2], radius]
        }
    };
    let leg_joints = [
        joint_pt(bones::THIGH_L, 0.078, [0.092, 0.88, 0.0]),
        joint_pt(bones::CALF_L, 0.052, [0.092, 0.48, 0.0]),
        joint_pt(bones::FOOT_L, 0.036, [0.092, 0.08, 0.0]),
        joint_pt(bones::THIGH_R, 0.078, [-0.092, 0.88, 0.0]),
        joint_pt(bones::CALF_R, 0.052, [-0.092, 0.48, 0.0]),
        joint_pt(bones::FOOT_R, 0.036, [-0.092, 0.08, 0.0]),
    ];

    SkinPalette {
        matrices,
        foot_l_xz: foot_pos(bones::FOOT_L, bones::BALL_L),
        foot_r_xz: foot_pos(bones::FOOT_R, bones::BALL_R),
        joint_flex,
        ankle_flex,
        leg_joints,
    }
}

/// Evaluate local rotations & root pelvis offset for a given pose preset and animation time.
pub fn evaluate_pose(skeleton: &Skeleton, pose: &PoseParams, time_sec: f32) -> SkinPalette {
    let local = sample_local_pose(skeleton, pose, time_sec);
    solve_local_pose(skeleton, &local)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn motion_keeps_bind_floor_through_rest() {
        let skeleton = Skeleton::ue5_lower_body_reference();
        let mut pose = PoseParams {
            preset: PosePreset::APose,
            ..Default::default()
        };
        let rest = evaluate_motion(&skeleton, &pose);
        for knee in [0.000099, 0.000101] {
            pose.knee_bend = knee;
            let moved = evaluate_motion(&skeleton, &pose);
            for (a, b) in rest.matrices.iter().zip(moved.matrices) {
                assert!(
                    Mat4::from_cols_array_2d(a).abs_diff_eq(Mat4::from_cols_array_2d(&b), 0.0002)
                );
            }
        }
    }

    #[test]
    fn evaluate_motion_blended_matches_endpoints_and_stays_grounded() {
        let skeleton = Skeleton::ue5_lower_body_reference();
        let from = PoseParams {
            preset: PosePreset::APose,
            ..Default::default()
        };
        let to = PoseParams {
            preset: PosePreset::SeatedCrossed,
            ..Default::default()
        };
        let start = evaluate_motion_blended(&skeleton, &from, &to, 0.0);
        let exact_from = evaluate_motion(&skeleton, &from);
        let mid = evaluate_motion_blended(&skeleton, &from, &to, 0.5);
        let end = evaluate_motion_blended(&skeleton, &from, &to, 1.0);
        let exact_to = evaluate_motion(&skeleton, &to);

        for j in 0..MAX_JOINTS {
            assert!(Mat4::from_cols_array_2d(&start.matrices[j])
                .abs_diff_eq(Mat4::from_cols_array_2d(&exact_from.matrices[j]), 1e-5));
            assert!(Mat4::from_cols_array_2d(&end.matrices[j])
                .abs_diff_eq(Mat4::from_cols_array_2d(&exact_to.matrices[j]), 1e-5));
            assert!(mid.matrices[j].iter().flatten().all(|v| v.is_finite()));
        }
        for i in 0..4 {
            let expected = 0.5 * (exact_from.joint_flex[i] + exact_to.joint_flex[i]);
            assert!((mid.joint_flex[i] - expected).abs() < 1e-5);
        }
    }

    #[test]
    fn apose_produces_exact_identity_matrices() {
        let skel = Skeleton::ue5_lower_body_reference();
        let pose = PoseParams {
            preset: PosePreset::APose,
            ..Default::default()
        };
        let palette = evaluate_pose(&skel, &pose, 0.0);
        for mat in palette.matrices {
            let m = Mat4::from_cols_array_2d(&mat);
            assert!(m.abs_diff_eq(Mat4::IDENTITY, 1e-5));
        }
        assert_eq!(palette.joint_flex, [0.0; 4]);
    }

    #[test]
    fn all_presets_and_walk_cycle_produce_finite_grounded_palettes() {
        let skel = Skeleton::ue5_lower_body_reference();
        for preset in PosePreset::ALL {
            let pose = PoseParams {
                preset,
                knee_bend: 0.15,
                hip_shift: -0.2,
                heel_arch: 0.1,
                ..Default::default()
            };
            let p = evaluate_pose(&skel, &pose, 0.0);
            for mat in p.matrices {
                assert!(mat.iter().flatten().all(|v| v.is_finite()));
            }
            assert!(p.foot_l_xz[0].is_finite() && p.foot_r_xz[0].is_finite());
            assert!(p.joint_flex.iter().all(|&f| (0.0..=1.0).contains(&f)));
        }

        let walk = PoseParams {
            animate_walk: true,
            ..Default::default()
        };
        let p0 = evaluate_pose(&skel, &walk, 0.0);
        let p1 = evaluate_pose(&skel, &walk, 0.25);
        assert_ne!(p0.foot_l_xz, p1.foot_l_xz, "walk animation must move feet");
    }

    #[test]
    fn squat_and_joint_flex_monotonicity() {
        let skel = Skeleton::ue5_lower_body_reference();
        let relaxed = evaluate_pose(
            &skel,
            &PoseParams {
                preset: PosePreset::Relaxed,
                ..Default::default()
            },
            0.0,
        );
        let seated = evaluate_pose(
            &skel,
            &PoseParams {
                preset: PosePreset::Seated,
                ..Default::default()
            },
            0.0,
        );
        let squat = evaluate_pose(
            &skel,
            &PoseParams {
                preset: PosePreset::Squat,
                ..Default::default()
            },
            0.0,
        );

        for i in 0..4 {
            assert!(
                squat.joint_flex[i] > seated.joint_flex[i],
                "Squat joint_flex[{i}] ({}) should exceed Seated ({})",
                squat.joint_flex[i],
                seated.joint_flex[i]
            );
            assert!(
                seated.joint_flex[i] > relaxed.joint_flex[i],
                "Seated joint_flex[{i}] ({}) should exceed Relaxed ({})",
                seated.joint_flex[i],
                relaxed.joint_flex[i]
            );
        }
        assert!(squat.joint_flex[0] > 0.9 && squat.joint_flex[2] > 0.9);
    }

    #[test]
    fn evaluate_pose_blended_endpoints_and_midpoint() {
        let skel = Skeleton::ue5_lower_body_reference();
        let from = PoseParams {
            preset: PosePreset::APose,
            ..Default::default()
        };
        let to = PoseParams {
            preset: PosePreset::Squat,
            ..Default::default()
        };

        let p_start = evaluate_pose_blended(&skel, &from, &to, 0.0, 0.0);
        let p_exact_from = evaluate_pose(&skel, &from, 0.0);
        let p_mid = evaluate_pose_blended(&skel, &from, &to, 0.5, 0.0);
        let p_end = evaluate_pose_blended(&skel, &from, &to, 1.0, 0.0);
        let p_exact_to = evaluate_pose(&skel, &to, 0.0);

        for j in 0..MAX_JOINTS {
            let m0 = Mat4::from_cols_array_2d(&p_start.matrices[j]);
            let me0 = Mat4::from_cols_array_2d(&p_exact_from.matrices[j]);
            assert!(m0.abs_diff_eq(me0, 1e-5));

            let m1 = Mat4::from_cols_array_2d(&p_end.matrices[j]);
            let me1 = Mat4::from_cols_array_2d(&p_exact_to.matrices[j]);
            assert!(m1.abs_diff_eq(me1, 1e-5));

            assert!(p_mid.matrices[j].iter().flatten().all(|v| v.is_finite()));
        }

        // At t = 0.5 quintic smoothstep is exactly 0.5, so joint_flex is the midpoint.
        for i in 0..4 {
            let expected = 0.5 * (p_exact_from.joint_flex[i] + p_exact_to.joint_flex[i]);
            assert!(
                (p_mid.joint_flex[i] - expected).abs() < 1e-5,
                "midpoint joint_flex[{i}]: got {}, expected {expected}",
                p_mid.joint_flex[i]
            );
        }
    }

    #[test]
    fn seated_pose_has_horizontal_thighs_and_vertical_shins_on_cc0() {
        let body = crate::source::bundled_cc0_mannequin(reachin_core::BuiltinMannequin::Cc0FemaleStandard).expect("load embedded CC0 mannequin");
        let skel = crate::BodyProfile::skeleton(body.as_ref());
        let seated = PoseParams {
            preset: PosePreset::Seated,
            ..Default::default()
        };
        let palette = evaluate_pose(skel, &seated, 0.0);

        let posed_joint = |idx: usize| -> Vec3 {
            let skin = Mat4::from_cols_array_2d(&palette.matrices[idx]);
            skin.transform_point3(skel.joints[idx].world_position)
        };
        let thigh_l = posed_joint(bones::THIGH_L);
        let calf_l = posed_joint(bones::CALF_L);
        let foot_l = posed_joint(bones::FOOT_L);
        let ball_l = posed_joint(bones::BALL_L);
        let foot_r = posed_joint(bones::FOOT_R);
        let ball_r = posed_joint(bones::BALL_R);

        let thigh_vec = calf_l - thigh_l;
        let shin_vec = foot_l - calf_l;
        assert!(
            thigh_vec.y.abs() < 0.08 && thigh_vec.z > 0.28,
            "thigh should be nearly horizontal forward, got {thigh_vec:?}"
        );
        assert!(
            shin_vec.y < -0.28 && shin_vec.z.abs() < 0.08,
            "shin should be nearly vertical down, got {shin_vec:?}"
        );
        let min_y = foot_l.y.min(ball_l.y).min(foot_r.y).min(ball_r.y);
        assert!(
            (min_y - 0.022).abs() < 0.02,
            "feet should be grounded near floor, got min_y={min_y}"
        );
    }
}
