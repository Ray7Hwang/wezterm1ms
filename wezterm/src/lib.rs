//! The command line program as a library, so that the single file
//! executable on Windows (wezterm-gui) can run these commands itself,
//! instead of carrying a second, complete executable just for them.
//! main.rs stays the program as upstream has it.

include!("main.rs");

/// Runs the command line of this process the way the wezterm executable
/// would, and exits with its status.
pub fn run_as_cli() -> ! {
    main();
    std::process::exit(0)
}
