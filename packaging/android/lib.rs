//! The Android build of the game: a shared library that MainActivity loads.
//! On other systems this is empty.
#![cfg(target_os = "android")]

include!("../../src/main.rs");

/// miniquad calls this from MainActivity.onCreate.
#[no_mangle]
pub extern "C" fn quad_main() {
    main();
}
