#[cfg(target_os = "macos")]
use nsh_platform_macos as studio_host;
#[cfg(target_os = "windows")]
use nsh_platform_windows as studio_host;

#[cfg(any(target_os = "macos", target_os = "windows"))]
mod accessories_ui;
#[cfg(any(test, target_os = "macos", target_os = "windows"))]
mod body_input;
#[cfg(any(test, target_os = "macos", target_os = "windows"))]
mod controller;
#[cfg(any(test, target_os = "macos", target_os = "windows"))]
mod export_budget;
#[cfg(any(test, target_os = "macos", target_os = "windows"))]
mod industrial;
#[cfg(any(target_os = "macos", target_os = "windows"))]
mod ui;
#[cfg(any(test, target_os = "macos", target_os = "windows"))]
mod viewport;

#[cfg(any(target_os = "macos", target_os = "windows"))]
const STUDIO_TITLE: &str = "ReachinStockings Studio";
#[cfg(any(target_os = "macos", target_os = "windows"))]
const STUDIO_SIZE: (i32, i32) = (1360, 860);

#[cfg(any(target_os = "macos", target_os = "windows"))]
mod studio_window {
    use nsh_core::{element::desktop, prelude::*};

    use super::{STUDIO_SIZE, STUDIO_TITLE, ui};

    #[component]
    pub(super) fn StudioWindow() -> impl IntoElement {
        desktop::window()
            .id("main")
            .title(STUDIO_TITLE)
            .default_size(size(px(STUDIO_SIZE.0 as f32), px(STUDIO_SIZE.1 as f32)))
            .content(ui::studio_app)
    }
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn main() -> std::process::ExitCode {
    use studio_host::{AppOptions, AppSource, Root, run_app};

    let root = Root::of::<studio_window::StudioWindow>();

    run_app(
        AppSource::Rust(root),
        AppOptions {
            title: STUDIO_TITLE.into(),
            size: STUDIO_SIZE,
            #[cfg(target_os = "windows")]
            app_id: "com.reachinstockings.studio".into(),
            ..Default::default()
        },
    )
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn main() -> std::process::ExitCode {
    eprintln!(
        "ReachinStockings Studio is available on macOS and Windows; use reachin-cli on this platform."
    );
    std::process::ExitCode::FAILURE
}
