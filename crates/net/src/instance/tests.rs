use super::*;

/// A test's socket, in a folder of its own, its name kept short: a socket's whole path must fit
/// its address (103 bytes on macOS, whose temporary folder alone takes about 50).
fn socket(test: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("mcn-{:x}-{test}", std::process::id())).join(socket_name(Path::new("C:/data"), ""));
    if let Some(dir) = path.parent() {
        let _ = std::fs::remove_dir_all(dir);
    }
    path
}

/// Windows names the screen by the session the process runs in, `SESSIONNAME` only when the
/// id can't be read.
#[test]
fn each_windows_session_has_its_own_socket() {
    let name = |id, n| socket_name(Path::new(r"C:\d"), &windows_session(id, n));
    // A launch without SESSIONNAME (Task Scheduler) in the console's session finds the
    // window opened from Explorer there...
    assert_eq!(name(Some(1), None), name(Some(1), Some("Console")));
    // ...and one in a Remote Desktop session never reaches the console's.
    assert_ne!(name(Some(2), None), name(Some(1), Some("Console")));
    assert_ne!(name(Some(2), Some("RDP-Tcp#3")), name(Some(3), Some("RDP-Tcp#3")));
    // Only without an id does SESSIONNAME name it.
    assert_eq!(name(None, Some("Console")), socket_name(Path::new(r"C:\d"), "Console"));
    assert_ne!(name(None, Some("RDP-Tcp#3")), name(None, Some("RDP-Tcp#4")));
    assert_eq!(name(None, None), socket_name(Path::new(r"C:\d"), ""));
}

/// The socket is named by the session this process runs in, which Windows always gives.
#[cfg(windows)]
#[test]
fn this_process_has_a_session_id() {
    let id = session_id();
    assert!(id.is_some(), "the access token names the session");
    assert!(screen().starts_with('s'));
}

/// One data folder, one name; another folder (`--data`, `--sample`, a portable copy) or
/// another screen, another name; never a path.
#[test]
fn each_data_folder_and_screen_has_its_own_socket() {
    let a = socket_name(Path::new("/home/zoe/.local/share/mailcraft"), "wayland-0");
    assert_eq!(a, socket_name(Path::new("/home/zoe/.local/share/mailcraft/"), "wayland-0"));
    assert_ne!(a, socket_name(Path::new("/home/zoe/.local/share/mailcraft/sample"), "wayland-0"));
    assert_ne!(a, socket_name(Path::new("/media/usb/MailCraftData"), "wayland-0"));
    assert_ne!(a, socket_name(Path::new("/home/zoe/.local/share/mailcraft"), "wayland-1"));
    assert_ne!(socket_name(Path::new("/d"), "RDP-Tcp#3"), socket_name(Path::new("/d"), "Console"));
    for odd in ["../../x/y", "RDP-Tcp#3", &"z".repeat(200), ""] {
        let n = socket_name(Path::new("/d"), odd);
        assert!(n.ends_with(".sock") && n.matches('.').count() == 1 && !n.contains(['/', '\\', '#']), "{n}");
        assert!(n.len() <= 16 + 1 + 24 + 5, "{n}");
    }
    #[cfg(windows)]
    assert_eq!(
        socket_name(Path::new(r"C:\Users\Zoe\AppData\Roaming\MailCraft"), ""),
        socket_name(Path::new(r"c:\users\zoe\appdata\roaming\mailcraft"), "")
    );
}

/// Found while a test failed one run in twenty: a read on the socket is made again every
/// [`READ_SLICE`] until its time is up, so a close Windows didn't wake it for is seen at the
/// next (it waited out all of [`TIMEOUT`], and the ask behind it timed out). What comes after
/// a few slices is still read, and the read gives up when its time is.
#[test]
fn a_read_is_made_again_until_its_time_is_up() {
    use std::io::{Read, Write};
    let path = socket("patient");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let listener = UnixListener::bind(&path).unwrap();
    let mut late = UnixStream::connect(&path).unwrap();
    let (ours, _) = listener.accept().unwrap();
    let writer = std::thread::spawn(move || {
        std::thread::sleep(READ_SLICE * 4);
        late.write_all(b"ok\n").unwrap();
        late
    });
    let mut got = [0u8; 3];
    Patient::new(&ours).read_exact(&mut got).unwrap();
    assert_eq!(&got, b"ok\n", "read after four slices");
    let late = writer.join().unwrap();
    // Nothing more comes: the read gives up at its time, not at the first slice.
    let started = std::time::Instant::now();
    let until = started + READ_SLICE * 5;
    let gave_up = Patient { stream: &ours, until }.read(&mut got);
    assert_eq!(gave_up.map_err(|e| e.kind()), Err(std::io::ErrorKind::TimedOut));
    assert!(started.elapsed() >= READ_SLICE * 5, "{:?}", started.elapsed());
    // A close is an end, as before.
    drop(late);
    assert_eq!(Patient::new(&ours).read(&mut got).unwrap(), 0);
    drop((ours, listener));
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}
