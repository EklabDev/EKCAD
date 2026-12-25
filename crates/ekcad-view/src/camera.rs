use glam::{Mat4, Vec2, Vec3};
use std::f32::consts::FRAC_PI_2;

#[derive(Clone, Copy, PartialEq)]
pub struct Camera {
    pub target: Vec3,
    pub distance: f32,
    pub yaw: f32,
    pub pitch: f32,
    /// Without perspective: seen from far away through a long lens.
    pub flat: bool,
    /// Moves the whole picture sideways, as a part of half the width. Panels
    /// cover one side of the view, so its middle is not the middle of the picture.
    pub shift: f32,
}

const FOV: f32 = 0.6;
const LONG: f32 = 0.03;

impl Default for Camera {
    fn default() -> Self {
        Self { target: Vec3::new(0.0, 0.0, 10.0), distance: 260.0, yaw: -1.05, pitch: 0.55, flat: false, shift: 0.0 }
    }
}

impl Camera {
    /// From the target toward the eye.
    fn back(&self) -> Vec3 {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        Vec3::new(cy * cp, sy * cp, sp)
    }
    /// How much of the height is seen, as an angle.
    fn fov(&self) -> f32 {
        if self.flat { LONG } else { FOV }
    }
    /// How far the eye is from the target. `distance` means the same picture
    /// size with and without perspective.
    pub fn reach(&self) -> f32 {
        self.distance * (FOV / 2.0).tan() / (self.fov() / 2.0).tan()
    }
    pub fn eye(&self) -> Vec3 {
        self.target + self.back() * self.reach()
    }
    fn right_up(&self) -> (Vec3, Vec3) {
        // Taken from the angle, so that looking straight down works too.
        let right = Vec3::new(-self.yaw.sin(), self.yaw.cos(), 0.0);
        (right, self.back().cross(right))
    }
    pub fn matrix(&self, aspect: f32) -> Mat4 {
        let (near, far) = if self.flat {
            let around = (self.distance * 5.0).max(2000.0);
            ((self.reach() - around).max(self.reach() * 0.02), self.reach() + around)
        } else {
            (self.distance * 0.01, self.distance * 20.0 + 500.0)
        };
        Mat4::from_cols(glam::Vec4::X, glam::Vec4::Y, glam::Vec4::Z, glam::Vec4::new(self.shift, 0.0, 0.0, 1.0))
            * glam::camera::rh::proj::directx::perspective(self.fov(), aspect, near, far)
            * {
                let ((right, up), back, eye) = (self.right_up(), self.back(), self.eye());
                let turn = glam::Mat3::from_cols(right, up, back).transpose();
                Mat4::from_mat3(turn) * Mat4::from_translation(-eye)
            }
    }
    /// Direction from the eye through a point of the view, in pixels from its top left.
    pub fn ray(&self, at: Vec2, size: Vec2) -> Vec3 {
        let ndc = (at / size * 2.0 - 1.0 - Vec2::new(self.shift, 0.0)) * Vec2::new(size.x / size.y, -1.0) * (self.fov() / 2.0).tan();
        let (right, up) = self.right_up();
        (right * ndc.x + up * ndc.y - self.back()).normalize()
    }
    pub fn orbit(&mut self, by: Vec2) {
        self.yaw -= by.x * 0.008;
        self.pitch = (self.pitch + by.y * 0.008).clamp(-FRAC_PI_2, FRAC_PI_2);
    }
    /// Looks straight at a plane, with its right side on the right.
    pub fn face(&mut self, normal: Vec3, right: Vec3) {
        self.pitch = normal.z.clamp(-1.0, 1.0).asin();
        self.yaw = right.y.atan2(right.x) - FRAC_PI_2;
        if normal.z.abs() < 0.9999 {
            self.yaw = normal.y.atan2(normal.x);
        }
    }
    /// World movement matching a pointer movement at the given depth.
    pub fn slide(&self, by: Vec2, height: f32, depth: f32) -> Vec3 {
        let (right, up) = self.right_up();
        (right * by.x - up * by.y) * (2.0 * depth * (self.fov() / 2.0).tan() / height)
    }
    pub fn zoom(&mut self, by: f32) {
        self.distance = (self.distance * (by * 0.002).exp()).clamp(5.0, 2000.0);
    }
    /// Where a point of the scene appears in the view. None if it is behind the eye.
    pub fn project(&self, p: Vec3, size: Vec2) -> Option<Vec2> {
        let c = self.matrix(size.x / size.y) * p.extend(1.0);
        (c.w > 0.0).then(|| (Vec2::new(c.x, -c.y) / c.w + 1.0) * 0.5 * size)
    }
    /// Millimetres per screen point at a place in the scene.
    pub fn mm_per_point(&self, p: Vec3, size: Vec2) -> f32 {
        let depth = (p - self.eye()).dot(-self.back()).max(1.0);
        self.slide(Vec2::X, size.y, depth).length()
    }
    /// Moves so that a sphere fills most of the view.
    pub fn fit(&mut self, center: Vec3, radius: f32) {
        self.target = center;
        self.distance = (radius.max(5.0) * 1.3 / (FOV / 2.0).sin()).clamp(5.0, 2000.0);
    }
}
