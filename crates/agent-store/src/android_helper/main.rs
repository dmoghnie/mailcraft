//! A local MCP server. The app launches this executable only after the person enables agent storage.
#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

#[cfg(target_os = "android")]
mod protocol;

#[cfg(target_os = "android")]
fn main() -> std::process::ExitCode {
    use std::fs::File;
    use std::os::{fd::AsFd, unix::process::CommandExt};
    use std::path::PathBuf;
    use std::process::{Command, ExitCode};

    let mut args = std::env::args_os().skip(1);
    let Some(root) = args.next().map(PathBuf::from).filter(|p| p.is_absolute()) else { return ExitCode::FAILURE };
    let cluster = root.join("cluster");
    let runtime = root.join("runtime");
    if args.next().is_none() {
        // PostgreSQL owns cwd and environment for the lifetime of this process.
        let Ok(executable) = std::env::current_exe() else { return ExitCode::FAILURE };
        let _ = Command::new(executable).args([root.as_os_str(), "--serve".as_ref()]).current_dir(&cluster).env("PGLITE_RUNTIME_DIR", runtime).exec();
        return ExitCode::FAILURE;
    }

    // PostgreSQL writes diagnostics to stdout. Keep the MCP stream exclusively for JSON-RPC.
    let Ok(input) = std::io::stdin().as_fd().try_clone_to_owned().map(File::from) else { return ExitCode::FAILURE };
    let Ok(output) = std::io::stdout().as_fd().try_clone_to_owned().map(File::from) else { return ExitCode::FAILURE };
    // The pinned backend uses fd 1 as a stand-in socket during startup. epoll rejects /dev/null.
    let Ok((writer, mut reader)) = std::os::unix::net::UnixStream::pair() else { return ExitCode::FAILURE };
    if rustix::stdio::dup2_stdout(writer).is_err() {
        return ExitCode::FAILURE;
    }
    if std::thread::Builder::new()
        .name("postgres-output".into())
        .spawn(move || {
            let _ = std::io::copy(&mut reader, &mut std::io::sink());
        })
        .is_err()
    {
        return ExitCode::FAILURE;
    }
    if protocol::serve(std::io::BufReader::new(input), output, &cluster).is_ok() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

#[cfg(not(target_os = "android"))]
fn main() {}
