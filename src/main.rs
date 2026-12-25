//! Command-line client that controls the daemon.
//!
//! It is a separate binary so that a key press doesn't pay for loading GTK.
mod ipc;

const HELP: &str = "snoop            select a part of the screen, or cancel the selection
snoop daemon     start in the background
snoop quit       stop the background process";

fn main() {
    let command = std::env::args().nth(1).unwrap_or_else(|| "toggle".into());
    let started = match command.as_str() {
        "daemon" => ipc::start_daemon(false),
        "toggle" if !ipc::send("toggle") => ipc::start_daemon(true),
        "toggle" => Ok(()),
        "quit" => {
            ipc::send("quit");
            Ok(())
        }
        _ => {
            println!("{HELP}");
            Ok(())
        }
    };
    if let Err(error) = started {
        eprintln!("snoop: cannot start snoop-daemon: {error}");
        std::process::exit(1);
    }
}
