#[cfg(target_os = "macos")]
mod ui;
#[cfg(target_os = "macos")]
mod viewport;

#[cfg(target_os = "macos")]
fn main() -> std::process::ExitCode {
    use nsh_platform_macos::{AppOptions, AppSource, Root, run_app};
    use ui::StudioApp;

    run_app(
        AppSource::Rust(Root::of::<StudioApp>()),
        AppOptions {
            title: "ReachinStockings Studio".into(),
            size: (1280, 820),
            ..Default::default()
        },
    )
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("reachin-studio currently targets macOS; use reachin-cli on this platform.");
}
