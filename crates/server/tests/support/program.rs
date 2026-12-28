//! The real program.

use std::path::Path;

use tokio::process::Command;

/// Runs in this folder and ends with the test.
///
/// It reads no `.env` of whoever runs the tests, wherever their temporary folder is. The program takes the nearest one, in
/// its own folder or in any above it, and that is an empty one here. Otherwise a test could write to a real mail server.
pub fn program_in(folder: &Path) -> Command {
    std::fs::write(folder.join(".env"), "").unwrap();
    let mut program = Command::new(env!("CARGO_BIN_EXE_clowdermeet-server"));
    program.current_dir(folder).kill_on_drop(true);
    program
}
