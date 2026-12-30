//! ReachinStockings Studio shared library and NSH 0.11.1 native module.
//!
//! Exposes the pure-Rust `controller`, `viewport`, `body_input`, `export_budget`,
//! and `industrial` modules for both the legacy `[[bin]] reachin-studio` host and
//! the Option A Native TSX + QuickJS `#[native_module("reachin/studio")]` bridge.

pub mod body_input;
pub mod bridge;
pub mod controller;
pub mod export_budget;
pub mod industrial;
pub mod viewport;

use nsh_core::prelude::{Registry, native_module};

#[native_module("reachin/studio")]
fn reachin_studio_module(registry: &mut Registry) {
    bridge::register(registry);
}
