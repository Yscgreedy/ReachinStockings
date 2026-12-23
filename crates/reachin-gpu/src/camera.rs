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
        self.distance = (self.distance * factor).clamp(0.38, 3.8);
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
        let proj = Mat4::perspective_rh(40.0_f32.to_radians(), aspect.max(0.1), 0.05, 25.0);
        proj * view
    }
}
