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
            "Pentad Capture\n\nUsage: pentad-capture-iced [PNG]\n       pentad-capture-iced --area\n       pentad-capture-iced --help\n\n--area selects a part of the screen right away. Bind it to a key in your desktop's settings."
        );
        return Ok(());
    }
    let area = args.first().is_some_and(|s| s == OsStr::new("--area"));
    if args.len() > 1
        || !area
            && args
                .first()
                .is_some_and(|s| s.to_string_lossy().starts_with('-'))
    {
        return Err("Expected one local PNG path (or --area, --help).".into());
    }
    #[cfg(feature = "gui")]
    return pentad_capture_iced::ui::run(args.first().filter(|_| !area).map(PathBuf::from), area)
        .map_err(|error| error.to_string());
    #[cfg(not(feature = "gui"))]
    {
        let _ = area;
        let _ = args.first().map(PathBuf::from);
        Err("This binary was built without the GUI feature.".into())
    }
}
