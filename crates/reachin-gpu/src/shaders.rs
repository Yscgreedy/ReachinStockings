//! Composed WGSL shader sources for `reachin-gpu`.

/// Full stocking, body, backdrop, floor, shadow, flyaway, and accessory shader module.
pub const STOCKING_WGSL: &str = concat!(
    include_str!("shaders/stocking/bindings.wgsl"),
    "\n",
    include_str!("shaders/stocking/lighting_brdf.wgsl"),
    "\n",
    include_str!("shaders/stocking/geometry_patterns.wgsl"),
    "\n",
    include_str!("shaders/stocking.wgsl"),
);
