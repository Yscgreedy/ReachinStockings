#[cfg(target_os = "macos")]
use nsh_platform_macos as studio_host;
#[cfg(target_os = "windows")]
use nsh_platform_windows as studio_host;

#[cfg(any(target_os = "macos", target_os = "windows"))]
mod ui;
#[cfg(any(target_os = "macos", target_os = "windows"))]
mod viewport;

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn main() -> std::process::ExitCode {
    use studio_host::{AppOptions, AppSource, Root, run_app};
    use ui::StudioApp;

    run_app(
        AppSource::Rust(Root::of::<StudioApp>()),
        AppOptions {
            title: "ReachinStockings Studio".into(),
            size: (1360, 860),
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
