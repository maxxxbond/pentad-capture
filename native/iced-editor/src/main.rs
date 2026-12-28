fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Pentad Capture: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    use std::{ffi::OsStr, path::PathBuf};
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.first().is_some_and(|s| s == OsStr::new("--help")) {
        println!(
            "Pentad Capture (Rust/iced experiment)\n\nUsage: pentad-capture-iced [PNG]\n       pentad-capture-iced --help\n\nLocal image editor; explicit acquisition and export only."
        );
        return Ok(());
    }
    if args.len() > 1
        || args
            .first()
            .is_some_and(|s| s.to_string_lossy().starts_with('-'))
    {
        return Err("Expected one local PNG path (or --help).".into());
    }
    #[cfg(feature = "gui")]
    return pentad_capture_iced::ui::run(args.first().map(PathBuf::from))
        .map_err(|error| error.to_string());
    #[cfg(not(feature = "gui"))]
    {
        let _ = args.first().map(PathBuf::from);
        Err("This binary was built without the GUI feature.".into())
    }
}
