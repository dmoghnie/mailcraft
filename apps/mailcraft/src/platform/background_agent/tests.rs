use super::*;

fn me() -> PathBuf {
    PathBuf::from("/Applications/Mail & More/MailCraft.app/Contents/MacOS/mailcraft")
}

/// A folder of the test's own, emptied.
fn folder(test: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mailcraft-background-{}-{test}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// The command line: the program and `--background`, and the data folder only when it was
/// chosen; a path that isn't one line of text can't be named.
#[test]
fn the_entry_names_the_program_and_a_chosen_data_folder() {
    let usual = Entry::new(me(), None);
    assert_eq!(usual.command_line().unwrap(), [me().to_str().unwrap(), "--background"]);
    let chosen = Entry::new(me(), Some(PathBuf::from("/Volumes/Mail <2>/data")));
    assert_eq!(chosen.command_line().unwrap()[2..], ["--data", "/Volumes/Mail <2>/data"]);
    assert_eq!(Entry::new(me(), Some(PathBuf::from("/two\nlines"))).command_line(), None);
    assert_eq!(Entry::new(PathBuf::new(), None).command_line(), None);
}

/// A terminal's word after `--background`; anything else is the system's start.
#[test]
fn the_terminal_words_are_read() {
    let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(asked(&args(&["--background", "on"])), Some(Word::On));
    assert_eq!(asked(&args(&["--data", "/d", "--background", "off"])), Some(Word::Off));
    assert_eq!(asked(&args(&["--background", "status"])), Some(Word::Status));
    assert_eq!(asked(&args(&["--background"])), Some(Word::Run));
    assert_eq!(asked(&args(&["--background", "--data", "/d"])), Some(Word::Run));
    assert_eq!(asked(&args(&["--sample"])), None);
}

/// Not offered in a portable copy, for the sample mailbox, or with no data folder; on a Mac
/// otherwise (other systems wait for their background process).
#[test]
fn it_is_offered_only_where_one_writer_can_be_kept() {
    let root = folder("offered");
    fn place(portable: bool, sample: bool, root: Option<&Path>) -> Place<'_> {
        Place { portable, sample, root, chosen: false }
    }
    assert!(place(true, false, Some(&root)).not_offered_here().is_some());
    assert!(place(false, true, Some(&root)).not_offered_here().is_some());
    assert!(place(false, false, None).not_offered_here().is_some());
    assert_eq!(place(false, false, Some(&root)).not_offered_here().is_none(), cfg!(target_os = "macos"));
    let _ = std::fs::remove_dir_all(root);
}

/// Not offered anywhere while this build has no background process: turned on, the entry's
/// start would end at once, and `--background on` said "working in the background now".
#[test]
fn it_is_offered_only_once_the_background_process_is_built() {
    let root = folder("built");
    let usual = Place { portable: false, sample: false, root: Some(&root), chosen: false };
    if RUNNER_BUILT {
        assert_eq!(usual.not_offered(), usual.not_offered_here());
    } else {
        assert_eq!(usual.not_offered(), Some("work in the background isn't part of this build yet"));
    }
    let _ = std::fs::remove_dir_all(root);
}

/// The launch agent: its arguments escaped as XML text, the data folder when chosen, started
/// again only after a crash, a background process in the person's own session, shown in Login
/// Items as MailCraft's.
#[test]
fn the_mac_launch_agent_reads_as_written() {
    let entry = Entry::new(me(), Some(PathBuf::from("/Users/ann/Mail <&> data")));
    let plist = macos::agent(&entry).unwrap();
    assert!(plist.contains("<key>Label</key>\n\t<string>io.github.zidan44.MailCraft.background</string>"), "{plist}");
    assert!(
        plist.contains(
            "\t\t<string>/Applications/Mail &amp; More/MailCraft.app/Contents/MacOS/mailcraft</string>\n\t\t<string>--background</string>\n\t\t<string>--data</string>\n\t\t<string>/Users/ann/Mail &lt;&amp;&gt; data</string>\n"
        ),
        "{plist}"
    );
    for wanted in [
        "<key>KeepAlive</key>\n\t<dict>\n\t\t<key>Crashed</key>\n\t\t<true/>",
        "<key>ThrottleInterval</key>\n\t<integer>60</integer>",
        "<key>ProcessType</key>\n\t<string>Background</string>",
        "<key>LowPriorityBackgroundIO</key>\n\t<true/>",
        "<key>LimitLoadToSessionType</key>\n\t<string>Aqua</string>",
        "<key>ExitTimeOut</key>\n\t<integer>30</integer>",
        "<key>AssociatedBundleIdentifiers</key>\n\t<array>\n\t\t<string>io.github.zidan44.MailCraft</string>",
    ] {
        assert!(plist.contains(wanted), "{wanted} in {plist}");
    }
    // One plist dict, its keys and values in pairs: as many keys as values at the top.
    assert_eq!(plist.matches("<dict>").count(), plist.matches("</dict>").count());
    assert_eq!(
        macos::bootstrap(501, Path::new("/Users/ann/Library/LaunchAgents/x.plist")),
        ["bootstrap", "gui/501", "/Users/ann/Library/LaunchAgents/x.plist"]
    );
    assert_eq!(macos::bootout(501), ["bootout", "gui/501/io.github.zidan44.MailCraft.background"]);
}

/// Turned on in a launch agents' folder it reads as on for this copy and data folder only, and
/// goes when turned off; sign-in's own agent, beside it, is left as it is.
#[test]
fn the_mac_launch_agent_comes_and_goes() {
    let agents = folder("agents");
    let entry = Entry::new(me(), None);
    assert!(!macos::on_in(&agents, &entry));
    let plist = macos::set_in(&agents, &entry, true).unwrap();
    assert_eq!(plist, agents.join("io.github.zidan44.MailCraft.background.plist"));
    assert!(macos::on_in(&agents, &entry));
    assert!(!macos::on_in(&agents, &Entry::new(PathBuf::from("/Applications/MailCraft.app/Contents/MacOS/mailcraft"), None)), "another copy's");
    // macOS's own reader takes it (a data folder with XML's special characters too).
    #[cfg(target_os = "macos")]
    {
        let odd = macos::set_in(&agents.join("odd"), &Entry::new(me(), Some(PathBuf::from("/Users/ann/<a & b>"))), true).unwrap();
        for written in [&plist, &odd] {
            let lint = std::process::Command::new("/usr/bin/plutil").arg("-lint").arg(written).output().unwrap();
            assert!(lint.status.success(), "{}", String::from_utf8_lossy(&lint.stdout));
        }
    }
    assert!(!macos::on_in(&agents, &Entry::new(me(), Some(PathBuf::from("/elsewhere")))), "another data folder's");
    std::fs::write(agents.join("io.github.zidan44.MailCraft.plist"), "sign-in's").unwrap();
    macos::set_in(&agents, &entry, false).unwrap();
    assert!(!macos::on_in(&agents, &entry) && !plist.exists());
    macos::set_in(&agents, &entry, false).unwrap();
    assert_eq!(std::fs::read_to_string(agents.join("io.github.zidan44.MailCraft.plist")).unwrap(), "sign-in's");
    let _ = std::fs::remove_dir_all(agents);
}

/// Login Items' records name the background agent's own file: its switch is read from those,
/// not from sign-in's agent's.
#[test]
fn login_items_are_read_for_the_background_agent() {
    let dump = " #1:
                 Name: mailcraft
          Disposition: [enabled, allowed, notified] (0xb)
                  URL: file:///Users/ann/Library/LaunchAgents/io.github.zidan44.MailCraft.plist
 #2:
                 Name: mailcraft
          Disposition: [enabled, disallowed, notified] (0x9)
                  URL: file:///Users/ann/Library/LaunchAgents/io.github.zidan44.MailCraft.background.plist
";
    let plist = format!("/Users/ann/Library/LaunchAgents/{}", macos::file_name());
    assert_eq!(super::sign_in::login_items::allowed(dump, &plist), Some(false));
    let allowed = dump.replace("disallowed", "allowed");
    assert_eq!(super::sign_in::login_items::allowed(&allowed, &plist), Some(true));
}

/// The systemd unit: each argument quoted as `ExecStart` reads it, part of the graphical
/// session, started again only after a crash; on and off in a units folder.
#[test]
fn the_linux_unit_reads_as_written() {
    let entry = Entry::new(PathBuf::from("/opt/Mail Craft/mailcraft"), Some(PathBuf::from("/home/ann/m%a$i\"l\\")));
    assert_eq!(linux::exec_start(&entry).unwrap(), r#"ExecStart="/opt/Mail Craft/mailcraft" "--background" "--data" "/home/ann/m%%a$$i\"l\\""#);
    let unit = linux::unit(&entry).unwrap();
    for wanted in ["PartOf=graphical-session.target\n", "Restart=on-abnormal\nRestartSec=60\n", "WantedBy=graphical-session.target\n"] {
        assert!(unit.contains(wanted), "{wanted} in {unit}");
    }
    let units = folder("units");
    assert!(!linux::on_in(&units, &entry));
    linux::set_in(&units, &entry, true).unwrap();
    assert!(linux::on_in(&units, &entry));
    assert!(!linux::on_in(&units, &Entry::new(PathBuf::from("/usr/bin/mailcraft"), None)));
    linux::set_in(&units, &entry, false).unwrap();
    assert!(!units.join("io.github.zidan44.MailCraft.background.service").exists());
    let _ = std::fs::remove_dir_all(units);
}

/// The Run value's command: the program and data folder quoted, a backslash ending one doubled
/// so it doesn't escape the quote; a path with a quote can't be named.
#[test]
fn the_windows_command_reads_as_written() {
    let program = PathBuf::from(r"C:\Program Files\MailCraft\mailcraft.exe");
    assert_eq!(windows::command(&Entry::new(program.clone(), None)).unwrap(), r#""C:\Program Files\MailCraft\mailcraft.exe" --background"#);
    assert_eq!(
        windows::command(&Entry::new(program.clone(), Some(PathBuf::from(r"D:\Mail\")))).unwrap(),
        r#""C:\Program Files\MailCraft\mailcraft.exe" --background --data "D:\Mail\\""#
    );
    assert_eq!(windows::command(&Entry::new(program, Some(PathBuf::from("D:\\a\"b")))), None);
}

/// A data folder chosen with a relative path (`--data mail`) is named as the folder it is: the
/// system starts the entry elsewhere than the terminal, where `mail` would be another folder.
#[test]
fn a_chosen_data_folder_is_named_in_full() {
    let here = std::env::current_dir().unwrap();
    let data = |root: &str, chosen: bool| {
        let line = Place { portable: false, sample: false, root: Some(Path::new(root)), chosen }.entry().unwrap().command_line().unwrap();
        line.get(3).cloned()
    };
    assert_eq!(data("mail", true), Some(here.join("mail").to_str().unwrap().to_string()));
    assert_eq!(data("/Users/ann/mail", true).as_deref(), Some("/Users/ann/mail"));
    assert_eq!(data("mail", false), None, "the usual folder isn't named");
}
