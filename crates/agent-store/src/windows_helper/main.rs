//! Stdio MCP entry point and database worker for the packaged Windows helper.
#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

#[cfg(windows_store_helper)]
#[path = "../android_helper/protocol.rs"]
mod protocol;
#[cfg(windows_store_helper)]
use mailcraft_agent_store::windows_transport as transport;

#[cfg(windows_store_helper)]
fn run() -> std::io::Result<()> {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::path::PathBuf;

    let mut args = std::env::args_os().skip(1);
    let first = args.next().ok_or(std::io::ErrorKind::InvalidInput)?;
    let desktop = first == "--serve-desktop";
    let worker = desktop || first == "--serve";
    let root = PathBuf::from(if worker { args.next().ok_or(std::io::ErrorKind::InvalidInput)? } else { first });
    if !root.is_absolute() || args.next().is_some() {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    if worker {
        let channel = transport::connected(std::io::stdin().lock())?;
        // If the desktop kills the relay during a blocked database operation, the worker
        // still observes its closed parent pipe. Allow a normal EOF shutdown first.
        // Single-user PostgreSQL redirects the process's stdin to the null device.
        // Hold a duplicate of the original parent pipe so that operation cannot signal a false shutdown.
        use std::os::windows::io::AsHandle;
        let mut parent_pipe = std::fs::File::from(std::io::stdin().as_handle().try_clone_to_owned()?);
        std::thread::Builder::new().name("store-parent".into()).spawn(move || {
            let mut byte = [0u8];
            let _ = parent_pipe.read(&mut byte);
            std::thread::sleep(std::time::Duration::from_secs(5));
            std::process::exit(1);
        })?;
        std::fs::create_dir_all(&root)?;
        return protocol::serve(BufReader::new(channel.try_clone()?), channel, &root, desktop);
    }
    let exe = std::env::current_exe()?;
    let helper = transport::Helper::launch(&exe, &root, false, None)?;
    let mut socket = BufReader::new(helper.stream.try_clone()?);
    let mut input = std::io::stdin().lock();
    let mut output = std::io::stdout().lock();
    let mut line = Vec::new();
    loop {
        line.clear();
        if (&mut input).take(524_289).read_until(b'\n', &mut line)? == 0 {
            return Ok(());
        }
        if line.len() > 524_288 || !line.ends_with(b"\n") {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        let request = serde_json::from_slice::<serde_json::Value>(&line)?;
        socket.get_mut().write_all(&line)?;
        if request.get("id").is_some() {
            line.clear();
            (&mut socket).take(4_194_305).read_until(b'\n', &mut line)?;
            if line.len() > 4_194_304 || !line.ends_with(b"\n") {
                return Err(std::io::ErrorKind::InvalidData.into());
            }
            output.write_all(&line)?;
            output.flush()?;
        }
    }
}

#[cfg(windows_store_helper)]
fn main() -> std::process::ExitCode {
    if run().is_ok() { std::process::ExitCode::SUCCESS } else { std::process::ExitCode::FAILURE }
}
#[cfg(not(windows_store_helper))]
fn main() {}
