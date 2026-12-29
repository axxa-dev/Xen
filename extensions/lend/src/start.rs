//! A program that is started because somebody asks it for a view.
use std::{
    io,
    path::Path,
    process::{Child, Command, Stdio},
    thread,
};

/// How a program is started that was made ready.
pub(crate) type Spawn = fn(&mut Command) -> io::Result<Child>;

/// All that such a program is told. What is asked for is said once it lends, and to nobody before that.
const CALLED: &str = "--xen-lend";

/// Whether this program was started because another application asks it for a view
/// ([`Borrower::starts`](crate::Borrower::starts)). Nobody wants to see a window of it: it begins
/// [without one](xen::run_windows), opens its [`Lender`](crate::Lender) if the person turned lending on, and shows
/// itself when it has something to ask.
pub fn was_called() -> bool {
    std::env::args_os()
        .nth(1)
        .is_some_and(|word| word == CALLED)
}

/// Starts the program of a friend, unseen. It goes on when this one ends.
pub(crate) fn start(program: &Path, spawn: Spawn) -> io::Result<()> {
    let mut command = Command::new(program);
    command
        .arg(CALLED)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // What the desktop gave this program for a window of its own.
    for given in ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"] {
        command.env_remove(given);
    }
    if let Some(home) = std::env::home_dir().filter(|home| home.is_dir()) {
        command.current_dir(home);
    }
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = spawn(&mut command)?;
    // Whoever started a program is told of its end, and has to listen for the system to forget it.
    let waits = thread::Builder::new().name("xen-lend started".into());
    waits.spawn(move || child.wait()).map(|_| ())
}
