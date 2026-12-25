//! Socket communication between the client and the daemon. Shared by both binaries, so it must not depend on GTK.
#![allow(dead_code)] // each binary uses only part of this module
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};

pub fn runtime_dir() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(|| "/tmp".into())
}

pub fn socket_path() -> PathBuf {
    runtime_dir().join("snoop.sock")
}

/// Sends a command to the daemon. Returns `false` if none is listening.
pub fn send(command: &str) -> bool {
    UnixStream::connect(socket_path()).is_ok_and(|mut socket| socket.write_all(command.as_bytes()).is_ok())
}

/// Starts the daemon in its own process group, so that it outlives the caller.
pub fn start_daemon(open: bool) -> std::io::Result<()> {
    // Both binaries are installed in the same directory.
    let mut daemon = Command::new(std::env::current_exe()?.with_file_name("snoop-daemon"));
    daemon.current_dir("/").process_group(0);
    if open {
        daemon.arg("--open");
    }
    daemon.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map(|_| ())
}
