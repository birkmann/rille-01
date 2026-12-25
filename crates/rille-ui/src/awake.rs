//! Keeps the screen on and unlocked while music plays: the DJ may not touch
//! the computer for a whole track. Linux only.

use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Kept on this long after the music stopped. The desktop counts from the
/// last key or mouse move, so without this a short break could lock at once.
const AFTER: Duration = Duration::from_secs(5 * 60);

#[derive(Default)]
struct Awake {
    last_active: Option<Instant>,
    on: bool,
}

impl Awake {
    /// Whether the screen is to be kept on from now, if that changed.
    fn update(&mut self, active: bool, now: Instant) -> Option<bool> {
        if active {
            self.last_active = Some(now);
        }
        let on = self.last_active.is_some_and(|t| now.saturating_duration_since(t) < AFTER);
        (std::mem::replace(&mut self.on, on) != on).then_some(on)
    }
}

static STATE: Mutex<Awake> = Mutex::new(Awake { last_active: None, on: false });

/// Called on every UI tick (UI thread only) with whether music plays.
pub fn update(active: bool) {
    let change = STATE.lock().unwrap_or_else(|e| e.into_inner()).update(active, Instant::now());
    if let Some(on) = change {
        keep_screen_on(on);
    }
}

#[cfg(target_os = "linux")]
fn keep_screen_on(on: bool) {
    unsafe extern "C" {
        fn rille_keep_screen_on(on: bool);
    }
    // SAFETY: defined in awake.cpp with this signature; called on the UI
    // thread while the Qt application exists.
    unsafe { rille_keep_screen_on(on) }
}

#[cfg(not(target_os = "linux"))]
fn keep_screen_on(_on: bool) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stays_on_while_playing_and_a_while_after() {
        let mut a = Awake::default();
        let t = Instant::now();
        let s = |n| t + Duration::from_secs(n);
        assert_eq!(a.update(false, t), None);
        assert_eq!(a.update(true, s(1)), Some(true));
        assert_eq!(a.update(true, s(3600)), None);
        // A break shorter than the hold changes nothing.
        assert_eq!(a.update(false, s(3700)), None);
        assert_eq!(a.update(true, s(3800)), None);
        assert_eq!(a.update(false, s(3800 + 299)), None);
        assert_eq!(a.update(false, s(3800 + 300)), Some(false));
        assert_eq!(a.update(false, s(9000)), None);
    }
}
