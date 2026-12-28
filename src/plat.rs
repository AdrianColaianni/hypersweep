//! What differs between the desktop, Android and the web.

#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;

/// True on a phone or tablet build.
pub const ANDROID: bool = cfg!(target_os = "android");

/// True on a build for a web page.
pub const WEB: bool = cfg!(target_arch = "wasm32");

/// The folder that holds the `config` and `save` files.
#[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
fn data_dir() -> PathBuf {
    let base = std::env::var("XDG_CONFIG_HOME")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".config"));
    base.join("hypersweep")
}

/// The text of one of the game's files, `config` or `save`. None if there is no such file.
#[cfg(not(target_arch = "wasm32"))]
pub fn read(name: &str) -> Option<String> {
    std::fs::read_to_string(data_dir().join(name)).ok()
}

/// Writes one of the game's files.
#[cfg(not(target_arch = "wasm32"))]
pub fn write(name: &str, text: &str) {
    let dir = data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join(name), text);
}

/// Removes one of the game's files.
#[cfg(not(target_arch = "wasm32"))]
pub fn remove(name: &str) {
    let _ = std::fs::remove_file(data_dir().join(name));
}

/// Runs a job beside the game loop, so the picture keeps moving while it works.
#[cfg(not(target_arch = "wasm32"))]
pub fn spawn(job: impl FnOnce() + Send + 'static) {
    std::thread::spawn(job);
}

/// Seconds since some fixed moment, for timing work.
#[cfg(not(target_arch = "wasm32"))]
pub fn clock() -> f64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_secs_f64()
}

/// True where a finger is the main pointer. The game then starts with its phone controls.
#[cfg(not(target_arch = "wasm32"))]
pub fn fingers() -> bool {
    ANDROID
}

/// Screen pixels per dp. 1.0 on the desktop, where the window system scales for us.
#[cfg(not(target_os = "android"))]
pub fn density() -> f32 {
    1.0
}

/// Pixels at the left, top, right and bottom edges that system bars or a camera cutout cover.
#[cfg(not(target_os = "android"))]
pub fn insets() -> [f32; 4] {
    [0.0; 4]
}

/// A short buzz, for when a held finger opens a cell.
#[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
pub fn haptic() {}

/// False while the app is in the background. Always true on the desktop.
#[cfg(not(target_os = "android"))]
pub fn foreground() -> bool {
    true
}

/// Asks for one more frame from a loop that sleeps between frames.
#[cfg(not(target_os = "android"))]
pub fn ask_frame() {
    macroquad::miniquad::window::schedule_update();
}

/// The game loop calls this as each frame starts.
#[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
pub fn frame_began() {}

/// True if a finger event waits to be read. Only a phone has any.
#[cfg(not(target_os = "android"))]
pub fn touches_wait() -> bool {
    false
}

/// Asks for the screen's fastest refresh, or leaves the rate to the system. Only a phone has a say.
#[cfg(not(target_os = "android"))]
pub fn fast_screen(_on: bool) {}

/// True if the machine runs on its battery, so that motion for show should cost less.
/// Looks only twice a minute, so call it as often as you like.
#[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
pub fn on_battery() -> bool {
    use std::cell::Cell;
    thread_local!(static SEEN: Cell<(f64, bool)> = const { Cell::new((f64::MIN, false)) });
    let (at, on) = SEEN.get();
    if clock() - at < 30.0 {
        return on;
    }
    let on = discharging(std::path::Path::new("/sys/class/power_supply"));
    SEEN.set((clock(), on));
    on
}

/// Linux lists the batteries of mice and headsets too. Those have the scope "Device".
#[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
fn discharging(dir: &std::path::Path) -> bool {
    let is = |p: PathBuf, want: &str| std::fs::read_to_string(p).is_ok_and(|t| t.trim() == want);
    std::fs::read_dir(dir).is_ok_and(|all| {
        all.flatten().map(|e| e.path()).any(|p| is(p.join("status"), "Discharging") && is(p.join("type"), "Battery") && !is(p.join("scope"), "Device"))
    })
}

/// Finger events since the last call. Only a phone has any: see the Android version.
#[cfg(not(target_os = "android"))]
pub fn take_touches() -> Vec<(u8, u64, f32, f32)> {
    vec![]
}

// Web side. The page's half is packaging/web/plugin.js, which gives the `hs_` calls below.

#[cfg(target_arch = "wasm32")]
mod web {
    use std::cell::RefCell;

    #[link(wasm_import_module = "env")]
    extern "C" {
        /// Looks a file up in the browser's local storage and holds its text. Returns the length
        /// of the text in bytes, or -1 if there is no such file.
        pub fn hs_read(name: *const u8, name_len: usize) -> i32;
        /// Copies the held text to `to`.
        pub fn hs_take(to: *mut u8);
        pub fn hs_write(name: *const u8, name_len: usize, text: *const u8, text_len: usize);
        pub fn hs_remove(name: *const u8, name_len: usize);
        /// Asks for a frame `ms` milliseconds from now. A newer call replaces the wait.
        pub fn hs_wake(ms: f64);
        /// 1 if the main pointer is a finger.
        pub fn hs_coarse() -> i32;
        pub fn hs_buzz();
        /// 1 if the device runs on its battery, as far as the browser tells.
        pub fn hs_battery() -> i32;
    }

    thread_local! {
        /// The job that the next frame runs first. See `spawn`.
        pub static JOB: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
    }

    /// miniquad's loader checks this against the `version` in plugin.js and warns if they differ.
    /// Raise both when the `hs_` calls change.
    #[no_mangle]
    extern "C" fn hypersweep_crate_version() -> u32 {
        2
    }
}

/// The text of one of the game's files, `config` or `save`. None if there is no such file.
/// A web page has no files: the browser's local storage keeps them, apart for each site.
#[cfg(target_arch = "wasm32")]
pub fn read(name: &str) -> Option<String> {
    let len = unsafe { web::hs_read(name.as_ptr(), name.len()) };
    let mut text = vec![0u8; usize::try_from(len).ok()?];
    unsafe { web::hs_take(text.as_mut_ptr()) };
    String::from_utf8(text).ok()
}

/// Writes one of the game's files. A browser that keeps no storage drops it.
#[cfg(target_arch = "wasm32")]
pub fn write(name: &str, text: &str) {
    unsafe { web::hs_write(name.as_ptr(), name.len(), text.as_ptr(), text.len()) };
}

/// Removes one of the game's files.
#[cfg(target_arch = "wasm32")]
pub fn remove(name: &str) {
    unsafe { web::hs_remove(name.as_ptr(), name.len()) };
}

/// A web page has one thread, so the job cannot run beside the game loop. It runs as the next
/// frame begins, once this frame has shown that the work is under way.
#[cfg(target_arch = "wasm32")]
pub fn spawn(job: impl FnOnce() + Send + 'static) {
    web::JOB.with(|j| *j.borrow_mut() = Some(Box::new(job)));
}

/// The game loop calls this as each frame starts.
#[cfg(target_arch = "wasm32")]
pub fn frame_began() {
    let job = web::JOB.with(|j| j.borrow_mut().take());
    if let Some(job) = job {
        job();
    }
}

/// Seconds since some fixed moment, for timing work. The web has no `Instant`: this is the
/// browser's clock, which counts in milliseconds.
#[cfg(target_arch = "wasm32")]
pub fn clock() -> f64 {
    macroquad::miniquad::date::now()
}

/// True where a finger is the main pointer: the browser of a phone or tablet.
#[cfg(target_arch = "wasm32")]
pub fn fingers() -> bool {
    unsafe { web::hs_coarse() != 0 }
}

/// True if the device runs on its battery, so that motion for show should cost less. Few browsers
/// tell, so a phone or tablet always counts.
#[cfg(target_arch = "wasm32")]
pub fn on_battery() -> bool {
    unsafe { web::hs_battery() != 0 }
}

/// A short buzz, for when a held finger opens a cell. Not every browser can.
#[cfg(target_arch = "wasm32")]
pub fn haptic() {
    unsafe { web::hs_buzz() };
}

/// Asks for one frame this many seconds from now, from a loop that sleeps between frames.
/// A newer call replaces the wait.
#[cfg(target_arch = "wasm32")]
pub fn wake_in(secs: f64) {
    unsafe { web::hs_wake(secs * 1000.0) };
}

// Android side. The Java half is in packaging/android/java: MainActivity pushes the numbers
// here through the native methods of hypersweep_native.Native, so reading them costs nothing.

#[cfg(target_os = "android")]
mod android {
    use macroquad::miniquad::{self, native::android::ndk_sys as sys};
    use std::ffi::{c_void, CStr};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, AtomicI32, AtomicPtr, AtomicU32, AtomicU64, Ordering::Relaxed};
    use std::sync::{Mutex, OnceLock};
    use std::thread::ThreadId;
    use std::time::Instant;

    pub static DATA_DIR: OnceLock<PathBuf> = OnceLock::new();
    /// The bits of an f32.
    pub static DENSITY: AtomicU32 = AtomicU32::new(0);
    pub static INSETS: [AtomicI32; 4] = [AtomicI32::new(0), AtomicI32::new(0), AtomicI32::new(0), AtomicI32::new(0)];
    pub static FOREGROUND: AtomicBool = AtomicBool::new(true);
    /// True once the game loop runs, which is when miniquad can take a wake call.
    static LIVE: AtomicBool = AtomicBool::new(false);
    static UI_THREAD: Mutex<Option<ThreadId>> = Mutex::new(None);
    static VM: AtomicPtr<sys::JavaVM> = AtomicPtr::new(std::ptr::null_mut());
    static ACTIVITY: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
    /// When a frame was last asked for, in ms, or 0 once that frame has begun.
    static ASKED: AtomicU64 = AtomicU64::new(0);
    /// Finger events the game has not read yet: kind, finger id, x, y. See `take_touches`.
    pub static TOUCHES: Mutex<Vec<(u8, u64, f32, f32)>> = Mutex::new(Vec::new());
    /// The fingers of the touch event that the UI thread is handing over now.
    static STAGED: Mutex<Vec<(u8, u64, f32, f32)>> = Mutex::new(Vec::new());

    /// The game loop calls this each frame through `insets`.
    pub fn mark_live() {
        if !LIVE.load(Relaxed) && *UI_THREAD.lock().unwrap() != Some(std::thread::current().id()) {
            LIVE.store(true, Relaxed);
        }
    }

    /// Milliseconds since the first call, and never 0.
    fn now_ms() -> u64 {
        static START: OnceLock<Instant> = OnceLock::new();
        START.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
    }

    /// Asks miniquad for one frame, unless one is on its way. Any thread may call it.
    ///
    /// miniquad on Android takes one message from its queue at a time and draws a whole frame for
    /// each request it finds there. Requests sent faster than the screen can draw pile up, and
    /// the game then draws for seconds after the picture has settled. So at most one waits.
    pub fn ask_frame() {
        if !LIVE.load(Relaxed) || !FOREGROUND.load(Relaxed) {
            return;
        }
        let (now, last) = (now_ms(), ASKED.load(Relaxed));
        // A request this old got lost: one sent as the surface goes away draws nothing.
        if last != 0 && now.saturating_sub(last) < 100 {
            return;
        }
        ASKED.store(now, Relaxed);
        miniquad::window::schedule_update();
    }

    /// The game loop calls this as each frame starts, before it reads the fingers.
    pub fn frame_began() {
        ASKED.store(0, Relaxed);
    }

    /// Runs on the UI thread before the game starts, each time Android makes the activity.
    #[no_mangle]
    unsafe extern "C" fn Java_hypersweep_1native_Native_init(
        env: *mut sys::JNIEnv,
        _class: sys::jobject,
        activity: sys::jobject,
        files_dir: sys::jstring,
        density: sys::jfloat,
    ) {
        LIVE.store(false, Relaxed);
        FOREGROUND.store(true, Relaxed);
        *UI_THREAD.lock().unwrap() = Some(std::thread::current().id());
        let mut vm = std::ptr::null_mut();
        (**env).GetJavaVM.unwrap()(env, &mut vm);
        VM.store(vm, Relaxed);
        // An older activity's reference stays: there is one for each start, and starts are rare.
        ACTIVITY.store((**env).NewGlobalRef.unwrap()(env, activity) as *mut c_void, Relaxed);
        let chars = (**env).GetStringUTFChars.unwrap()(env, files_dir, std::ptr::null_mut());
        if !chars.is_null() {
            let _ = DATA_DIR.set(PathBuf::from(CStr::from_ptr(chars).to_string_lossy().into_owned()));
            (**env).ReleaseStringUTFChars.unwrap()(env, files_dir, chars);
        }
        DENSITY.store(density.to_bits(), Relaxed);
    }

    /// Runs on the UI thread when the bars, the cutout or the screen density change.
    #[no_mangle]
    extern "C" fn Java_hypersweep_1native_Native_metrics(
        _env: *mut sys::JNIEnv,
        _class: sys::jobject,
        density: sys::jfloat,
        left: sys::jint,
        top: sys::jint,
        right: sys::jint,
        bottom: sys::jint,
    ) {
        DENSITY.store(density.to_bits(), Relaxed);
        for (slot, v) in INSETS.iter().zip([left, top, right, bottom]) {
            slot.store(v, Relaxed);
        }
        ask_frame();
    }

    /// Runs on the UI thread from onResume and onPause.
    #[no_mangle]
    extern "C" fn Java_hypersweep_1native_Native_foreground(_env: *mut sys::JNIEnv, _class: sys::jobject, on: sys::jboolean) {
        FOREGROUND.store(on != 0, Relaxed);
        ASKED.store(0, Relaxed);
    }

    /// Runs on the UI thread for each finger in a touch event.
    /// `kind`: 0 down, 1 moved, 2 up, 3 the system took every finger away.
    #[no_mangle]
    extern "C" fn Java_hypersweep_1native_Native_touch(
        _env: *mut sys::JNIEnv,
        _class: sys::jobject,
        kind: sys::jint,
        id: sys::jint,
        x: sys::jfloat,
        y: sys::jfloat,
    ) {
        STAGED.lock().unwrap().push((kind as u8, id as u64, x, y));
    }

    /// Runs on the UI thread after the last finger of a touch event. The game gets the event whole.
    #[no_mangle]
    extern "C" fn Java_hypersweep_1native_Native_touchEnd(_env: *mut sys::JNIEnv, _class: sys::jobject) {
        let mut staged = STAGED.lock().unwrap();
        if LIVE.load(Relaxed) {
            TOUCHES.lock().unwrap().append(&mut staged);
        } else {
            staged.clear();
        }
        drop(staged);
        ask_frame();
    }

    /// Calls a `void name()` method of MainActivity from any thread.
    pub fn call_activity(name: &CStr) {
        let (vm, activity) = (VM.load(Relaxed), ACTIVITY.load(Relaxed) as sys::jobject);
        if vm.is_null() || activity.is_null() {
            return;
        }
        unsafe {
            let mut env: *mut sys::JNIEnv = std::ptr::null_mut();
            let known = (**vm).GetEnv.unwrap()(vm, &mut env as *mut _ as *mut *mut c_void, sys::JNI_VERSION_1_6 as sys::jint);
            // The game thread is not a Java thread. Join it to the VM for this call only: a thread
            // that ends while joined brings the VM down.
            let joined = known != sys::JNI_OK as sys::jint;
            if joined && (**vm).AttachCurrentThread.unwrap()(vm, &mut env, std::ptr::null_mut()) != sys::JNI_OK as sys::jint {
                return;
            }
            let class = (**env).GetObjectClass.unwrap()(env, activity);
            let method = (**env).GetMethodID.unwrap()(env, class, name.as_ptr(), c"()V".as_ptr());
            if method.is_null() {
                (**env).ExceptionClear.unwrap()(env);
            } else {
                (**env).CallVoidMethod.unwrap()(env, activity, method);
            }
            (**env).DeleteLocalRef.unwrap()(env, class);
            if joined {
                (**vm).DetachCurrentThread.unwrap()(vm);
            }
        }
    }
}

/// The app's own files folder, from Context.getFilesDir().
#[cfg(target_os = "android")]
fn data_dir() -> PathBuf {
    android::DATA_DIR.get().cloned().unwrap_or_else(|| PathBuf::from("/data/data/org.hypersweep.game/files"))
}

/// Screen pixels per dp, from DisplayMetrics.density. miniquad gives sizes in raw pixels.
#[cfg(target_os = "android")]
pub fn density() -> f32 {
    let d = f32::from_bits(android::DENSITY.load(std::sync::atomic::Ordering::Relaxed));
    if d > 0.0 {
        d
    } else {
        1.0
    }
}

/// Pixels at the left, top, right and bottom edges that the status bar, the navigation or gesture
/// bar, or a camera cutout cover. The game draws under all of them. Cheap: call it every frame.
/// A change draws a new frame by itself.
#[cfg(target_os = "android")]
pub fn insets() -> [f32; 4] {
    android::mark_live();
    [0, 1, 2, 3].map(|i| android::INSETS[i].load(std::sync::atomic::Ordering::Relaxed) as f32)
}

/// A short buzz, for when a held finger opens a cell. Android stays silent if the player has
/// turned touch feedback off.
#[cfg(target_os = "android")]
pub fn haptic() {
    android::call_activity(c"haptic");
}

/// Asks for the screen's fastest refresh, or leaves the rate to the system.
///
/// A phone keeps its screen at the rate a surface asked for as long as the surface shows, even if
/// the game draws nothing. A fast screen costs power all that time, so ask only while things move.
#[cfg(target_os = "android")]
pub fn fast_screen(on: bool) {
    android::call_activity(if on { c"fastScreen" } else { c"calmScreen" });
}

/// A phone always counts as running on its battery.
#[cfg(target_os = "android")]
pub fn on_battery() -> bool {
    true
}

/// True if a finger event waits to be read.
#[cfg(target_os = "android")]
pub fn touches_wait() -> bool {
    !android::TOUCHES.lock().unwrap().is_empty()
}

/// False from onPause to onResume. The game must not ask for frames then: with no surface to draw
/// on, miniquad would spin until the player comes back.
#[cfg(target_os = "android")]
pub fn foreground() -> bool {
    android::FOREGROUND.load(std::sync::atomic::Ordering::Relaxed)
}

/// Asks for one more frame, unless one is already on its way.
#[cfg(target_os = "android")]
pub fn ask_frame() {
    android::ask_frame();
}

/// The game loop calls this as each frame starts, before it reads the fingers.
#[cfg(target_os = "android")]
pub fn frame_began() {
    android::frame_began();
}

/// Finger events since the last call, oldest first: kind, finger id, x, y in screen pixels.
/// Kind 0 is a finger down, 1 a move, 2 a finger up, and 3 means the system took every finger away.
///
/// MainActivity sends these straight from the UI thread, and each one asks for a frame. miniquad
/// has touch messages too, but they wait in one queue with its frame requests, so a frame can
/// start before the newest touch is read.
#[cfg(target_os = "android")]
pub fn take_touches() -> Vec<(u8, u64, f32, f32)> {
    std::mem::take(&mut *android::TOUCHES.lock().unwrap())
}

#[cfg(all(test, not(any(target_os = "android", target_arch = "wasm32"))))]
mod tests {
    use super::*;

    #[test]
    fn only_the_machines_own_battery_counts() {
        let dir = std::env::temp_dir().join(format!("hypersweep-power-{}", std::process::id()));
        let put = |name: &str, kind: &str, scope: Option<&str>, status: &str| {
            let d = dir.join(name);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("type"), format!("{kind}\n")).unwrap();
            std::fs::write(d.join("status"), format!("{status}\n")).unwrap();
            if let Some(s) = scope {
                std::fs::write(d.join("scope"), format!("{s}\n")).unwrap();
            }
        };
        assert!(!discharging(&dir));
        put("mouse", "Battery", Some("Device"), "Discharging");
        put("BAT0", "Battery", None, "Charging");
        assert!(!discharging(&dir));
        put("BAT0", "Battery", None, "Discharging");
        assert!(discharging(&dir));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
