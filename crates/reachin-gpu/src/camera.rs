use glam::{Mat4, Vec3};

/// Simple damped-free orbit camera framing the lower body & legs.
#[derive(Debug, Clone, Copy)]
pub struct OrbitCamera {
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub target: Vec3,
}

impl Default for OrbitCamera {
    fn default() -> Self {
        Self {
            yaw: 0.36,
            pitch: 0.14,
            distance: 1.52,
            target: Vec3::new(0.0, 0.50, 0.02),
        }
    }
}

impl OrbitCamera {
    pub fn orbit(&mut self, dx: f32, dy: f32) {
        self.yaw -= dx * 0.008;
        self.pitch = (self.pitch + dy * 0.007).clamp(-1.05, 1.15);
    }

    pub fn zoom(&mut self, delta: f32) {
        let factor = (1.0 - delta * 0.0025).clamp(0.75, 1.25);
        self.distance = (self.distance * factor).clamp(0.18, 3.8);
    }

    pub fn pan(&mut self, dx: f32, dy: f32) {
        let eye = self.eye_position();
        let forward = (self.target - eye).normalize_or(Vec3::NEG_Z);
        let right = forward.cross(Vec3::Y).normalize_or(Vec3::X);
        let up = right.cross(forward).normalize_or(Vec3::Y);
        let scale = self.distance * 0.0018;
        self.target += (-right * dx + up * dy) * scale;
        self.target.x = self.target.x.clamp(-1.5, 1.5);
        self.target.y = self.target.y.clamp(0.05, 1.25);
        self.target.z = self.target.z.clamp(-1.5, 1.5);
    }

    pub fn set_front(&mut self) {
        self.yaw = 0.0;
        self.pitch = 0.12;
        self.distance = 1.55;
        self.target = Vec3::new(0.0, 0.50, 0.02);
    }

    pub fn set_three_quarter(&mut self) {
        *self = Self::default();
    }

    pub fn set_side(&mut self) {
        self.yaw = std::f32::consts::FRAC_PI_2;
        self.pitch = 0.10;
        self.distance = 1.55;
        self.target = Vec3::new(0.0, 0.50, 0.02);
    }

    pub fn set_back(&mut self) {
        self.yaw = std::f32::consts::PI;
        self.pitch = 0.14;
        self.distance = 1.55;
        self.target = Vec3::new(0.0, 0.50, 0.02);
    }

    pub fn set_closeup(&mut self) {
        self.yaw = 0.28;
        self.pitch = 0.08;
        self.distance = 0.68;
        self.target = Vec3::new(0.0, 0.62, 0.02);
    }

    /// Aim at the lower leg for long cuts and below the cuff for ankle socks.
    pub fn set_yarn_closeup(&mut self, start: f32, end: f32) {
        self.yaw = 0.12;
        self.pitch = 0.03;
        self.distance = 0.18;
        let height = 0.42_f32.clamp(start + 0.25 * (end - start), start + 0.68 * (end - start));
        self.target = Vec3::new(0.095, height, 0.025);
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn eye_position(&self) -> Vec3 {
        let cp = self.pitch.cos();
        Vec3::new(
            self.target.x + self.distance * cp * self.yaw.sin(),
            self.target.y + self.distance * self.pitch.sin(),
            self.target.z + self.distance * cp * self.yaw.cos(),
        )
    }

    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        let eye = self.eye_position();
        let view = Mat4::look_at_rh(eye, self.target, Vec3::Y);
        let proj = Mat4::perspective_rh(40.0_f32.to_radians(), aspect.max(0.1), 0.015, 25.0);
        proj * view
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orbit_clamps_pitch_and_updates_eye() {
        let mut cam = OrbitCamera::default();
        let start = cam.eye_position();
        cam.orbit(120.0, 5000.0);
        assert!(cam.pitch <= 1.15);
        assert!((cam.eye_position() - start).length() > 0.1);

        cam.orbit(0.0, -5000.0);
        assert!(cam.pitch >= -1.05);
    }

    #[test]
    fn zoom_clamps_distance() {
        let mut cam = OrbitCamera::default();
        for _ in 0..40 {
            cam.zoom(1000.0);
        }
        assert!((cam.distance - 0.18).abs() < 1e-4);

        for _ in 0..60 {
            cam.zoom(-1000.0);
        }
        assert!((cam.distance - 3.8).abs() < 1e-4);
    }

    #[test]
    fn pan_shifts_target_and_clamps_bounds() {
        let mut cam = OrbitCamera::default();
        cam.set_front();
        let orig = cam.target;
        cam.pan(40.0, -25.0);
        assert!(cam.target.x < orig.x, "dragging right should pan target left");
        assert!(cam.target.y < orig.y, "dragging up should pan target down");

        cam.pan(-100_000.0, 100_000.0);
        assert!(cam.target.x <= 1.5 && cam.target.y <= 1.25);
        cam.pan(100_000.0, -100_000.0);
        assert!(cam.target.x >= -1.5 && cam.target.y >= 0.05);
    }

    #[test]
    fn presets_produce_finite_view_proj_matrices() {
        let mut cam = OrbitCamera::default();
        let presets: [fn(&mut OrbitCamera); 5] = [
            OrbitCamera::set_front,
            OrbitCamera::set_three_quarter,
            OrbitCamera::set_side,
            OrbitCamera::set_back,
            OrbitCamera::set_closeup,
        ];
        for preset in presets {
            preset(&mut cam);
            let m = cam.view_proj(16.0 / 9.0);
            assert!(m.to_cols_array().iter().all(|v| v.is_finite()));
            let dist = (cam.eye_position() - cam.target).length();
            assert!((dist - cam.distance).abs() < 1e-4);
        }
        cam.set_front();
        assert!(cam.eye_position().z > cam.target.z);
        cam.set_back();
        assert!(cam.eye_position().z < cam.target.z);
        cam.set_side();
        assert!(cam.eye_position().x > cam.target.x);
    }
}
