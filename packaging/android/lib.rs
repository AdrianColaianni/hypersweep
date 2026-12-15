//! The Android build of the game: a shared library that MainActivity loads.
//! On other systems this is empty.
#![cfg(target_os = "android")]

include!("../../src/main.rs");

/// miniquad calls this from MainActivity.onCreate.
///
/// Android makes the activity anew when a setting it does not hand to the app changes, such as
/// the navigation style, and may do so after it has destroyed an activity in the background. The
/// process lives on through that, and so does the game: its thread sleeps with no surface and takes
/// the new activity's surface when that comes. So only the first call starts the game. A second
/// game in the same process would share macroquad's one context with the first and crash.
/// `build.sh` drops miniquad's call that would stop the game when an activity is destroyed.
#[no_mangle]
pub extern "C" fn quad_main() {
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    static STARTED: AtomicBool = AtomicBool::new(false);
    if !STARTED.swap(true, Relaxed) {
        main();
    }
}
