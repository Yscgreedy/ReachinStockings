use glam::{Mat4, Vec3};

/// Joint descriptor in the UE5 / MetaHuman-compatible lower-body skeleton.
#[derive(Debug, Clone)]
pub struct Joint {
    pub name: &'static str,
    pub parent: Option<usize>,
    pub local_translation: Vec3,
    pub world_position: Vec3,
    pub inverse_bind_matrix: Mat4,
}

/// Canonical bone indices for the lower-body UE5/MetaHuman hierarchy.
pub mod bones {
    pub const ROOT: usize = 0;
    pub const PELVIS: usize = 1;
    pub const THIGH_L: usize = 2;
    pub const THIGH_TWIST_01_L: usize = 3;
    pub const CALF_L: usize = 4;
    pub const CALF_TWIST_01_L: usize = 5;
    pub const FOOT_L: usize = 6;
    pub const BALL_L: usize = 7;
    pub const THIGH_R: usize = 8;
    pub const THIGH_TWIST_01_R: usize = 9;
    pub const CALF_R: usize = 10;
    pub const CALF_TWIST_01_R: usize = 11;
    pub const FOOT_R: usize = 12;
    pub const BALL_R: usize = 13;
}

/// Lower-body skeleton matching UE5 Mannequin & MetaHuman joint names.
#[derive(Debug, Clone)]
pub struct Skeleton {
    pub joints: Vec<Joint>,
}

impl Skeleton {
    /// Constructs a right-handed Y-up meter-scale lower-body skeleton (~1.02m waist height).
    pub fn ue5_lower_body_reference() -> Self {
        let defs: [(&'static str, Option<usize>, Vec3); 14] = [
            ("root", None, Vec3::ZERO),
            ("pelvis", Some(bones::ROOT), Vec3::new(0.0, 0.96, 0.0)),
            // Left leg (+X)
            ("thigh_l", Some(bones::PELVIS), Vec3::new(0.098, -0.07, 0.0)),
            (
                "thigh_twist_01_l",
                Some(bones::THIGH_L),
                Vec3::new(0.0, -0.20, 0.0),
            ),
            ("calf_l", Some(bones::THIGH_L), Vec3::new(0.0, -0.40, 0.0)),
            (
                "calf_twist_01_l",
                Some(bones::CALF_L),
                Vec3::new(0.0, -0.21, 0.0),
            ),
            ("foot_l", Some(bones::CALF_L), Vec3::new(0.0, -0.41, 0.0)),
            ("ball_l", Some(bones::FOOT_L), Vec3::new(0.0, -0.06, 0.13)),
            // Right leg (-X)
            ("thigh_r", Some(bones::PELVIS), Vec3::new(-0.098, -0.07, 0.0)),
            (
                "thigh_twist_01_r",
                Some(bones::THIGH_R),
                Vec3::new(0.0, -0.20, 0.0),
            ),
            ("calf_r", Some(bones::THIGH_R), Vec3::new(0.0, -0.40, 0.0)),
            (
                "calf_twist_01_r",
                Some(bones::CALF_R),
                Vec3::new(0.0, -0.21, 0.0),
            ),
            ("foot_r", Some(bones::CALF_R), Vec3::new(0.0, -0.41, 0.0)),
            ("ball_r", Some(bones::FOOT_R), Vec3::new(0.0, -0.06, 0.13)),
        ];

        let mut joints: Vec<Joint> = Vec::with_capacity(defs.len());
        for (name, parent, local_translation) in defs {
            let world_position = match parent {
                Some(p) => joints[p].world_position + local_translation,
                None => local_translation,
            };
            let inverse_bind_matrix = Mat4::from_translation(-world_position);
            joints.push(Joint {
                name,
                parent,
                local_translation,
                world_position,
                inverse_bind_matrix,
            });
        }

        Self { joints }
    }

    pub fn joint_count(&self) -> usize {
        self.joints.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skeleton_hierarchy_and_ibm_are_valid() {
        let skel = Skeleton::ue5_lower_body_reference();
        assert_eq!(skel.joint_count(), 14);
        for (i, j) in skel.joints.iter().enumerate() {
            if let Some(p) = j.parent {
                assert!(p < i, "parent must precede child in glTF skin order");
            }
            let identity = j.inverse_bind_matrix * Mat4::from_translation(j.world_position);
            assert!(
                identity.abs_diff_eq(Mat4::IDENTITY, 1e-5),
                "IBM must invert bind pose for {}",
                j.name
            );
        }
    }
}
