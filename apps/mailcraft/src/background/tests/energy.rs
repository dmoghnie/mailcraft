//! Tests: the background process left alone sleeps between passes, measured; and where the
//! power comes from is read as the system says it.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use mailcraft_net::instance::presence;

use super::super::power;
use super::super::run::Ended;
use super::{folder, with_mail, working};

/// How long it's watched at a time, left alone.
const WATCHED: Duration = Duration::from_secs(5);
/// How long it may take to settle after it begins (its first passes take in what opening asked
/// for; slow on a busy computer).
const SETTLES_WITHIN: Duration = Duration::from_secs(60);

/// Left alone (no mail coming, nothing due), the background process sleeps between passes: once
/// it has settled, five seconds pass with at most one pass, where something asking for a pass
/// each time (as a drawn window asks for frames) would wake it every second, for good. Then
/// asked to end, it ends.
#[test]
fn left_alone_it_sleeps() {
    let root = folder("idle");
    with_mail(&root);
    let mut w = working(&root);
    let passes = w.passes();
    let background = std::thread::spawn(move || {
        let ended = w.work();
        w.shut_down(ended);
        drop(w);
        ended
    });
    let began = Instant::now();
    let mut seen = Vec::new();
    let quiet = loop {
        let before = passes.load(Ordering::Relaxed);
        std::thread::sleep(WATCHED);
        let made = passes.load(Ordering::Relaxed).saturating_sub(before);
        seen.push(made);
        if made <= 1 || began.elapsed() >= SETTLES_WITHIN {
            break made <= 1;
        }
    };
    let mut answer = presence::ask_to_quit(&root);
    for _ in 0..100 {
        if answer.is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
        answer = presence::ask_to_quit(&root);
    }
    assert_eq!(answer.unwrap(), presence::Answer::Quitting);
    assert_eq!(background.join().unwrap(), Ended::Quit);
    assert!(passes.load(Ordering::Relaxed) >= 1, "it made its first pass");
    assert!(quiet, "passes in each {WATCHED:?} watched: {seen:?}");
    let _ = std::fs::remove_dir_all(root);
}

/// A Mac's `pmset`: on battery or plugged in, and Low Power Mode as macOS 12 to 13 and later
/// name it; a report it doesn't know says nothing.
#[test]
fn a_macs_power_is_read_from_pmset() {
    let battery = "Now drawing from 'Battery Power'\n -InternalBattery-0 (id=1)\t80%; discharging; 4:00 remaining present: true\n";
    let plugged = "Now drawing from 'AC Power'\n -InternalBattery-0 (id=1)\t100%; charged; 0:00 remaining present: true\n";
    assert_eq!(power::on_battery_mac(battery), Some(true));
    assert_eq!(power::on_battery_mac(plugged), Some(false));
    assert_eq!(power::on_battery_mac(""), None);
    assert_eq!(power::on_battery_mac("something else\n'Battery Power'"), None, "only its first line");
    let settings =
        |mode: &str| format!("System-wide power settings:\nCurrently in use:\n standby              1\n {mode}\n disksleep            10\n");
    assert_eq!(power::low_power_mode_mac(&settings("powermode            1")), Some(true));
    assert_eq!(power::low_power_mode_mac(&settings("powermode            2")), Some(false), "High Power");
    assert_eq!(power::low_power_mode_mac(&settings("powermode            0")), Some(false));
    assert_eq!(power::low_power_mode_mac(&settings("lowpowermode         1")), Some(true));
    assert_eq!(power::low_power_mode_mac(&settings("sleep                1")), None);
}

/// Linux's power supplies: on battery when one discharges and none is plugged in; nothing said
/// without them; the platform profile's low power.
#[test]
fn linuxs_power_is_read_from_its_power_supplies() {
    let root = folder("supplies");
    let supply = |name: &str, files: &[(&str, &str)]| {
        let dir = root.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        for (f, said) in files {
            std::fs::write(dir.join(f), format!("{said}\n")).unwrap();
        }
    };
    assert_eq!(power::on_battery_linux(&root), None, "none");
    supply("BAT0", &[("type", "Battery"), ("status", "Discharging")]);
    assert_eq!(power::on_battery_linux(&root), Some(true));
    supply("AC", &[("type", "Mains"), ("online", "1")]);
    assert_eq!(power::on_battery_linux(&root), Some(false), "plugged in");
    supply("AC", &[("type", "Mains"), ("online", "0")]);
    assert_eq!(power::on_battery_linux(&root), Some(true));
    assert_eq!(power::on_battery_linux(&root.join("missing")), None);
    let profile = root.join("platform_profile");
    assert!(!power::low_power_profile_linux(&profile));
    std::fs::write(&profile, "low-power\n").unwrap();
    assert!(power::low_power_profile_linux(&profile));
    std::fs::write(&profile, "balanced\n").unwrap();
    assert!(!power::low_power_profile_linux(&profile));
    let _ = std::fs::remove_dir_all(root);
}
