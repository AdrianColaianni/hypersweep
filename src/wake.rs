//! When the game loop sleeps and what wakes it, and whether the window has the focus or can be seen.

use crate::plat;
use macroquad::miniquad;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::mpsc;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;

/// Frames the game loop has begun. The waker on X11 reads it to tell whether its wake-up drew one.
pub static FRAMES: AtomicU32 = AtomicU32::new(0);
/// True once X11 tells the game about its window, so that nothing needs to be asked again and again.
static WATCHED: AtomicBool = AtomicBool::new(false);
/// The game's window as X11 numbers it, once `WATCHED`.
static WINDOW: AtomicU64 = AtomicU64::new(0);
/// False while other windows cover the game's window or it is off the screen.
static VISIBLE: AtomicBool = AtomicBool::new(true);

/// True where a change of focus, or a window that comes back into view, draws a frame by itself.
pub fn watched() -> bool {
    plat::ANDROID || plat::WEB || WATCHED.load(Relaxed)
}

/// False if no part of the window can be seen. Then nothing needs to move.
pub fn visible() -> bool {
    VISIBLE.load(Relaxed)
}

/// Tells whether the game's window has the keyboard focus. Only the desktop asks.
///
/// miniquad passes on X11's focus events, but those also come when the focus has not moved: a
/// window manager that takes a key for itself, as dwm does for each of its shortcuts, grabs the
/// keyboard, and X tells the window its focus is gone until the key is let go. The game must not
/// pause for that. So once an event says the focus is gone, it is gone only if X now names some other
/// window, for a grab leaves the focus where it was. `Watcher` finds which window is the game's own.
/// If it did not, then while the events say the focus is here, this asks X which window has it and
/// keeps the answer.
pub struct FocusWatch {
    /// The id macroquad gave for hearing miniquad's events. None on a phone.
    events: Option<usize>,
    /// What the focus events say.
    pub here: bool,
    /// The window X named the last time the events said the focus was here, and the game's own
    /// window: the one X named twice running. A lone answer may come just after the focus left.
    last: Option<u64>,
    own: Option<u64>,
}

impl miniquad::EventHandler for FocusWatch {
    fn update(&mut self) {}
    fn draw(&mut self) {}
    fn window_minimized_event(&mut self) {
        self.here = false;
    }
    fn window_restored_event(&mut self) {
        self.here = true;
    }
}

impl FocusWatch {
    pub fn new() -> FocusWatch {
        let events = (!plat::ANDROID).then(macroquad::input::utils::register_input_subscriber);
        FocusWatch { events, here: true, last: None, own: None }
    }

    /// Call once a frame, from the thread that draws.
    pub fn focused(&mut self) -> bool {
        let Some(id) = self.events else { return true };
        macroquad::input::utils::repeat_all_miniquad_input(self, id);
        if WATCHED.load(Relaxed) {
            // The window is known, so X need be asked only when the events say the focus is gone.
            return self.here || x_focus() == Some(WINDOW.load(Relaxed));
        }
        let now = x_focus();
        if self.here {
            if now.is_some() && now == self.last {
                self.own = now;
            }
            self.last = now;
            return true;
        }
        self.last = None;
        self.own.is_some() && now == self.own
    }
}

/// The window that has the keyboard focus, as X11 numbers it. None with no X11 to ask.
#[cfg(target_os = "linux")]
fn x_focus() -> Option<u64> {
    type GetFocus = unsafe extern "C" fn(Dpy, *mut c_ulong, *mut c_int) -> c_int;
    thread_local! {
        // The game's own connection to the X server, and Xlib's call. Found on the first use.
        static X: Option<(Dpy, GetFocus)> = unsafe {
            (|| {
                let x11 = Module::load("libX11.so.6").ok()?;
                let gl = Module::load("libGL.so.1").ok()?;
                let current: unsafe extern "C" fn() -> Dpy = gl.get_symbol("glXGetCurrentDisplay").ok()?;
                let get: GetFocus = x11.get_symbol("XGetInputFocus").ok()?;
                // The libraries stay loaded for the life of the game.
                std::mem::forget((x11, gl));
                let dpy = current();
                (!dpy.is_null()).then_some((dpy, get))
            })()
        };
    }
    X.with(|x| {
        let (dpy, get) = (*x)?;
        let (mut win, mut revert): (c_ulong, c_int) = (0, 0);
        unsafe { get(dpy, &mut win, &mut revert) };
        Some(win as u64)
    })
}

#[cfg(not(target_os = "linux"))]
fn x_focus() -> Option<u64> {
    None
}

/// Wakes the sleeping event loop the given number of seconds from now. A newer call replaces the wait.
pub type Waker = Box<dyn Fn(f64)>;

#[cfg(target_os = "linux")]
use macroquad::miniquad::native::{linux_x11::libx11::XEvent, module::Module};
#[cfg(target_os = "linux")]
use std::ffi::{c_char, c_int, c_long, c_uint, c_ulong, c_void};
/// A connection to the X server.
#[cfg(target_os = "linux")]
type Dpy = *mut c_void;

/// How long the waker on X11 gives a wake-up to start a frame before it sends another. Less than
/// one refresh of a 280 Hz screen, so a wake-up that was lost costs no frame on most screens.
#[cfg(target_os = "linux")]
const WAKE_AGAIN: Duration = Duration::from_millis(2);

/// Starts a thread that wakes the sleeping event loop a given number of seconds after each message.
///
/// With `blocking_event_loop`, miniquad on X11 sleeps in XNextEvent until an X event comes in, and
/// macroquad draws a frame only for the input events named in `update_on`. `schedule_update` from
/// another thread does not end that sleep, and it takes a lock the main loop reads with
/// `try_lock().unwrap()`, so it could crash the game. Instead this makes a hidden window on the
/// game's own X connection, and the thread sends it a press of mouse button 6 over a second
/// connection. miniquad does not check which window an event is for and reads the press as one
/// notch of sideways wheel, which this game does not use, and macroquad then draws a frame.
///
/// One press does not always draw a frame. miniquad counts the events that wait, and when no frame
/// is due it reads that many and one more. A press that comes in while a frame is still on its way
/// to the screen waits with the rest: miniquad reads it, notes that a frame is due, and then sleeps
/// for the one more, until the mouse moves. So the thread presses again every `WAKE_AGAIN` until
/// the game loop begins a frame. miniquad draws one frame however many presses it reads.
///
/// It also has `watch` tell it when the focus or the view of the window changes, and wakes the loop then.
///
/// None means there is no X11 with GLX, and the caller must ask for every frame itself.
#[cfg(target_os = "linux")]
pub fn spawn_waker() -> Option<Waker> {
    unsafe {
        let x11 = Module::load("libX11.so.6").ok()?;
        let gl = Module::load("libGL.so.1").ok()?;
        let current: unsafe extern "C" fn() -> Dpy = gl.get_symbol("glXGetCurrentDisplay").ok()?;
        let root: unsafe extern "C" fn(Dpy) -> c_ulong = x11.get_symbol("XDefaultRootWindow").ok()?;
        let create: unsafe extern "C" fn(Dpy, c_ulong, c_int, c_int, c_uint, c_uint, c_uint, c_ulong, c_ulong) -> c_ulong =
            x11.get_symbol("XCreateSimpleWindow").ok()?;
        let open: unsafe extern "C" fn(*const c_char) -> Dpy = x11.get_symbol("XOpenDisplay").ok()?;
        let send: unsafe extern "C" fn(Dpy, c_ulong, c_int, c_long, *mut XEvent) -> c_int =
            x11.get_symbol("XSendEvent").ok()?;
        let flush: unsafe extern "C" fn(Dpy) -> c_int = x11.get_symbol("XFlush").ok()?;
        let sync: unsafe extern "C" fn(Dpy, c_int) -> c_int = x11.get_symbol("XSync").ok()?;
        let watcher = Watcher::load(&x11);
        // The libraries stay loaded for the life of the game.
        std::mem::forget((x11, gl));
        let (main, own) = (current(), open(std::ptr::null()) as usize);
        if main.is_null() || own == 0 {
            return None;
        }
        // Never mapped, so never seen. The X server sends an event with no mask to the window's maker.
        let win = create(main, root(main), 0, 0, 1, 1, 0, 0, 0);
        // Until the server has done all this, another connection would not find the windows.
        sync(main, 0);
        let (tx, rx) = mpsc::channel::<Msg>();
        if let Some(w) = watcher {
            w.watch(open(std::ptr::null()), win, tx.clone());
        }
        std::thread::spawn(move || {
            let mut ev: XEvent = std::mem::zeroed();
            ev.xbutton.type_0 = 4;
            ev.xbutton.window = win;
            ev.xbutton.button = 6;
            let mut wake = move || {
                send(own as Dpy, win, 0, 0, &mut ev);
                flush(own as Dpy);
            };
            // The count of frames when the window last changed. A frame begun since then has seen the change.
            let mut changed = None;
            // What the thread waits for: a message, the moment to wake the loop, or the frame that
            // the wake-up is for. The last holds the count of frames from before the wake-up.
            enum Wait {
                Message,
                Timer(f64),
                Frame(u32),
            }
            let mut wait = Wait::Message;
            loop {
                let got = match wait {
                    Wait::Message => rx.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected),
                    Wait::Timer(s) => rx.recv_timeout(Duration::from_secs_f64(s)),
                    Wait::Frame(_) => rx.recv_timeout(WAKE_AGAIN),
                };
                let n = FRAMES.load(Relaxed);
                wait = match (got, wait) {
                    (Err(mpsc::RecvTimeoutError::Disconnected), _) => return,
                    // The frame that asks for this sleep may have begun before the window changed.
                    (Ok(Msg::Sleep(_)), _) if changed.take() == Some(n) => {
                        wake();
                        Wait::Frame(n)
                    }
                    // A newer message replaces the wait.
                    (Ok(Msg::Sleep(s)), _) => Wait::Timer(s),
                    (Ok(Msg::Changed), _) => {
                        changed = Some(n);
                        wake();
                        Wait::Frame(n)
                    }
                    (Err(_), Wait::Timer(_)) => {
                        wake();
                        Wait::Frame(n)
                    }
                    // No frame yet. miniquad may have read the press and gone back to sleep, so press again.
                    (Err(_), Wait::Frame(was)) if was == n => {
                        wake();
                        Wait::Frame(n)
                    }
                    (Err(_), _) => Wait::Message,
                };
            }
        });
        Some(Box::new(move |s| {
            let _ = tx.send(Msg::Sleep(s));
        }))
    }
}

/// What the waker's thread on X11 can be told.
#[cfg(target_os = "linux")]
enum Msg {
    /// Wake the loop this many seconds from now.
    Sleep(f64),
    /// The focus or the view of the window changed: draw a frame.
    Changed,
}

/// The calls of Xlib that `watch` needs.
#[cfg(target_os = "linux")]
struct Watcher {
    root: unsafe extern "C" fn(Dpy) -> c_ulong,
    tree: unsafe extern "C" fn(Dpy, c_ulong, *mut c_ulong, *mut c_ulong, *mut *mut c_ulong, *mut c_uint) -> c_int,
    name: unsafe extern "C" fn(Dpy, c_ulong, *mut *mut c_char) -> c_int,
    free: unsafe extern "C" fn(*mut c_void) -> c_int,
    select: unsafe extern "C" fn(Dpy, c_ulong, c_long) -> c_int,
    sync: unsafe extern "C" fn(Dpy, c_int) -> c_int,
    next: unsafe extern "C" fn(Dpy, *mut XEvent) -> c_int,
    on_error: unsafe extern "C" fn(Option<OnError>) -> Option<OnError>,
}

#[cfg(target_os = "linux")]
type OnError = unsafe extern "C" fn(Dpy, *mut c_void) -> c_int;

/// Xlib ends the program on an error if nobody handles it.
#[cfg(target_os = "linux")]
unsafe extern "C" fn no_matter(_: Dpy, _: *mut c_void) -> c_int {
    0
}

#[cfg(target_os = "linux")]
impl Watcher {
    unsafe fn load(x11: &Module) -> Option<Watcher> {
        Some(Watcher {
            root: x11.get_symbol("XDefaultRootWindow").ok()?,
            tree: x11.get_symbol("XQueryTree").ok()?,
            name: x11.get_symbol("XFetchName").ok()?,
            free: x11.get_symbol("XFree").ok()?,
            select: x11.get_symbol("XSelectInput").ok()?,
            sync: x11.get_symbol("XSync").ok()?,
            next: x11.get_symbol("XNextEvent").ok()?,
            on_error: x11.get_symbol("XSetErrorHandler").ok()?,
        })
    }

    /// Finds the game's window under `at`. X numbers the windows of one connection close together and
    /// those of two connections far apart, so it is the one with a name and a number near `mate`'s.
    unsafe fn find(&self, dpy: Dpy, at: c_ulong, mate: c_ulong, depth: u32) -> Option<c_ulong> {
        let (mut root, mut parent, mut list, mut n) = (0, 0, std::ptr::null_mut(), 0);
        if (self.tree)(dpy, at, &mut root, &mut parent, &mut list, &mut n) == 0 || list.is_null() {
            return None;
        }
        let kids = std::slice::from_raw_parts(list, n as usize).to_vec();
        (self.free)(list as *mut c_void);
        let own = kids.iter().copied().find(|&w| {
            let mut name = std::ptr::null_mut();
            let named = w != mate && w.abs_diff(mate) < 4096 && (self.name)(dpy, w, &mut name) != 0;
            if !name.is_null() {
                (self.free)(name as *mut c_void);
            }
            named
        });
        // A window manager may have put the window inside one of its own.
        own.or_else(|| (depth > 0).then(|| kids.iter().find_map(|&w| self.find(dpy, w, mate, depth - 1))).flatten())
    }

    /// Starts a thread that listens for changes to the game's window, over a connection of its own.
    /// macroquad draws no frame for them. `mate` is another window of the game's connection.
    unsafe fn watch(self, dpy: Dpy, mate: c_ulong, tx: mpsc::Sender<Msg>) {
        if dpy.is_null() {
            return;
        }
        // Any window may close between the server naming it and this asking about it.
        let before = (self.on_error)(Some(no_matter));
        let win = self.find(dpy, (self.root)(dpy), mate, 4);
        if let Some(win) = win {
            // ExposureMask, VisibilityChangeMask, StructureNotifyMask and FocusChangeMask.
            (self.select)(dpy, win, 1 << 15 | 1 << 16 | 1 << 17 | 1 << 21);
        }
        (self.sync)(dpy, 0);
        (self.on_error)(before);
        let Some(win) = win else { return };
        WINDOW.store(win as u64, Relaxed);
        WATCHED.store(true, Relaxed);
        let dpy = dpy as usize;
        std::thread::spawn(move || loop {
            let mut ev: XEvent = std::mem::zeroed();
            (self.next)(dpy as Dpy, &mut ev);
            let tell = match ev.type_0 {
                // FocusIn, FocusOut and Expose.
                9 | 10 | 12 => true,
                // VisibilityNotify. State 2 is a window that others cover. UnmapNotify and MapNotify.
                15 | 18 | 19 => {
                    let seen = ev.type_0 == 19 || ev.type_0 == 15 && ev.xvisibility.state != 2;
                    !VISIBLE.swap(seen, Relaxed) && seen
                }
                _ => false,
            };
            if tell && tx.send(Msg::Changed).is_err() {
                return;
            }
        });
    }
}

/// On Android another thread may ask for a frame. `plat::ask_frame` does not ask while the game
/// is in the background: with no surface to draw on, the request would keep the render thread busy.
#[cfg(target_os = "android")]
pub fn spawn_waker() -> Option<Waker> {
    let (tx, rx) = mpsc::channel::<f64>();
    std::thread::spawn(move || {
        let mut wait = None;
        loop {
            wait = match wait {
                None => match rx.recv() {
                    Ok(s) => Some(s),
                    Err(_) => return,
                },
                Some(s) => match rx.recv_timeout(Duration::from_secs_f64(s)) {
                    Ok(s) => Some(s),
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        plat::ask_frame();
                        None
                    }
                    Err(_) => return,
                },
            };
        }
    });
    Some(Box::new(move |s| {
        let _ = tx.send(s);
    }))
}

/// A web page has no thread to do the waiting: the browser's own timer asks for the frame.
#[cfg(target_arch = "wasm32")]
pub fn spawn_waker() -> Option<Waker> {
    Some(Box::new(plat::wake_in))
}

#[cfg(not(any(target_os = "linux", target_os = "android", target_arch = "wasm32")))]
pub fn spawn_waker() -> Option<Waker> {
    None
}

