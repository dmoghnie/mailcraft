//! Linux and the BSDs: what the desktop asks of the way apps look, which winit doesn't report
//! there, read from the freedesktop portal (`org.freedesktop.appearance`) and followed as it
//! changes: its light or dark preference (`color-scheme`: winit's X11 window has no theme, its
//! Wayland one only the one MailCraft sets), as figcraft does it, and whether to keep motion down
//! (`reduced-motion`; through a portal before 1.21, which lacks it, GNOME's own
//! `enable-animations`, or KDE's `AnimationDurationFactor`, which KDE's portal gives and Plasma's
//! "Animation speed: Instant" sets to 0). Elsewhere winit reports the theme, `desktop/motion.rs` asks the system
//! for the motion, and this is never started.
//! The same watch reads the desktop's interface font and text size (issue #306, `text_size.rs`):
//! GNOME's `font-name` and `text-scaling-factor`, KDE's general font.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use mailcraft_ui_egui::theme::UiFont;

use super::text_size::SystemText;

/// What the portal said: not known (no portal, no preference), dark or light; of motion, not
/// known, keep it down or no preference.
#[cfg(any(test, all(unix, not(target_os = "macos"))))]
const UNKNOWN: u8 = 0;
const DARK: u8 = 1;
const LIGHT: u8 = 2;
const STILL: u8 = 1;
#[cfg(any(test, all(unix, not(target_os = "macos"))))]
const MOVES: u8 = 2;

/// The desktop's preferences, as last read.
#[derive(Clone, Default)]
pub(crate) struct SystemLook {
    dark: Arc<AtomicU8>,
    motion: Arc<AtomicU8>,
}

impl SystemLook {
    /// Dark or light, when the desktop said.
    pub(crate) fn dark(&self) -> Option<bool> {
        match self.dark.load(Ordering::Relaxed) {
            DARK => Some(true),
            LIGHT => Some(false),
            _ => None,
        }
    }

    /// Whether the desktop asks for less motion (not when it said nothing).
    pub(crate) fn reduced_motion(&self) -> bool {
        self.motion.load(Ordering::Relaxed) == STILL
    }

    /// Reads the preferences (its light or dark, and its motion), and the desktop's interface
    /// font and text size into `text` (its font family's files found with `find`), then follows them on a thread of its own; `wake`
    /// redraws the window, idle or not, when one changes. Without a session bus or portal
    /// nothing changes.
    pub(crate) fn follow(&self, text: SystemText, find: Find, wake: impl Fn() + Send + 'static) {
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            let look = self.clone();
            if let Err(e) = std::thread::Builder::new().name("mailcraft-theme".into()).spawn(move || watch(&look, &text, find, &wake)) {
                log::info!("colour scheme: can't start the watcher: {e}");
            }
        }
        #[cfg(not(all(unix, not(target_os = "macos"))))]
        let _ = (text, find, wake);
    }
}

/// The portal's value: 1 prefers dark, 2 prefers light, 0 no preference (GNOME's default, which
/// apps show as light).
#[cfg(any(test, all(unix, not(target_os = "macos"))))]
fn from_portal(v: u32) -> u8 {
    match v {
        1 => DARK,
        2 => LIGHT,
        _ => UNKNOWN,
    }
}

/// The portal's `reduced-motion`: 1 asks for less motion, 0 has no preference, and anything else
/// is taken as 0, as the portal's documentation says.
#[cfg(any(test, all(unix, not(target_os = "macos"))))]
fn motion_from_portal(v: u32) -> u8 {
    if v == 1 { STILL } else { MOVES }
}

/// GNOME's `enable-animations`: off asks for less motion.
#[cfg(any(test, all(unix, not(target_os = "macos"))))]
fn motion_from_gnome(on: bool) -> u8 {
    if on { MOVES } else { STILL }
}

/// KDE's `AnimationDurationFactor` (its portal gives it as text, "0" when animations are
/// instant): 0 asks for less motion; one that isn't a number says nothing.
#[cfg(any(test, all(unix, not(target_os = "macos"))))]
fn motion_from_kde(factor: Option<f64>) -> u8 {
    match factor {
        Some(f) if f.is_finite() && f <= 0.0 => STILL,
        Some(f) if f.is_finite() => MOVES,
        _ => UNKNOWN,
    }
}

/// On the watcher's thread, for good: zbus 6 drives the connection only inside `block_on`, so the
/// whole watch runs in one.
#[cfg(all(unix, not(target_os = "macos")))]
fn watch(look: &SystemLook, text: &SystemText, find: Find, wake: &dyn Fn()) {
    zbus::block_on(watching(look, text, find, wake));
}

#[cfg(all(unix, not(target_os = "macos")))]
async fn watching(look: &SystemLook, text: &SystemText, find: Find, wake: &dyn Fn()) {
    let dark = &*look.dark;
    use futures_lite::StreamExt as _;
    use zbus::Variant;
    const PORTAL: &str = "org.freedesktop.portal.Desktop";
    const SETTINGS: &str = "org.freedesktop.portal.Settings";
    const APPEARANCE: &str = "org.freedesktop.appearance";
    // `Read` (portals before 1.17, which lack `ReadOne`) wraps the value in one more variant.
    let scheme = |v: &Variant| match v {
        Variant::U32(x) => *x,
        Variant::Variant(inner) => match **inner {
            Variant::U32(x) => x,
            _ => 0,
        },
        _ => 0,
    };
    let store = |v: u32| {
        let new = from_portal(v);
        if dark.swap(new, Ordering::Relaxed) != new {
            wake();
        }
    };
    // A portal that takes the call and never answers would hold this thread for good: each call
    // gives up after 2 s (as GridCraft's theme watcher), and the signals are followed anyway.
    let Ok(conn) = zbus::connection::Builder::session().method_timeout(std::time::Duration::from_secs(2)).build().await else {
        log::info!("colour scheme: no session bus, so the desktop's theme isn't followed");
        return;
    };
    let read = async |method: &str| -> zbus::Result<u32> {
        let reply = conn.call_method(Some(PORTAL), "/org/freedesktop/portal/desktop", Some(SETTINGS), method, &(APPEARANCE, "color-scheme")).await?;
        let body = reply.body();
        Ok(scheme(&body.deserialize::<Variant>()?))
    };
    // Subscribed before the first read, so a change made while it's read isn't missed (as
    // PhotoCraft's watcher): the stream queues what comes from here on.
    let subscribe = async || -> zbus::Result<zbus::MessageStream> {
        let rule =
            zbus::MatchRule::builder().msg_type(zbus::message::Type::Signal).sender(PORTAL).interface(SETTINGS).member("SettingChanged").build()?;
        zbus::MessageStream::for_match_rule(rule, &conn, std::num::NonZeroUsize::new(8)).await
    };
    let first = async || match read("ReadOne").await {
        Ok(v) => store(v),
        Err(_) => match read("Read").await {
            Ok(v) => store(v),
            Err(e) => log::info!("colour scheme: can't read the desktop's setting: {e}"),
        },
    };
    // Any setting, as `ReadOne` gives it or (older portals) `Read`; `None` where it has none.
    let setting = async |namespace: &str, key: &str| -> Option<zbus::OwnedVariant> {
        for method in ["ReadOne", "Read"] {
            if let Ok(reply) = conn.call_method(Some(PORTAL), "/org/freedesktop/portal/desktop", Some(SETTINGS), method, &(namespace, key)).await
                && let Ok(v) = reply.body().deserialize::<zbus::OwnedVariant>()
            {
                return Some(v);
            }
        }
        None
    };
    // Motion: the portal's `reduced-motion`, else KDE's animation speed, else GNOME's
    // animations. GNOME's and KDE's own settings are followed only where the portal hasn't
    // `reduced-motion`: where it has, that is the desktop's answer. KDE's is asked before GNOME's:
    // only KDE's portal has it, and on KDE the GTK portal answers for GNOME's with its default
    // (animations on).
    let motion_store = |new: u8| {
        if look.motion.swap(new, Ordering::Relaxed) != new {
            wake();
        }
    };
    let portal_motion = std::cell::Cell::new(false);
    let kde_motion = std::cell::Cell::new(false);
    let mut said = Said::default();
    let changes = subscribe_then_read(subscribe(), async {
        first().await;
        if let Some(v) = setting(APPEARANCE, "reduced-motion").await {
            portal_motion.set(true);
            motion_store(motion_from_portal(u32_of(&v)));
        } else if let Some(v) = setting(KDE_MOTION, KDE_SPEED).await {
            kde_motion.set(true);
            motion_store(motion_from_kde(speed_of(&v)));
        } else if let Some(on) = setting(GNOME, "enable-animations").await.as_deref().and_then(bool_of) {
            motion_store(motion_from_gnome(on));
        } else {
            log::info!("reduced motion: the desktop doesn't say");
        }
        said.gnome_font = setting(GNOME, FONT).await.as_deref().and_then(text_of);
        said.factor = setting(GNOME, FACTOR).await.as_deref().and_then(number_of);
        // KDE's portal says its font; a KDE desktop whose portal doesn't, its file.
        said.kde_font = setting(KDE, KDE_FONT).await.as_deref().and_then(text_of).or_else(kdeglobals);
    })
    .await;
    if said.apply(text, find) {
        wake();
    }
    let follow = async || -> zbus::Result<()> {
        let mut changes = changes?;
        while let Some(msg) = changes.next().await {
            let msg = msg?;
            let body = msg.body();
            let Ok((namespace, key, value)) = body.deserialize::<(String, String, Variant<'_>)>() else { continue };
            match (namespace.as_str(), key.as_str()) {
                (APPEARANCE, "color-scheme") => store(scheme(&value)),
                (APPEARANCE, "reduced-motion") => {
                    portal_motion.set(true);
                    motion_store(motion_from_portal(u32_of(&value)));
                    continue;
                }
                (GNOME, "enable-animations") if !portal_motion.get() && !kde_motion.get() => {
                    if let Some(on) = bool_of(&value) {
                        motion_store(motion_from_gnome(on));
                    }
                    continue;
                }
                (KDE_MOTION, KDE_SPEED) if !portal_motion.get() => {
                    kde_motion.set(true);
                    motion_store(motion_from_kde(speed_of(&value)));
                    continue;
                }
                (GNOME, FONT) => said.gnome_font = text_of(&value),
                (GNOME, FACTOR) => said.factor = number_of(&value),
                (KDE, KDE_FONT) => said.kde_font = text_of(&value),
                _ => continue,
            }
            if said.apply(text, find) {
                wake();
            }
        }
        Ok(())
    };
    if let Err(e) = follow().await {
        log::info!("colour scheme: can't follow the desktop's setting: {e}");
    }
}

/// Subscribe to the changes, then read the setting as it is: in this order, a change made while
/// it's read comes as a change, where the other way round it was lost.
#[cfg(any(test, all(unix, not(target_os = "macos"))))]
async fn subscribe_then_read<S>(subscribe: impl Future<Output = S>, read: impl Future<Output = ()>) -> S {
    let changes = subscribe.await;
    read.await;
    changes
}

/// What finds a font family's files, for the window to draw in (`ui_font::desktop_family`).
pub(crate) type Find = fn(&str) -> Option<UiFont>;

/// GNOME's settings of the interface's font and text size, and KDE's.
#[cfg(all(unix, not(target_os = "macos")))]
const GNOME: &str = "org.gnome.desktop.interface";
#[cfg(all(unix, not(target_os = "macos")))]
const FONT: &str = "font-name";
#[cfg(all(unix, not(target_os = "macos")))]
const FACTOR: &str = "text-scaling-factor";
#[cfg(all(unix, not(target_os = "macos")))]
const KDE: &str = "org.kde.kdeglobals.General";
#[cfg(all(unix, not(target_os = "macos")))]
const KDE_FONT: &str = "font";
/// KDE's animation speed (Plasma's "Animation speed: Instant" sets it to 0).
#[cfg(all(unix, not(target_os = "macos")))]
const KDE_MOTION: &str = "org.kde.kdeglobals.KDE";
#[cfg(all(unix, not(target_os = "macos")))]
const KDE_SPEED: &str = "AnimationDurationFactor";

/// What the desktop said of its interface font and text size, as last said.
#[cfg(all(unix, not(target_os = "macos")))]
#[derive(Default)]
struct Said {
    gnome_font: Option<String>,
    factor: Option<f64>,
    kde_font: Option<String>,
}

#[cfg(all(unix, not(target_os = "macos")))]
impl Said {
    /// Hands it to the window: its scale, and its font family found (off the window's thread:
    /// fontconfig is asked and the files read here). Whether the window has something new.
    fn apply(&self, text: &SystemText, find: Find) -> bool {
        let (family, scale) = super::text_size::chosen(self.gnome_font.as_deref(), self.factor, self.kde_font.as_deref(), text.x11());
        let scaled = text.set_scale(scale);
        let font = family.is_some_and(|f| text.set_family(&f, find));
        scaled || font
    }
}

/// A setting's text (a `Read` answer is a variant in a variant).
#[cfg(all(unix, not(target_os = "macos")))]
fn text_of(v: &zbus::Variant<'_>) -> Option<String> {
    match v {
        zbus::Variant::Str(s) => Some(s.as_str().to_string()),
        zbus::Variant::Variant(inner) => text_of(inner),
        _ => None,
    }
}

/// A setting's whole number (0 when it's none).
#[cfg(all(unix, not(target_os = "macos")))]
fn u32_of(v: &zbus::Variant<'_>) -> u32 {
    match v {
        zbus::Variant::U32(x) => *x,
        zbus::Variant::Variant(inner) => u32_of(inner),
        _ => 0,
    }
}

/// A setting that's on or off.
#[cfg(all(unix, not(target_os = "macos")))]
fn bool_of(v: &zbus::Variant<'_>) -> Option<bool> {
    match v {
        zbus::Variant::Bool(on) => Some(*on),
        zbus::Variant::Variant(inner) => bool_of(inner),
        _ => None,
    }
}

/// KDE's animation speed: its portal gives it as text ("0" when animations are instant).
#[cfg(all(unix, not(target_os = "macos")))]
fn speed_of(v: &zbus::Variant<'_>) -> Option<f64> {
    text_of(v).and_then(|t| t.trim().parse().ok()).or_else(|| number_of(v))
}

/// A setting's number.
#[cfg(all(unix, not(target_os = "macos")))]
fn number_of(v: &zbus::Variant<'_>) -> Option<f64> {
    match v {
        zbus::Variant::F64(x) => Some(*x),
        zbus::Variant::Variant(inner) => number_of(inner),
        _ => None,
    }
}

/// KDE's general font from its `kdeglobals` file (`$XDG_CONFIG_HOME`, else `~/.config`), as KDE's
/// portal says it; read only on a KDE desktop.
#[cfg(all(unix, not(target_os = "macos")))]
fn kdeglobals() -> Option<String> {
    let kde = std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.split(':').any(|d| d.eq_ignore_ascii_case("KDE")));
    if !kde {
        return None;
    }
    let config = std::env::var_os("XDG_CONFIG_HOME").map(std::path::PathBuf::from).or_else(|| std::env::home_dir().map(|h| h.join(".config")))?;
    let file = std::fs::read_to_string(config.join("kdeglobals")).ok()?;
    let (family, points) = super::text_size::kdeglobals_font(&file)?;
    Some(format!("{family},{points}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The portal's three answers, and anything else it might say, as MailCraft takes them.
    #[test]
    fn the_portal_values() {
        let s = SystemLook::default();
        assert_eq!(s.dark(), None, "nothing said yet");
        for (v, want) in [(1, Some(true)), (2, Some(false)), (0, None), (7, None)] {
            s.dark.store(from_portal(v), Ordering::Relaxed);
            assert_eq!(s.dark(), want, "{v}");
        }
    }

    /// Less motion when the portal's `reduced-motion` is 1 or GNOME's animations are off; not
    /// when nothing was said, the portal has no preference or says what it doesn't define.
    #[test]
    fn the_portal_s_motion() {
        let s = SystemLook::default();
        assert!(!s.reduced_motion(), "nothing said yet");
        for (v, want) in [(1, true), (0, false), (2, false), (7, false)] {
            s.motion.store(motion_from_portal(v), Ordering::Relaxed);
            assert_eq!(s.reduced_motion(), want, "{v}");
        }
        for (on, want) in [(false, true), (true, false)] {
            s.motion.store(motion_from_gnome(on), Ordering::Relaxed);
            assert_eq!(s.reduced_motion(), want, "animations {on}");
        }
    }

    /// KDE's animation speed: instant (0) asks for less motion; any other speed doesn't, and
    /// what isn't a number says nothing.
    #[test]
    fn kdes_animation_speed() {
        let s = SystemLook::default();
        for (factor, want) in
            [(Some(0.0), STILL), (Some(-1.0), STILL), (Some(0.5), MOVES), (Some(1.0), MOVES), (Some(f64::NAN), UNKNOWN), (None, UNKNOWN)]
        {
            assert_eq!(motion_from_kde(factor), want, "{factor:?}");
        }
        s.motion.store(motion_from_kde(Some(0.0)), Ordering::Relaxed);
        assert!(s.reduced_motion());
    }

    /// The desktop switches to dark while MailCraft reads it as light: the switch comes as a
    /// change, so dark is where it ends.
    #[test]
    fn a_switch_while_starting_is_kept() {
        let s = SystemLook::default();
        let subscribed = std::cell::Cell::new(false);
        let queued = std::cell::Cell::new(None);
        let started = std::pin::pin!(subscribe_then_read(async { subscribed.set(true) }, async {
            s.dark.store(from_portal(2), Ordering::Relaxed);
            // The desktop changes as the answer comes back: told only to a subscriber.
            if subscribed.get() {
                queued.set(Some(1));
            }
        }));
        // Nothing in it waits: done in one poll.
        assert!(started.poll(&mut std::task::Context::from_waker(std::task::Waker::noop())).is_ready());
        if let Some(v) = queued.get() {
            s.dark.store(from_portal(v), Ordering::Relaxed);
        }
        assert_eq!(s.dark(), Some(true));
    }

    /// Against a desktop portal on a real session bus, run by hand (`MAILCRAFT_PORTAL=1`, with
    /// one that says dark, then changes to light): read at once, the change followed and the
    /// window woken for it.
    #[test]
    #[ignore = "needs a desktop portal on a session bus: MAILCRAFT_PORTAL=1"]
    fn follows_a_desktop_portal() {
        if std::env::var_os("MAILCRAFT_PORTAL").is_none() {
            eprintln!("MAILCRAFT_PORTAL isn't set: skipped");
            return;
        }
        let s = SystemLook::default();
        let (woken, wakes) = std::sync::mpsc::channel();
        s.follow(
            SystemText::default(),
            |_| None,
            move || {
                let _ = woken.send(());
            },
        );
        let until = |want: Option<bool>| {
            let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while s.dark() != want {
                assert!(std::time::Instant::now() < end, "never {want:?}, still {:?}", s.dark());
                let _ = wakes.recv_timeout(std::time::Duration::from_millis(100));
            }
        };
        until(Some(true));
        until(Some(false));
    }

    /// Against a desktop portal on a real session bus, run by hand (`MAILCRAFT_PORTAL_TEXT=1`,
    /// GNOME's interface font set to `DejaVu Sans 13.75` and its text scaling factor to 1.2, then
    /// the factor to 1.0): issue #306's text size read (13.75 / 11 × 1.2) and its font found, then
    /// a change of the factor followed. (fontconfig finding the family is `ui_font`'s test.)
    #[test]
    #[ignore = "needs a desktop portal on a session bus: MAILCRAFT_PORTAL_TEXT=1"]
    #[cfg(all(unix, not(target_os = "macos")))]
    fn reads_the_desktops_font_and_text_size() {
        if std::env::var_os("MAILCRAFT_PORTAL_TEXT").is_none() {
            eprintln!("MAILCRAFT_PORTAL_TEXT isn't set: skipped");
            return;
        }
        fn found(family: &str) -> Option<UiFont> {
            (family == "DejaVu Sans").then(UiFont::default)
        }
        let text = SystemText::default();
        SystemLook::default().follow(text.clone(), found, || {});
        let until = |want: f32| {
            let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while (text.scale() - want).abs() > 1e-4 {
                assert!(std::time::Instant::now() < end, "never {want}, still {}", text.scale());
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        };
        until(1.5);
        assert_eq!(text.take_font(), Some(UiFont::default()), "DejaVu Sans looked for");
        until(1.25);
    }
}
