//! The title's life cycle. A console title is never told it is closing:
//! quitting it or launching a new game first constrains it (its
//! constrained-change routines run), then suspends it (its suspend routines
//! run, and it has a second to save) and then ends the process. Closing the
//! title's window does the same here; a new launch then starts `victory`
//! again, which waits for this process to be gone.
#![allow(non_snake_case)]
#![allow(clippy::not_unsafe_ptr_arg_deref)]
#![allow(clippy::too_many_arguments)]

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::thread::ThreadId;
use std::time::Duration;

use windows_sys::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
use windows_sys::Win32::UI::WindowsAndMessaging::{self as wm, HMENU};
use windows_sys::core::{PCSTR, PCWSTR, w};

use crate::{HleModule, hle_export};

/// A suspend routine (`quiesced`) or a constrained-change routine
/// (`constrained`): both take a flag and the title's context.
type Routine = extern "system" fn(flag: u8, context: *mut c_void);

/// Registration id, routine and context.
type Registration = (usize, Routine, usize);

/// Registered routines and the invocations currently running outside the lock.
struct NotificationState {
    entries: Vec<Registration>,
    running: Vec<(usize, ThreadId)>,
}

/// A notification list whose unregistration waits for any in-flight invocation
/// of that registration on another thread to return, matching Windows PSM.
struct Notifications {
    state: Mutex<NotificationState>,
    done: Condvar,
}

impl Notifications {
    const fn new() -> Self {
        Self {
            state: Mutex::new(NotificationState {
                entries: Vec::new(),
                running: Vec::new(),
            }),
            done: Condvar::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, NotificationState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn len(&self) -> usize {
        self.lock().entries.len()
    }

    /// Adds `routine` and writes its registration id before publishing it.
    fn register(
        &self,
        routine: Option<Routine>,
        context: *mut c_void,
        registration: *mut usize,
    ) -> u32 {
        let Some(routine) = routine else {
            return ERROR_INVALID_PARAMETER;
        };
        if registration.is_null() {
            return ERROR_INVALID_PARAMETER;
        }
        static NEXT: AtomicUsize = AtomicUsize::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let mut state = self.lock();
        // SAFETY: checked non-null; the title passes room for its registration.
        unsafe { registration.write(id) };
        state.entries.push((id, routine, context as usize));
        0
    }

    /// Removes `registration` and waits for any in-flight invocation on
    /// another thread to finish before returning.
    fn unregister(&self, registration: usize) {
        let me = std::thread::current().id();
        let mut state = self.lock();
        state.entries.retain(|&(id, ..)| id != registration);
        while state
            .running
            .iter()
            .any(|&(id, thread)| id == registration && thread != me)
        {
            state = self.done.wait(state).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// Invokes each registered routine with `flag`, re-checking registration
    /// before each call so routines unregistered mid-dispatch are skipped.
    fn notify(&self, flag: u8) {
        let ids: Vec<usize> = self.lock().entries.iter().map(|&(id, ..)| id).collect();
        let me = std::thread::current().id();
        for id in ids {
            let target = {
                let mut state = self.lock();
                let found = state
                    .entries
                    .iter()
                    .find(|&&(entry_id, ..)| entry_id == id)
                    .map(|&(_, routine, context)| (routine, context));
                if found.is_some() {
                    state.running.push((id, me));
                }
                found
            };
            let Some((routine, context)) = target else {
                continue;
            };
            let _active = Active {
                notifications: self,
                id,
                thread: me,
            };
            routine(flag, context as *mut c_void);
        }
    }
}

/// RAII guard marking an in-flight callback finished even on unwind.
struct Active<'a> {
    notifications: &'a Notifications,
    id: usize,
    thread: ThreadId,
}

impl Drop for Active<'_> {
    fn drop(&mut self) {
        let mut state = self.notifications.lock();
        if let Some(pos) = state
            .running
            .iter()
            .rposition(|&(id, thread)| id == self.id && thread == self.thread)
        {
            state.running.swap_remove(pos);
        }
        drop(state);
        self.notifications.done.notify_all();
    }
}

/// Each suspend routine.
static ROUTINES: Notifications = Notifications::new();

/// Each constrained-change routine.
static CONSTRAINED: Notifications = Notifications::new();

/// How long the console lets suspend routines run before it ends the title.
const SUSPEND_DEADLINE: Duration = Duration::from_secs(1);

const ERROR_INVALID_PARAMETER: u32 = 87;

pub extern "system" fn RegisterAppStateChangeNotification(
    routine: Option<Routine>,
    context: *mut c_void,
    registration: *mut usize,
) -> u32 {
    ROUTINES.register(routine, context, registration)
}

pub extern "system" fn UnregisterAppStateChangeNotification(registration: usize) {
    ROUTINES.unregister(registration);
}

/// The host's own version never calls the routine (a desktop app is never
/// constrained), so a title waiting for it would never suspend.
pub extern "system" fn RegisterAppConstrainedChangeNotification(
    routine: Option<Routine>,
    context: *mut c_void,
    registration: *mut usize,
) -> u32 {
    CONSTRAINED.register(routine, context, registration)
}

pub extern "system" fn UnregisterAppConstrainedChangeNotification(registration: usize) {
    CONSTRAINED.unregister(registration);
}

/// The window procedure a title window had before ours. `victory_gpu`'s
/// `title_window` looks for this property by its name too, to know the
/// title's window from the others of the process.
const TITLE_PROC: PCWSTR = w!("victory.wndproc");

/// Fullscreen, the English keyboard and the mouse capture are asked for
/// (`=1`, or the F1 menu): left unset, the window and input stay as before.
pub(super) fn enabled(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|v| v == "1")
}

fn fullscreen(hwnd: HWND) {
    if !enabled("VICTORY_FULLSCREEN") {
        return;
    }
    // SAFETY: this thread owns the newly created top-level window.
    unsafe {
        let (width, height) = std::env::var("VICTORY_FULLSCREEN_RES")
            .ok().as_deref().and_then(parse_window_limit)
            .unwrap_or_else(|| (wm::GetSystemMetrics(wm::SM_CXSCREEN), wm::GetSystemMetrics(wm::SM_CYSCREEN)));
        let style = wm::GetWindowLongW(hwnd, wm::GWL_STYLE) as u32;
        let ex = wm::GetWindowLongW(hwnd, wm::GWL_EXSTYLE) as u32;
        wm::SetWindowLongW(hwnd, wm::GWL_STYLE, ((style & !wm::WS_OVERLAPPEDWINDOW) | wm::WS_POPUP) as i32);
        wm::SetWindowLongW(hwnd, wm::GWL_EXSTYLE, (ex & !(wm::WS_EX_CLIENTEDGE | wm::WS_EX_WINDOWEDGE | wm::WS_EX_DLGMODALFRAME | wm::WS_EX_STATICEDGE)) as i32);
        wm::SetWindowPos(hwnd, std::ptr::null_mut(), 0, 0, width, height,
            wm::SWP_FRAMECHANGED | wm::SWP_NOZORDER | wm::SWP_NOACTIVATE);
    }
}

/// `VICTORY_WINDOW_MAXIMIZED=1` (the launcher's default): the title's window
/// starts maximized (not with `VICTORY_FULLSCREEN`). Again two seconds later
/// if the title showed it in its own size meanwhile; after that the player's
/// choice stands.
fn maximized(hwnd: HWND) {
    if !enabled("VICTORY_WINDOW_MAXIMIZED") || enabled("VICTORY_FULLSCREEN") {
        return;
    }
    // SAFETY: this thread owns the newly created top-level window.
    unsafe { wm::ShowWindow(hwnd, wm::SW_MAXIMIZE) };
    let at = hwnd as usize;
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(2));
        let hwnd = at as HWND;
        // SAFETY: a window handle; the calls fail harmlessly if it is gone.
        unsafe {
            if wm::IsWindow(hwnd) != 0 && wm::IsZoomed(hwnd) == 0 && wm::IsIconic(hwnd) == 0 {
                wm::ShowWindowAsync(hwnd, wm::SW_MAXIMIZE);
            }
        }
    });
}

/// Julio (11/29): the window's title bar black with pink letters (Windows
/// 11; earlier Windows leave it as it is). `VICTORY_TITLE_BAR=0`: Windows'
/// own colours.
fn title_bar(hwnd: HWND) {
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
    if std::env::var_os("VICTORY_TITLE_BAR").is_some_and(|v| v == "0") {
        return;
    }
    // DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR.
    const DARK: u32 = 20;
    const BORDER: u32 = 34;
    const CAPTION: u32 = 35;
    const TEXT: u32 = 36;
    // COLORREF is 0x00BBGGRR: black, and hot pink (255, 105, 180).
    const BLACK: u32 = 0x0000_0000;
    const PINK: u32 = 0x00B4_69FF;
    let set = |attribute: u32, value: u32| {
        // SAFETY: a window of ours and a 4-byte value; an attribute this
        // Windows does not know is refused and nothing changes.
        unsafe { DwmSetWindowAttribute(hwnd, attribute, (&raw const value).cast(), 4) };
    };
    set(DARK, 1);
    set(CAPTION, BLACK);
    set(TEXT, PINK);
    set(BORDER, PINK);
}

fn english_input() {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse as kb;
    if !enabled("VICTORY_IME_ENGLISH") {
        return;
    }
    // SAFETY: enumerate loaded layouts; activate only on the window's thread.
    unsafe {
        static ENGLISH: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
        let layout = *ENGLISH.get_or_init(|| {
            let mut layouts = vec![std::ptr::null_mut(); kb::GetKeyboardLayoutList(0, std::ptr::null_mut()).max(0) as usize];
            let count = kb::GetKeyboardLayoutList(layouts.len() as i32, layouts.as_mut_ptr()).max(0) as usize;
            let found = layouts.iter().take(count).find(|&&h| h as usize & 0xffff_ffff == 0x0409_0409).copied();
            if found.is_none() { tracing::warn!("en-US keyboard layout unavailable; keeping current input language"); }
            found.unwrap_or(std::ptr::null_mut()) as usize
        });
        if layout != 0 { kb::ActivateKeyboardLayout(layout as kb::HKL, 0); }
    }
}

#[derive(Default)]
struct MouseCapture {
    window: usize,
    center: (i32, i32),
    reference: Option<(i32, i32)>,
    hidden: i32,
}
static MOUSE_CAPTURE: std::sync::LazyLock<Mutex<MouseCapture>> =
    std::sync::LazyLock::new(|| Mutex::new(MouseCapture::default()));

fn capture_mouse(hwnd: HWND, active: bool) {
    if !enabled("VICTORY_MOUSE_CAPTURE") { return; }
    let mut state = MOUSE_CAPTURE.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: runs on the window thread; local geometry, balanced cursor count.
    unsafe {
        if active && !wm::GetParent(hwnd).is_null() { return; }
        let active = active && wm::GetForegroundWindow() == hwnd && wm::IsIconic(hwnd) == 0;
        if !active {
            if state.window == hwnd as usize {
                wm::ClipCursor(std::ptr::null());
                for _ in 0..state.hidden { wm::ShowCursor(1); }
                *state = MouseCapture::default();
            }
            return;
        }
        if state.window != 0 && state.window != hwnd as usize { return; }
        let (mut area, mut origin) = (RECT::default(), POINT::default());
        if wm::GetClientRect(hwnd, &mut area) == 0 || ClientToScreen(hwnd, &mut origin) == 0
            || area.right <= 0 || area.bottom <= 0 { return; }
        let center = (origin.x + area.right / 2, origin.y + area.bottom / 2);
        area.left += origin.x; area.right += origin.x;
        area.top += origin.y; area.bottom += origin.y;
        if wm::ClipCursor(&area) == 0 { return; }
        if state.window == 0 {
            state.hidden = 1 + (wm::ShowCursor(0) + 1).max(0);
            for _ in 1..state.hidden { wm::ShowCursor(0); }
        }
        if state.center != center { state.reference = None; }
        state.window = hwnd as usize;
        state.center = center;
    }
}

pub(super) fn captured_mouse_delta() -> Option<(i64, i64)> {
    if !enabled("VICTORY_MOUSE_CAPTURE") { return None; }
    let mut state = MOUSE_CAPTURE.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: sampling and warping serialize with capture/focus messages.
    unsafe {
        if state.window == 0 || wm::GetForegroundWindow() as usize != state.window { return None; }
        let mut point = POINT::default();
        if wm::GetCursorPos(&mut point) == 0 { state.reference = None; return None; }
        let point = (point.x, point.y);
        let warp = std::env::var_os("VICTORY_MOUSE_WARP").is_some_and(|v| v == "1");
        let warped = (warp && wm::SetCursorPos(state.center.0, state.center.1) != 0)
            .then_some(state.center);
        Some(mouse_motion(&mut state.reference, point, warped))
    }
}

fn mouse_motion(reference: &mut Option<(i32, i32)>, point: (i32, i32), warped: Option<(i32, i32)>) -> (i64, i64) {
    let delta = reference.map_or((0, 0), |(x, y)|
        (i64::from(point.0) - i64::from(x), i64::from(point.1) - i64::from(y)));
    *reference = Some(warped.unwrap_or(point));
    delta
}

pub extern "system" fn CreateWindowExW(
    ex_style: u32,
    class: PCWSTR,
    name: PCWSTR,
    style: u32,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    parent: HWND,
    menu: HMENU,
    instance: HINSTANCE,
    param: *const c_void,
) -> HWND {
    let (x, y, width, height) = fit(parent, x, y, width, height);
    // SAFETY: the title's own arguments, forwarded (the size fitted).
    let hwnd = unsafe {
        wm::CreateWindowExW(
            ex_style, class, name, style, x, y, width, height, parent, menu, instance, param,
        )
    };
    hook(hwnd);
    hwnd
}

/// See [`CreateWindowExW`].
pub extern "system" fn CreateWindowExA(
    ex_style: u32,
    class: PCSTR,
    name: PCSTR,
    style: u32,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    parent: HWND,
    menu: HMENU,
    instance: HINSTANCE,
    param: *const c_void,
) -> HWND {
    let (x, y, width, height) = fit(parent, x, y, width, height);
    // SAFETY: the title's own arguments, forwarded (the size fitted).
    let hwnd = unsafe {
        wm::CreateWindowExA(
            ex_style, class, name, style, x, y, width, height, parent, menu, instance, param,
        )
    };
    hook(hwnd);
    hwnd
}

/// A console title sizes its window to its render target (
/// the title: 3840x2160 on a Series X), which can exceed the host's screen.
/// A top-level window larger than the work area is shrunk to fit, keeping
/// its proportions, and centred; what it shows is scaled to it (the swap
/// chain stretches). `VICTORY_WINDOW_MAX=WIDTHxHEIGHT` applies a smaller
/// limit without changing the title's render targets.
fn fit(parent: HWND, x: i32, y: i32, width: i32, height: i32) -> (i32, i32, i32, i32) {
    let mut area = RECT::default();
    // SAFETY: `area` receives the primary monitor's work area.
    let known =
        unsafe { wm::SystemParametersInfoW(wm::SPI_GETWORKAREA, 0, (&raw mut area).cast(), 0) };
    let limit = window_limit();
    let fitted = fit_with_limit(&area, width, height, limit);
    if !parent.is_null() || known == 0 || fitted == (width, height) {
        return (x, y, width, height);
    }
    tracing::info!(width, height, to = ?fitted, ?limit, "title window fitted to the screen");
    let (w, h) = fitted;
    let left = area.left + (area.right - area.left - w) / 2;
    let top = area.top + (area.bottom - area.top - h) / 2;
    (left, top, w, h)
}

fn parse_window_limit(value: &str) -> Option<(i32, i32)> {
    let (width, height) = value.trim().split_once(['x', 'X'])?;
    let (width, height) = (width.trim().parse().ok()?, height.trim().parse().ok()?);
    (width > 0 && height > 0).then_some((width, height))
}

fn window_limit() -> Option<(i32, i32)> {
    static LIMIT: std::sync::OnceLock<Option<(i32, i32)>> = std::sync::OnceLock::new();
    *LIMIT.get_or_init(|| {
        let value = std::env::var_os("VICTORY_WINDOW_MAX")?;
        let parsed = value.to_str().and_then(parse_window_limit);
        if parsed.is_none() {
            tracing::warn!(
                ?value,
                "ignoring invalid VICTORY_WINDOW_MAX; expected positive WIDTHxHEIGHT"
            );
        }
        parsed
    })
}

fn fit_with_limit(
    area: &RECT,
    width: i32,
    height: i32,
    limit: Option<(i32, i32)>,
) -> (i32, i32) {
    let Some((max_width, max_height)) = limit else {
        return fit_into(area, width, height);
    };
    let bounded = RECT {
        left: 0,
        top: 0,
        right: (area.right - area.left).min(max_width),
        bottom: (area.bottom - area.top).min(max_height),
    };
    fit_into(&bounded, width, height)
}

/// `width` x `height` scaled down to fit `area`, or unchanged if it fits
/// (or is `CW_USEDEFAULT`).
fn fit_into(area: &RECT, width: i32, height: i32) -> (i32, i32) {
    let (aw, ah) = (area.right - area.left, area.bottom - area.top);
    if width <= 0 || height <= 0 || aw <= 0 || ah <= 0 || (width <= aw && height <= ah) {
        return (width, height);
    }
    let scale = f64::min(
        f64::from(aw) / f64::from(width),
        f64::from(ah) / f64::from(height),
    );
    (
        (f64::from(width) * scale) as i32,
        (f64::from(height) * scale) as i32,
    )
}

/// Puts our procedure in front of the title's.
fn hook(hwnd: HWND) {
    if hwnd.is_null() {
        return;
    }
    // SAFETY: a window this thread just created. The title's procedure is
    // stored before ours can run.
    unsafe {
        let title = wm::GetWindowLongPtrW(hwnd, wm::GWLP_WNDPROC);
        wm::SetPropW(hwnd, TITLE_PROC, title as *mut c_void);
        wm::SetWindowLongPtrW(hwnd, wm::GWLP_WNDPROC, window_proc as *const () as isize);
        if wm::GetParent(hwnd).is_null() {
            fullscreen(hwnd);
            maximized(hwnd);
            title_bar(hwnd);
            english_input();
            capture_mouse(hwnd, true);
        }
    }
}

extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == wm::WM_SETFOCUS {
        english_input();
    }
    match message {
        wm::WM_KILLFOCUS | wm::WM_NCDESTROY => capture_mouse(hwnd, false),
        wm::WM_ACTIVATE => capture_mouse(hwnd, wparam & 0xffff != wm::WA_INACTIVE as usize),
        wm::WM_SETFOCUS | wm::WM_MOVE | wm::WM_SIZE => capture_mouse(hwnd, true),
        _ => {}
    }
    // A user close (close button, Alt+F4, window or taskbar menu); a
    // console title never sees one, nor a WM_CLOSE from it.
    if message == wm::WM_SYSCOMMAND && wparam & 0xFFF0 == wm::SC_CLOSE as usize {
        end_title("window closed", Box::new(|| {}));
        return 0;
    }
    // Alt or F10 puts a window into menu mode: the system runs a modal menu
    // loop on the thread that owns the window, which is the title's. The
    // title then stops (no frames, no input) until a key ends the loop, and
    // nothing shows it, since the window has no menu bar;
    // the title aborts itself about half a minute later. A console has no window
    // menu. The mouse still opens it from the title bar.
    if message == wm::WM_SYSCOMMAND && wparam & 0xFFF0 == wm::SC_KEYMENU as usize {
        return 0;
    }
    // Auto-hide the Windows cursor inside the game window's client area while
    // PC-style mouse-look lock (`~` / `F2`) is active, and restore it immediately
    // when unlocked (`~` / `F2` / `Esc` / `P`).
    if message == wm::WM_SETCURSOR && (lparam as u32 & 0xFFFF) == wm::HTCLIENT {
        static CURSOR_HIDDEN: AtomicBool = AtomicBool::new(false);
        if super::gameinput::cursor_locked() {
            CURSOR_HIDDEN.store(true, Ordering::Relaxed);
            // SAFETY: hides the cursor only inside our client area on the UI thread.
            unsafe { wm::SetCursor(std::ptr::null_mut()) };
            return 1;
        }
        if CURSOR_HIDDEN.swap(false, Ordering::Relaxed) {
            // SAFETY: let the title's procedure restore its cursor first; if it
            // leaves none set, fall back to the standard arrow.
            let res = unsafe {
                let title = wm::GetPropW(hwnd, TITLE_PROC);
                let title = std::mem::transmute::<*mut c_void, wm::WNDPROC>(title);
                wm::CallWindowProcW(title, hwnd, message, wparam, lparam)
            };
            // SAFETY: runs on this window's UI thread; restores the standard
            // arrow cursor if the title's window procedure left none set.
            unsafe {
                if wm::GetCursor().is_null() {
                    let arrow = wm::LoadCursorW(std::ptr::null_mut(), wm::IDC_ARROW);
                    wm::SetCursor(arrow);
                }
            }
            return res;
        }
    }
    // SAFETY: the procedure `hook` stored, called the way the system would.
    unsafe {
        let title = wm::GetPropW(hwnd, TITLE_PROC);
        if message == wm::WM_NCDESTROY {
            wm::RemovePropW(hwnd, TITLE_PROC);
        }
        let title = std::mem::transmute::<*mut c_void, wm::WNDPROC>(title);
        wm::CallWindowProcW(title, hwnd, message, wparam, lparam)
    }
}

/// Suspends the title as the console does when it ends it, runs `then`
/// (once), then ends the process. Returns at once; later calls do nothing.
pub(crate) fn end_title(why: &'static str, then: Box<dyn FnOnce() + Send>) {
    static ENDING: AtomicBool = AtomicBool::new(false);
    if ENDING.swap(true, Ordering::SeqCst) {
        return;
    }
    tracing::info!(
        constrained = CONSTRAINED.len(),
        routines = ROUTINES.len(),
        "{why}: suspending the title"
    );
    // Whoever comes first (the routines or the deadline) runs `then`; the
    // other waits for it, so the process never ends halfway through.
    let then = std::sync::Arc::new(Mutex::new(Some(then)));
    let finish = move |how: &str| {
        let mut then = then.lock().unwrap_or_else(|e| e.into_inner());
        tracing::info!("{how}; ending the title");
        if let Some(then) = then.take() {
            then();
        }
        end();
    };
    let late = finish.clone();
    // Not on the calling thread: titles hand the suspend to their window
    // thread and wait for it inside the routine.
    std::thread::spawn(move || {
        constrain_then_suspend(&CONSTRAINED, &ROUTINES);
        finish("title suspended");
    });
    std::thread::spawn(move || {
        std::thread::sleep(SUSPEND_DEADLINE);
        late("title did not finish suspending in time");
    });
}

/// Runs the constrained-change routines (constrained), then the suspend
/// routines (quiesced), as the console does when it suspends a title.
/// The title's suspend routine waits for a state that only its
/// constrained routine brings about; called alone it never returns.
fn constrain_then_suspend(constrain: &Notifications, suspend: &Notifications) {
    constrain.notify(1);
    suspend.notify(1);
}

/// Set in the environment of a relaunched `victory`: an inherited handle
/// of the process it replaces.
const RELAUNCHED_FROM: &str = "VICTORY_RELAUNCHED_FROM";

/// Starts `victory` again with `args` (after the title has suspended); the
/// new process waits until this one has ended.
pub(crate) fn relaunch(args: Vec<std::ffi::OsString>) {
    use windows_sys::Win32::Foundation::{DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE};
    let mut me: HANDLE = std::ptr::null_mut();
    // SAFETY: an inheritable duplicate of our own process handle.
    let duplicated = unsafe {
        DuplicateHandle(
            GetCurrentProcess(),
            GetCurrentProcess(),
            GetCurrentProcess(),
            &mut me,
            0,
            1,
            DUPLICATE_SAME_ACCESS,
        )
    } != 0;
    let spawned = std::env::current_exe().and_then(|exe| {
        let mut command = std::process::Command::new(exe);
        command.args(&args);
        if duplicated {
            command.env(RELAUNCHED_FROM, (me as usize).to_string());
        }
        command.spawn()
    });
    match spawned {
        Ok(child) => tracing::info!(pid = child.id(), ?args, "relaunched"),
        Err(e) => tracing::warn!(%e, "relaunch failed; the title just ends"),
    }
}

/// In a relaunched `victory`: waits (30 s at most) for the process it
/// replaces to be gone, so the two never share the title's files.
pub fn wait_for_previous() {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::Threading::WaitForSingleObject;
    let Some(handle) = std::env::var(RELAUNCHED_FROM)
        .ok()
        .and_then(|h| h.parse::<usize>().ok())
    else {
        return;
    };
    // SAFETY: removing our own variable before any other thread reads it.
    unsafe { std::env::remove_var(RELAUNCHED_FROM) };
    let handle = handle as HANDLE;
    // SAFETY: the inherited process handle the previous process gave us.
    unsafe {
        WaitForSingleObject(handle, 30_000);
        CloseHandle(handle);
    }
}

fn end() {
    // A pad left rumbling would run on until it is switched off.
    crate::modules::gameinput::stop_rumble();
    // Compiled host pipelines kept for the next run.
    #[cfg(windows)]
    victory_gpu::pipeline::save_pipeline_cache();
    // SAFETY: ends this process, as the console ends a suspended title.
    unsafe { TerminateProcess(GetCurrentProcess(), 0) };
}

pub(crate) fn module() -> HleModule {
    HleModule {
        name: "lifecycle",
        dlls: &[
            "api-ms-win-core-psm-appnotify-*",
            "ext-ms-win-rtcore-ntuser-window-*",
        ],
        exports: vec![
            hle_export!(RegisterAppStateChangeNotification),
            hle_export!(UnregisterAppStateChangeNotification),
            hle_export!(RegisterAppConstrainedChangeNotification),
            hle_export!(UnregisterAppConstrainedChangeNotification),
            hle_export!(CreateWindowExW),
            hle_export!(CreateWindowExA),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mouse_reference_handles_focus_reset_and_warp() {
        if !enabled("VICTORY_MOUSE_CAPTURE") { assert_eq!(captured_mouse_delta(), None); }
        let mut reference = None;
        assert_eq!(mouse_motion(&mut reference, (480, 390), None), (0, 0));
        assert_eq!(mouse_motion(&mut reference, (500, 400), None), (20, 10));
        reference = None; // Refocus never reports motion from another application.
        assert_eq!(mouse_motion(&mut reference, (500, 400), Some((960, 540))), (0, 0));
        assert_eq!(mouse_motion(&mut reference, (970, 535), Some((960, 540))), (10, -5));
        assert_eq!(mouse_motion(&mut reference, (960, 540), None), (0, 0));
        assert_eq!(reference, Some((960, 540))); // Failed/disabled warp uses the sample.
    }

    extern "system" fn noop(_: u8, _: *mut c_void) {}

    #[test]
    fn registrations_come_and_go() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (mut a, mut b) = (0, 0);
        assert_eq!(
            RegisterAppStateChangeNotification(Some(noop), std::ptr::null_mut(), &mut a),
            0
        );
        assert_eq!(
            RegisterAppStateChangeNotification(Some(noop), std::ptr::null_mut(), &mut b),
            0
        );
        UnregisterAppStateChangeNotification(a);
        let left: Vec<_> = ROUTINES.lock().entries.iter().map(|r| r.0).collect();
        assert_eq!(left, [b]);
        UnregisterAppStateChangeNotification(b);
    }

    #[test]
    fn constrained_registrations_come_and_go() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (mut a, mut b) = (0, 0);
        assert_eq!(
            RegisterAppConstrainedChangeNotification(Some(noop), std::ptr::null_mut(), &mut a),
            0
        );
        assert_eq!(
            RegisterAppConstrainedChangeNotification(Some(noop), std::ptr::null_mut(), &mut b),
            0
        );
        assert_eq!(
            RegisterAppConstrainedChangeNotification(None, std::ptr::null_mut(), &mut a),
            ERROR_INVALID_PARAMETER
        );
        UnregisterAppConstrainedChangeNotification(a);
        let left: Vec<_> = CONSTRAINED.lock().entries.iter().map(|r| r.0).collect();
        assert_eq!(left, [b]);
        UnregisterAppConstrainedChangeNotification(b);
    }

    /// What `recording_routine` saw: (context, flag) per call, in order.
    static CALLS: Mutex<Vec<(usize, u8)>> = Mutex::new(Vec::new());

    extern "system" fn recording_routine(flag: u8, context: *mut c_void) {
        CALLS.lock().unwrap().push((context as usize, flag));
    }

    #[test]
    fn constrained_routines_run_before_suspend_routines() {
        let constrain = Notifications::new();
        let suspend = Notifications::new();
        let mut id = 0;
        for ctx in [10usize, 11] {
            assert_eq!(
                constrain.register(Some(recording_routine), ctx as *mut c_void, &mut id),
                0
            );
        }
        for ctx in [20usize, 21] {
            assert_eq!(
                suspend.register(Some(recording_routine), ctx as *mut c_void, &mut id),
                0
            );
        }
        constrain_then_suspend(&constrain, &suspend);
        assert_eq!(*CALLS.lock().unwrap(), [(10, 1), (11, 1), (20, 1), (21, 1)]);
    }

    static TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn unregister_waits_for_in_flight_lifecycle_callbacks() {
        use std::sync::mpsc;

        struct Context {
            entered: mpsc::Sender<()>,
            release: Mutex<mpsc::Receiver<()>>,
            destroyed: AtomicBool,
            saw_destroyed: AtomicBool,
        }

        extern "system" fn slow_routine(_: u8, ctx: *mut c_void) {
            // SAFETY: points to `Context` kept alive until the test joins both threads.
            let ctx = unsafe { &*ctx.cast::<Context>() };
            let _ = ctx.entered.send(());
            let _ = ctx.release.lock().unwrap().recv();
            if ctx.destroyed.load(Ordering::Acquire) {
                ctx.saw_destroyed.store(true, Ordering::Release);
            }
        }

        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        for is_constrained in [false, true] {
            let (entered_tx, entered_rx) = mpsc::channel();
            let (release_tx, release_rx) = mpsc::channel();
            let ctx = std::sync::Arc::new(Context {
                entered: entered_tx,
                release: Mutex::new(release_rx),
                destroyed: AtomicBool::new(false),
                saw_destroyed: AtomicBool::new(false),
            });
            let mut reg = 0usize;
            let raw = std::sync::Arc::as_ptr(&ctx) as *mut c_void;
            let rc = if is_constrained {
                RegisterAppConstrainedChangeNotification(Some(slow_routine), raw, &mut reg)
            } else {
                RegisterAppStateChangeNotification(Some(slow_routine), raw, &mut reg)
            };
            assert_eq!(rc, 0);

            let dispatch = std::thread::spawn(|| {
                constrain_then_suspend(&CONSTRAINED, &ROUTINES);
            });

            entered_rx
                .recv_timeout(Duration::from_secs(5))
                .expect("callback entered");

            let (unreg_tx, unreg_rx) = mpsc::channel();
            let ctx_unreg = ctx.clone();
            let unreg = std::thread::spawn(move || {
                if is_constrained {
                    UnregisterAppConstrainedChangeNotification(reg);
                } else {
                    UnregisterAppStateChangeNotification(reg);
                }
                ctx_unreg.destroyed.store(true, Ordering::Release);
                let _ = unreg_tx.send(());
            });

            let returned_early = unreg_rx.recv_timeout(Duration::from_millis(50)).is_ok();
            let _ = release_tx.send(());
            if !returned_early {
                unreg_rx
                    .recv_timeout(Duration::from_secs(5))
                    .expect("unregister completed after callback returned");
            }
            dispatch.join().unwrap();
            unreg.join().unwrap();
            assert!(
                !returned_early && !ctx.saw_destroyed.load(Ordering::Acquire),
                "unregister returned while callback was still running (constrained={is_constrained}, returned_early={returned_early}, saw_destroyed={})",
                ctx.saw_destroyed.load(Ordering::Acquire),
            );
        }
    }

    #[test]
    fn unregister_skips_unstarted_sibling_and_suspend_callbacks() {
        struct UnregOther {
            called: AtomicBool,
            targets: [(bool, AtomicUsize); 2],
        }
        struct Flag(AtomicBool);

        extern "system" fn unreg_siblings(_: u8, ctx: *mut c_void) {
            // SAFETY: points to `UnregOther` live for the duration of the test.
            let ctx = unsafe { &*ctx.cast::<UnregOther>() };
            ctx.called.store(true, Ordering::SeqCst);
            for (is_constrained, target) in &ctx.targets {
                let id = target.load(Ordering::Acquire);
                if id != 0 {
                    if *is_constrained {
                        UnregisterAppConstrainedChangeNotification(id);
                    } else {
                        UnregisterAppStateChangeNotification(id);
                    }
                }
            }
        }
        extern "system" fn mark_called(_: u8, ctx: *mut c_void) {
            // SAFETY: points to `Flag` live for the duration of the test.
            let flag = unsafe { &*ctx.cast::<Flag>() };
            flag.0.store(true, Ordering::SeqCst);
        }

        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let c1_ctx = UnregOther {
            called: AtomicBool::new(false),
            targets: [(true, AtomicUsize::new(0)), (false, AtomicUsize::new(0))],
        };
        let c2_ctx = Flag(AtomicBool::new(false));
        let s1_ctx = Flag(AtomicBool::new(false));
        let s2_ctx = UnregOther {
            called: AtomicBool::new(false),
            targets: [(false, AtomicUsize::new(0)), (false, AtomicUsize::new(0))],
        };
        let s3_ctx = Flag(AtomicBool::new(false));

        let (mut c1, mut c2, mut s1, mut s2, mut s3) = (0, 0, 0, 0, 0);
        assert_eq!(
            RegisterAppConstrainedChangeNotification(
                Some(unreg_siblings),
                (&raw const c1_ctx) as *mut c_void,
                &mut c1
            ),
            0
        );
        assert_eq!(
            RegisterAppConstrainedChangeNotification(
                Some(mark_called),
                (&raw const c2_ctx) as *mut c_void,
                &mut c2
            ),
            0
        );
        assert_eq!(
            RegisterAppStateChangeNotification(
                Some(mark_called),
                (&raw const s1_ctx) as *mut c_void,
                &mut s1
            ),
            0
        );
        assert_eq!(
            RegisterAppStateChangeNotification(
                Some(unreg_siblings),
                (&raw const s2_ctx) as *mut c_void,
                &mut s2
            ),
            0
        );
        assert_eq!(
            RegisterAppStateChangeNotification(
                Some(mark_called),
                (&raw const s3_ctx) as *mut c_void,
                &mut s3
            ),
            0
        );
        c1_ctx.targets[0].1.store(c2, Ordering::Release);
        c1_ctx.targets[1].1.store(s1, Ordering::Release);
        s2_ctx.targets[0].1.store(s3, Ordering::Release);

        constrain_then_suspend(&CONSTRAINED, &ROUTINES);

        UnregisterAppConstrainedChangeNotification(c1);
        UnregisterAppConstrainedChangeNotification(c2);
        UnregisterAppStateChangeNotification(s1);
        UnregisterAppStateChangeNotification(s2);
        UnregisterAppStateChangeNotification(s3);

        assert!(c1_ctx.called.load(Ordering::SeqCst));
        assert!(s2_ctx.called.load(Ordering::SeqCst));
        assert!(
            !c2_ctx.0.load(Ordering::SeqCst),
            "unregistered sibling constrained callback must not run"
        );
        assert!(
            !s1_ctx.0.load(Ordering::SeqCst),
            "suspend callback unregistered during constrained phase must not run"
        );
        assert!(
            !s3_ctx.0.load(Ordering::SeqCst),
            "unregistered sibling suspend callback must not run"
        );
    }

    #[test]
    fn self_unregister_does_not_deadlock_while_other_thread_waits_and_unrelated_returns() {
        use std::sync::mpsc;

        struct Context {
            is_constrained: bool,
            reg: AtomicUsize,
            self_unregistered: mpsc::Sender<()>,
            release: Mutex<mpsc::Receiver<()>>,
            destroyed: AtomicBool,
            saw_destroyed: AtomicBool,
        }

        extern "system" fn self_unreg_routine(_: u8, ctx: *mut c_void) {
            // SAFETY: points to `Context` kept alive until all threads join.
            let ctx = unsafe { &*ctx.cast::<Context>() };
            let reg = ctx.reg.load(Ordering::Acquire);
            if ctx.is_constrained {
                UnregisterAppConstrainedChangeNotification(reg);
            } else {
                UnregisterAppStateChangeNotification(reg);
            }
            let _ = ctx.self_unregistered.send(());
            let _ = ctx.release.lock().unwrap().recv();
            if ctx.destroyed.load(Ordering::Acquire) {
                ctx.saw_destroyed.store(true, Ordering::Release);
            }
        }

        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        for is_constrained in [false, true] {
            let (self_tx, self_rx) = mpsc::channel();
            let (release_tx, release_rx) = mpsc::channel();
            let ctx = std::sync::Arc::new(Context {
                is_constrained,
                reg: AtomicUsize::new(0),
                self_unregistered: self_tx,
                release: Mutex::new(release_rx),
                destroyed: AtomicBool::new(false),
                saw_destroyed: AtomicBool::new(false),
            });
            let mut reg = 0usize;
            let raw = std::sync::Arc::as_ptr(&ctx) as *mut c_void;
            let rc = if is_constrained {
                RegisterAppConstrainedChangeNotification(Some(self_unreg_routine), raw, &mut reg)
            } else {
                RegisterAppStateChangeNotification(Some(self_unreg_routine), raw, &mut reg)
            };
            assert_eq!(rc, 0);
            ctx.reg.store(reg, Ordering::Release);

            let dispatch = std::thread::spawn(|| {
                constrain_then_suspend(&CONSTRAINED, &ROUTINES);
            });

            self_rx
                .recv_timeout(Duration::from_secs(5))
                .expect("callback self-unregistered without deadlocking");

            // Unregistering zero or an unrelated registration must not block
            // behind this in-flight callback.
            UnregisterAppStateChangeNotification(0);
            UnregisterAppConstrainedChangeNotification(0);
            UnregisterAppStateChangeNotification(usize::MAX);
            UnregisterAppConstrainedChangeNotification(usize::MAX);

            // Another thread unregistering the same registration must still wait
            // until the dispatch thread finishes running the callback.
            let (other_tx, other_rx) = mpsc::channel();
            let ctx_other = ctx.clone();
            let other = std::thread::spawn(move || {
                if is_constrained {
                    UnregisterAppConstrainedChangeNotification(reg);
                } else {
                    UnregisterAppStateChangeNotification(reg);
                }
                ctx_other.destroyed.store(true, Ordering::Release);
                let _ = other_tx.send(());
            });

            let returned_early = other_rx.recv_timeout(Duration::from_millis(50)).is_ok();
            let _ = release_tx.send(());
            if !returned_early {
                other_rx
                    .recv_timeout(Duration::from_secs(5))
                    .expect("other thread's unregister finished after callback returned");
            }
            dispatch.join().unwrap();
            other.join().unwrap();
            assert!(
                !returned_early && !ctx.saw_destroyed.load(Ordering::Acquire),
                "other thread's unregister returned while self-unregistered callback was still running (constrained={is_constrained})",
            );
        }
    }

    #[test]
    fn oversized_windows_shrink_to_the_screen() {
        let area = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        assert_eq!(fit_into(&area, 3840, 2160), (1848, 1040));
        assert_eq!(fit_into(&area, 1280, 720), (1280, 720));
        assert_eq!(
            fit_into(&area, wm::CW_USEDEFAULT, 0),
            (wm::CW_USEDEFAULT, 0)
        );
    }

    #[test]
    fn configured_window_limit_fits_4k_into_1080p() {
        let area = RECT {
            left: 100,
            top: 50,
            right: 2660,
            bottom: 1490,
        };
        assert_eq!(fit_with_limit(&area, 3840, 2160, Some((1920, 1080))), (1920, 1080));
        assert_eq!(fit_with_limit(&area, 640, 480, Some((1920, 1080))), (640, 480));
        assert_eq!(fit_with_limit(&area, 3840, 2160, None), (2560, 1440));
    }

    #[test]
    fn configured_window_limit_still_respects_the_work_area() {
        let area = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        assert_eq!(fit_with_limit(&area, 3840, 2160, Some((2560, 1440))), (1848, 1040));
        assert_eq!(
            fit_with_limit(&area, wm::CW_USEDEFAULT, 0, Some((1920, 1080))),
            (wm::CW_USEDEFAULT, 0)
        );
    }

    #[test]
    fn configured_window_limit_preserves_non_widescreen_proportions() {
        let area = RECT {
            left: 0,
            top: 0,
            right: 2560,
            bottom: 1440,
        };
        assert_eq!(fit_with_limit(&area, 1600, 1200, Some((1920, 1080))), (1440, 1080));
    }

    #[test]
    fn window_limit_requires_two_positive_dimensions() {
        assert_eq!(parse_window_limit("1920x1080"), Some((1920, 1080)));
        assert_eq!(parse_window_limit(" 1920 X 1080 "), Some((1920, 1080)));
        for bad in [
            "",
            "1920",
            "0x1080",
            "1920x0",
            "-1x1080",
            "1920x-1",
            "1920x1080x2",
            "2147483648x1080",
        ] {
            assert_eq!(parse_window_limit(bad), None, "{bad}");
        }
    }

    #[test]
    fn hooked_windows_still_reach_the_title_procedure() {
        let null = std::ptr::null_mut();
        let hwnd = CreateWindowExW(
            0,
            w!("STATIC"),
            w!("before"),
            0,
            0,
            0,
            10,
            10,
            null,
            null,
            null,
            std::ptr::null(),
        );
        assert!(!hwnd.is_null());
        let mut text = [0u16; 16];
        // SAFETY: our window; the buffer holds 16 characters.
        unsafe {
            assert_eq!(wm::GetWindowLongW(hwnd, wm::GWL_STYLE) as u32 & wm::WS_POPUP != 0, enabled("VICTORY_FULLSCREEN"));
            wm::SetWindowTextW(hwnd, w!("after"));
            let n = wm::GetWindowTextW(hwnd, text.as_mut_ptr(), 16);
            assert_eq!(String::from_utf16_lossy(&text[..n as usize]), "after");
            assert!(!wm::GetPropW(hwnd, TITLE_PROC).is_null());
            wm::DestroyWindow(hwnd);
        }
    }

    thread_local! {
        /// The system commands `recording` received, low four bits cleared.
        static COMMANDS: std::cell::RefCell<Vec<usize>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    /// Stands in for a title's procedure: notes system commands and acts
    /// on none of them (no menu loop, no minimising).
    extern "system" fn recording(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if message == wm::WM_SYSCOMMAND {
            COMMANDS.with(|c| c.borrow_mut().push(wparam & 0xFFF0));
            return 0;
        }
        // SAFETY: the system's default procedure, called as the system would.
        unsafe { wm::DefWindowProcW(hwnd, message, wparam, lparam) }
    }

    #[test]
    fn the_keyboard_menu_never_reaches_the_title() {
        let null = std::ptr::null_mut();
        let hwnd = CreateWindowExW(
            0,
            w!("STATIC"),
            w!("menu"),
            0,
            0,
            0,
            10,
            10,
            null,
            null,
            null,
            std::ptr::null(),
        );
        assert!(!hwnd.is_null());
        // SAFETY: our window, owned by this thread, so each message is
        // handled before SendMessageW returns. `recording` stands in for the
        // title's procedure and the original is put back before the window
        // is destroyed.
        unsafe {
            let title = wm::GetPropW(hwnd, TITLE_PROC);
            wm::SetPropW(hwnd, TITLE_PROC, recording as *const () as *mut c_void);
            let command = |c: u32, key: u8| {
                wm::SendMessageW(hwnd, wm::WM_SYSCOMMAND, c as usize, LPARAM::from(key))
            };
            command(wm::SC_KEYMENU, 0); // Alt or F10
            command(wm::SC_KEYMENU, b' '); // Alt+Space
            command(wm::SC_KEYMENU | 1, 0); // the low bits are the system's
            command(wm::SC_MINIMIZE, 0);
            wm::SetPropW(hwnd, TITLE_PROC, title);
            wm::DestroyWindow(hwnd);
        }
        let seen = COMMANDS.with(|c| c.borrow().clone());
        assert_eq!(seen, [wm::SC_MINIMIZE as usize]);
    }
}
