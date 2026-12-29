//! Whether the system asks for less motion: [`reduced_motion`].

use std::cell::Cell;

use gpui::App;
use ripplet_reactive::{Root, Signal, signal};

thread_local! {
    static REDUCED: Cell<Option<Signal<bool>>> = const { Cell::new(None) };
}

fn state() -> Signal<bool> {
    match REDUCED.get().filter(Signal::is_alive) {
        Some(signal) => signal,
        None => {
            let (root, signal) = Root::new(|| signal(false));
            std::mem::forget(root); // app-lifetime
            REDUCED.set(Some(signal));
            signal
        }
    }
}

/// `true` when the system asks apps for less motion: "Reduce motion" on
/// macOS, "Animation effects" off on Windows, and the same settings of GNOME,
/// KDE and other desktops that share them on Linux. Reactive.
///
/// GPUI's own `with_animation` stands still then by itself. Check this before
/// moving things in other ways, and go to the end state instead:
///
/// ```no_run
/// # use ripplet::animation::Spring;
/// # fn main() {
/// # let mut offset = Spring::new(0.);
/// if ripplet::reduced_motion() {
///     offset.snap(100.);
/// } else {
///     offset.set_target(100.);
/// }
/// # }
/// ```
///
/// [`set_reduced_motion`] sets it, for a setting of your own.
pub fn reduced_motion() -> bool {
    state().get()
}

/// Asks for less motion or not, whatever the system says until it changes.
pub fn set_reduced_motion(cx: &mut App, reduced: bool) {
    cx.set_reduce_motion(reduced);
    let state = state();
    if state.get_untracked() != reduced {
        state.set(reduced);
    }
}

/// Follows the system's setting from now on.
pub(crate) fn install(cx: &mut App) {
    // Tests shouldn't depend on the computer they run on.
    if cfg!(any(test, feature = "test-support")) {
        return;
    }
    system::follow(cx);
}

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
mod system {
    use ashpd::desktop::settings::Settings;
    use ashpd::zvariant::Value;
    use futures::StreamExt;
    use gpui::App;

    const APPEARANCE: &str = "org.freedesktop.appearance";
    const GNOME: &str = "org.gnome.desktop.interface";
    const KDE: &str = "org.kde.kdeglobals.KDE";

    /// What a setting says, if it is one of the three.
    pub(super) fn says(namespace: &str, key: &str, value: &Value<'_>) -> Option<bool> {
        match (namespace, key, value) {
            (APPEARANCE, "reduced-motion", Value::U32(v)) => Some(*v == 1),
            (GNOME, "enable-animations", Value::Bool(on)) => Some(!on),
            (KDE, "AnimationDurationFactor", Value::Str(v)) => v.parse::<f32>().ok().map(|v| v == 0.),
            (KDE, "AnimationDurationFactor", Value::F64(v)) => Some(*v == 0.),
            _ => None,
        }
    }

    pub(super) fn follow(cx: &mut App) {
        cx.spawn(async move |cx| {
            // Desktops without the settings portal say nothing.
            let Ok(settings) = Settings::new().await else { return };
            let mut asked = [false; 3];
            let place = |namespace: &str| [APPEARANCE, GNOME, KDE].iter().position(|n| *n == namespace);
            if let Ok(all) = settings.read_all(&[APPEARANCE, GNOME, KDE]).await {
                for (namespace, values) in &all {
                    for (key, value) in values {
                        if let (Some(i), Some(less)) = (place(namespace), says(namespace, key, value)) {
                            asked[i] = less;
                        }
                    }
                }
            }
            if asked.contains(&true) {
                cx.update(|cx| super::set_reduced_motion(cx, true));
            }
            let Ok(changes) = settings.receive_setting_changed().await else { return };
            let mut changes = std::pin::pin!(changes);
            while let Some(change) = changes.next().await {
                let less = says(change.namespace(), change.key(), change.value());
                if let (Some(i), Some(less)) = (place(change.namespace()), less) {
                    asked[i] = less;
                    let any = asked.contains(&true);
                    cx.update(|cx| super::set_reduced_motion(cx, any));
                }
            }
        })
        .detach();
    }
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
mod system {
    use std::time::Duration;

    use gpui::App;

    #[cfg(target_os = "macos")]
    fn asked() -> bool {
        objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
    }

    #[cfg(target_os = "windows")]
    fn asked() -> bool {
        use windows::Win32::UI::WindowsAndMessaging::{
            SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
        };
        // A BOOL.
        let mut animated = 1i32;
        // SAFETY: this action writes one BOOL to the pointer, which points to
        // a live i32 of that size.
        let read = unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                Some((&raw mut animated).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        };
        read.is_ok() && animated == 0
    }

    pub(super) fn follow(cx: &mut App) {
        let mut last = asked();
        if last {
            super::set_reduced_motion(cx, true);
        }
        // Reading it is a memory access; a change shows within seconds.
        cx.spawn(async move |cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(5)).await;
                let now = asked();
                if now != last {
                    last = now;
                    cx.update(|cx| super::set_reduced_motion(cx, now));
                }
            }
        })
        .detach();
    }
}

#[cfg(not(any(target_os = "linux", target_os = "freebsd", target_os = "macos", target_os = "windows")))]
mod system {
    pub(super) fn follow(_: &mut gpui::App) {}
}

#[cfg(all(test, any(target_os = "linux", target_os = "freebsd")))]
mod tests {
    use ashpd::zvariant::Value;

    use super::system::says;

    #[test]
    fn each_desktops_setting_is_understood() {
        assert_eq!(says("org.freedesktop.appearance", "reduced-motion", &Value::U32(1)), Some(true));
        assert_eq!(says("org.freedesktop.appearance", "reduced-motion", &Value::U32(0)), Some(false));
        assert_eq!(says("org.gnome.desktop.interface", "enable-animations", &Value::Bool(false)), Some(true));
        let factor =
            |v: &'static str| says("org.kde.kdeglobals.KDE", "AnimationDurationFactor", &Value::from(v));
        assert_eq!((factor("0"), factor("0.5")), (Some(true), Some(false)));
        assert_eq!(says("org.freedesktop.appearance", "color-scheme", &Value::U32(1)), None);
    }
}
