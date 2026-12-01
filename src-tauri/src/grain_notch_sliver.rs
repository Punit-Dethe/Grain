//! [GRAIN] The resting Agent notch: a thin sliver fused to the top-centre of the
//! primary monitor, always on screen while the Agent is enabled.
//!
//! No WebView: it is a layered Win32 popup painted from a few kilobytes of
//! premultiplied pixels, created on the main thread so tao's message loop
//! drives it. It costs nothing at idle (no timer, no hook, no polling). While
//! the pointer rests on it a thin light bar grows from the centre out; when it
//! is full (or on a click) the Agent notch opens from this same spot. The WebView
//! is pre-created when the hover starts and destroyed again if it is abandoned.
//!
//! With `agent_notch_autohide` the sliver is drawn out of sight above the top
//! edge (its hover target stays) and slides down when the pointer arrives, the
//! fill starting once it is down; it slides back up when the pointer leaves.
//! A running request keeps it down so its working line shows.
//!
//! Windows only for now; elsewhere every call is a no-op.

use tauri::AppHandle;

/// Create or destroy the sliver to match `agent_enabled`.
pub fn sync(app: &AppHandle) {
    #[cfg(windows)]
    imp::sync(app);
    #[cfg(not(windows))]
    let _ = app;
}

/// [GRAIN] A chat request runs in the background: the sliver's line animates
/// an orange-to-yellow gradient until it ends.
pub fn set_working(app: &AppHandle, working: bool) {
    #[cfg(windows)]
    imp::set_working(app, working);
    #[cfg(not(windows))]
    let _ = (app, working);
}

/// [GRAIN] Talk-back is reading a reply aloud: the sliver's line sweeps blue
/// (over any working line) until the voice ends.
pub fn set_speaking(app: &AppHandle, speaking: bool) {
    #[cfg(windows)]
    imp::set_speaking(app, speaking);
    #[cfg(not(windows))]
    let _ = (app, speaking);
}

/// Hide the sliver while the notch itself is on screen; show it again after.
pub fn set_hidden(app: &AppHandle, hidden: bool) {
    #[cfg(windows)]
    imp::set_hidden(app, hidden);
    #[cfg(not(windows))]
    let _ = (app, hidden);
}

#[cfg(windows)]
mod imp {
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    use tauri::AppHandle;
    use windows::core::w;
    use windows::Win32::Foundation::{
        COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM,
    };
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC,
        SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
        BLENDFUNCTION, DIB_RGB_COLORS, HGDIOBJ,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
    };
    use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, KillTimer, LoadCursorW, RegisterClassW,
        SetTimer, SetWindowPos, ShowWindow, UpdateLayeredWindow, EVENT_SYSTEM_FOREGROUND,
        HWND_TOPMOST, IDC_HAND, MA_NOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER,
        SWP_NOSIZE, SW_HIDE, SW_SHOWNOACTIVATE, ULW_ALPHA, WINEVENT_OUTOFCONTEXT,
        WINEVENT_SKIPOWNPROCESS, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_LBUTTONDOWN, WM_MOUSEACTIVATE,
        WM_MOUSEMOVE, WM_SETTINGCHANGE, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
        WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    };

    /// The sliver, in CSS px. It never changes size: the bar fills inside it.
    /// `.agent-notch.is-entering` in agent.css starts the WebView shell at
    /// this size and colour so the hand-off is seamless.
    const REST: (f64, f64) = (120.0, 6.0);
    /// The hover target: the window, hit-testable but invisible around the
    /// shape so the pointer need not land on the few visible pixels.
    const HIT: (f64, f64) = (180.0, 12.0);
    /// How long the pointer must rest before the notch opens.
    const FILL: Duration = Duration::from_millis(500);
    /// Auto-hide: the sliver slides down from above the screen edge (and back
    /// up) in this long; the fill starts once it is down.
    const SLIDE: Duration = Duration::from_millis(180);
    const TIMER_ID: usize = 1;
    /// Animates the working line (~30 fps) only while a request runs.
    const WORK_TIMER_ID: usize = 2;
    /// One sweep of the working gradient; `agent-notch-work` in agent.css.
    const WORK_PERIOD: f64 = 1.4;
    /// `WM_MOUSELEAVE` (winuser.h); its binding lives in the unused Controls feature.
    const WM_MOUSELEAVE: u32 = 0x02A3;
    const CLASS: windows::core::PCWSTR = w!("GrainAgentNotchSliver");

    /// `--notch-sliver` in agent.css.
    const BASE: [f64; 3] = [3.0, 3.0, 5.0];
    const TRACK: [f64; 3] = [30.0, 30.0, 35.0];
    const BAR: [f64; 3] = [206.0, 206.0, 214.0];
    /// Share of each half of the hover fill that fades out at its end: the
    /// outer fifths of the whole bar, as the mask on `.agent-notch-fill`.
    const TAPER: f64 = 0.4;
    /// The working gradient, cycled: orange, amber, yellow.
    const WORK: [[f64; 3]; 3] = [
        [255.0, 122.0, 24.0],
        [255.0, 179.0, 71.0],
        [255.0, 214.0, 102.0],
    ];

    /// The speaking gradient, cycled: the same sweep in blue.
    const SPEAK: [[f64; 3]; 3] = [
        [47.0, 123.0, 255.0],
        [79.0, 168.0, 255.0],
        [127.0, 211.0, 255.0],
    ];

    static WORKING: AtomicBool = AtomicBool::new(false);
    static SPEAKING: AtomicBool = AtomicBool::new(false);

    /// The animated line shows: a request runs or the voice talks.
    fn animated() -> bool {
        WORKING.load(Ordering::SeqCst) || SPEAKING.load(Ordering::SeqCst)
    }
    /// `agent_notch_autohide`: invisible until hovered (or working).
    static AUTOHIDE: AtomicBool = AtomicBool::new(false);

    /// How far the sliver is down: 0 tucked above the screen edge, 1 resting.
    #[derive(Clone, Copy)]
    struct Slide {
        from: f64,
        to: f64,
        at: Instant,
    }

    impl Slide {
        fn rest(at: f64) -> Self {
            Self {
                from: at,
                to: at,
                at: Instant::now(),
            }
        }

        fn value(&self) -> f64 {
            let t = (self.at.elapsed().as_secs_f64() / SLIDE.as_secs_f64()).min(1.0);
            let eased = 1.0 - (1.0 - t).powi(3);
            self.from + (self.to - self.from) * eased
        }

        fn settled(&self) -> bool {
            self.from == self.to || self.at.elapsed() >= SLIDE
        }

        /// Head for `to` from wherever it is now.
        fn toward(&mut self, to: f64) {
            if self.to != to {
                *self = Self {
                    from: self.value(),
                    to,
                    at: Instant::now(),
                };
            }
        }
    }

    struct Sliver {
        hwnd: HWND,
        app: AppHandle,
        hover_since: Option<Instant>,
        /// The open fired for this hover; leaving must not cancel the pre-warm.
        fired: bool,
        hidden: bool,
        /// Cached on the main loop: the window procedure never calls Tauri.
        geometry: Option<Geometry>,
        /// Phase origin of the working gradient.
        epoch: Instant,
        /// Auto-hide position; ignored (fully down) otherwise.
        slide: Slide,
        /// Foreground-change hook that keeps the sliver above other apps.
        z_hook: HWINEVENTHOOK,
    }

    impl Sliver {
        /// How far down it is drawn: always fully unless auto-hiding, and a
        /// running request keeps it down so its line stays visible.
        fn shown(&self) -> f64 {
            if !AUTOHIDE.load(Ordering::SeqCst) || animated() {
                1.0
            } else {
                self.slide.value()
            }
        }

        /// The hover fill waits for an auto-hidden sliver to slide down.
        fn fill_delay(&self) -> Duration {
            if AUTOHIDE.load(Ordering::SeqCst) && !animated() {
                SLIDE
            } else {
                Duration::ZERO
            }
        }

        /// Fill progress of the current hover, if any.
        fn progress(&self) -> Option<f64> {
            let since = self.hover_since?;
            let elapsed = since.elapsed().saturating_sub(self.fill_delay());
            Some((elapsed.as_secs_f64() / FILL.as_secs_f64()).min(1.0))
        }
    }

    /// Slide an auto-hidden sliver back up, ticking the animation timer.
    /// Main thread only.
    fn tuck_away() {
        let Some(hwnd) = SLIVER.with(|cell| {
            let mut slot = cell.try_borrow_mut().ok()?;
            let sliver = slot.as_mut()?;
            if sliver.hover_since.is_some() {
                return None;
            }
            sliver.slide = Slide {
                from: 1.0,
                to: 0.0,
                at: Instant::now(),
            };
            Some(sliver.hwnd)
        }) else {
            return;
        };
        unsafe {
            SetTimer(Some(hwnd), TIMER_ID, 15, None);
        }
    }

    #[derive(Clone, Copy)]
    struct Geometry {
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        zoom: f64,
    }

    fn measure(app: &AppHandle) -> Option<Geometry> {
        let monitor = app.primary_monitor().ok().flatten()?;
        let zoom = monitor.scale_factor() * crate::agent::windows_notch_text_scale();
        let area = monitor.work_area();
        let width = (HIT.0 * zoom).round().max(1.0) as i32;
        let height = (HIT.1 * zoom).round().max(1.0) as i32;
        Some(Geometry {
            x: area.position.x + (area.size.width as i32 - width) / 2,
            y: area.position.y,
            width,
            height,
            zoom,
        })
    }

    /// Re-measure the monitor and repaint. Main loop only (calls Tauri).
    fn reposition() {
        let Some(app) = SLIVER.with(|cell| Some(cell.try_borrow().ok()?.as_ref()?.app.clone()))
        else {
            return;
        };
        let geometry = measure(&app);
        SLIVER.with(|cell| {
            if let Some(sliver) = cell.borrow_mut().as_mut() {
                sliver.geometry = geometry;
            }
        });
        repaint();
    }

    /// Run `work` on the main loop, outside this window's message dispatch:
    /// Tauri window work from inside a raw window procedure can deadlock.
    fn post(app: &AppHandle, work: fn(&AppHandle)) {
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || work(&handle));
    }

    thread_local! {
        // Only ever touched on the main thread, which also pumps its messages.
        static SLIVER: RefCell<Option<Sliver>> = const { RefCell::new(None) };
    }

    static REGISTERED: AtomicBool = AtomicBool::new(false);

    pub fn sync(app: &AppHandle) {
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            let settings = crate::settings::get_settings(&handle);
            let enabled = settings.agent_enabled;
            let autohide = settings.agent_notch_autohide;
            let changed = AUTOHIDE.swap(autohide, Ordering::SeqCst) != autohide;
            let exists = SLIVER.with(|cell| cell.borrow().is_some());
            if enabled && !exists {
                create(&handle);
            } else if !enabled && exists {
                destroy();
            } else if changed && exists {
                // Turned on: slide up out of sight. Off: simply rest down.
                SLIVER.with(|cell| {
                    if let Some(sliver) = cell.borrow_mut().as_mut() {
                        sliver.slide = Slide::rest(1.0);
                    }
                });
                if autohide {
                    tuck_away();
                }
                repaint();
            }
        });
    }

    pub fn set_hidden(app: &AppHandle, hidden: bool) {
        let _ = app.run_on_main_thread(move || {
            let Some(hwnd) = SLIVER.with(|cell| {
                let mut slot = cell.try_borrow_mut().ok()?;
                let sliver = slot.as_mut()?;
                if sliver.hidden == hidden {
                    return None;
                }
                sliver.hidden = hidden;
                sliver.hover_since = None;
                sliver.fired = false;
                // When autohide is enabled and no background run/speech is active,
                // keep the restored sliver tucked away so closing a notch never
                // flashes a stray sliver before hiding.
                let autohide_idle = AUTOHIDE.load(Ordering::SeqCst) && !animated();
                sliver.slide = Slide::rest(if hidden || autohide_idle { 0.0 } else { 1.0 });
                Some(sliver.hwnd)
            }) else {
                return;
            };
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER_ID);
                if hidden {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                } else {
                    reposition();
                    let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                    pin_on_top(hwnd);
                }
            }
            sync_work_timer();
        });
    }

    pub fn set_working(app: &AppHandle, working: bool) {
        if WORKING.swap(working, Ordering::SeqCst) != working {
            animate_changed(app);
        }
    }

    pub fn set_speaking(app: &AppHandle, speaking: bool) {
        if SPEAKING.swap(speaking, Ordering::SeqCst) != speaking {
            animate_changed(app);
        }
    }

    fn animate_changed(app: &AppHandle) {
        let _ = app.run_on_main_thread(|| {
            // Auto-hiding, the finished line slides away with it.
            if !animated() && AUTOHIDE.load(Ordering::SeqCst) {
                tuck_away();
            }
            sync_work_timer();
            repaint();
        });
    }

    /// The working line ticks only while a request runs and the sliver shows.
    fn sync_work_timer() {
        let Some((hwnd, hidden)) = SLIVER.with(|cell| {
            let slot = cell.try_borrow().ok()?;
            let sliver = slot.as_ref()?;
            Some((sliver.hwnd, sliver.hidden))
        }) else {
            return;
        };
        unsafe {
            if animated() && !hidden {
                SetTimer(Some(hwnd), WORK_TIMER_ID, 33, None);
            } else {
                let _ = KillTimer(Some(hwnd), WORK_TIMER_ID);
            }
        }
    }

    fn create(app: &AppHandle) {
        unsafe {
            let Ok(module) = GetModuleHandleW(None) else {
                return;
            };
            let instance = HINSTANCE(module.0);
            if !REGISTERED.swap(true, Ordering::SeqCst) {
                let class = WNDCLASSW {
                    lpfnWndProc: Some(wndproc),
                    hInstance: instance,
                    hCursor: LoadCursorW(None, IDC_HAND).unwrap_or_default(),
                    lpszClassName: CLASS,
                    ..Default::default()
                };
                if RegisterClassW(&class) == 0 {
                    REGISTERED.store(false, Ordering::SeqCst);
                    log::warn!("[GRAIN] notch sliver: class registration failed");
                    return;
                }
            }
            let hwnd = match CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                CLASS,
                w!("Grain Agent"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(instance),
                None,
            ) {
                Ok(hwnd) => hwnd,
                Err(error) => {
                    log::warn!("[GRAIN] notch sliver: window creation failed: {error}");
                    return;
                }
            };
            // The notch may already be on screen (an Agent summoned before the
            // sliver existed); it shows the sliver again when it closes.
            let hidden = tauri::Manager::get_webview_window(app, crate::agent::PANEL_LABEL)
                .is_some_and(|window| window.is_visible().unwrap_or(false));
            // Out-of-context, so it is delivered on this (main) thread's pump.
            let z_hook = SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                None,
                Some(on_foreground),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            );
            SLIVER.with(|cell| {
                *cell.borrow_mut() = Some(Sliver {
                    hwnd,
                    app: app.clone(),
                    hover_since: None,
                    fired: false,
                    hidden,
                    geometry: measure(app),
                    epoch: Instant::now(),
                    slide: Slide::rest(0.0),
                    z_hook,
                });
            });
            repaint();
            if !hidden {
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                pin_on_top(hwnd);
            }
        }
        sync_work_timer();
    }

    /// Put the sliver back at the top of the always-on-top band. Windows can
    /// drop a topmost window under ordinary ones (Show Desktop, a shell
    /// refresh) while it keeps its WS_EX_TOPMOST bit, leaving it hidden
    /// behind every app.
    fn pin_on_top(hwnd: HWND) {
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            );
        }
    }

    /// Another app came to the front: re-pin the visible sliver above it.
    /// Fires only on app switches, so it costs nothing while idle.
    unsafe extern "system" fn on_foreground(
        _hook: HWINEVENTHOOK,
        _event: u32,
        _hwnd: HWND,
        _id_object: i32,
        _id_child: i32,
        _thread: u32,
        _time: u32,
    ) {
        let visible = SLIVER.with(|cell| {
            let slot = cell.try_borrow().ok()?;
            let sliver = slot.as_ref()?;
            (!sliver.hidden).then_some(sliver.hwnd)
        });
        if let Some(hwnd) = visible {
            pin_on_top(hwnd);
        }
    }

    fn destroy() {
        let Some(sliver) = SLIVER.with(|cell| cell.borrow_mut().take()) else {
            return;
        };
        unsafe {
            if !sliver.z_hook.is_invalid() {
                let _ = UnhookWinEvent(sliver.z_hook);
            }
            let _ = KillTimer(Some(sliver.hwnd), TIMER_ID);
            let _ = KillTimer(Some(sliver.hwnd), WORK_TIMER_ID);
            let _ = DestroyWindow(sliver.hwnd);
        }
    }

    struct Frame {
        hwnd: HWND,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        pixels: Vec<u32>,
    }

    /// Build the current frame without holding the cell across Win32 calls.
    fn frame() -> Option<Frame> {
        SLIVER.with(|cell| {
            let slot = cell.try_borrow().ok()?;
            let sliver = slot.as_ref()?;
            let Geometry {
                x,
                y,
                width,
                height,
                zoom,
            } = sliver.geometry?;
            let progress = sliver.progress();
            let shown = sliver.shown();
            Some(Frame {
                hwnd: sliver.hwnd,
                x,
                y,
                width,
                height,
                pixels: render(
                    width,
                    height,
                    zoom,
                    shown,
                    progress,
                    animated()
                        .then(|| (sliver.epoch.elapsed().as_secs_f64() / WORK_PERIOD).fract()),
                    if SPEAKING.load(Ordering::SeqCst) {
                        &SPEAK
                    } else {
                        &WORK
                    },
                ),
            })
        })
    }

    fn repaint() {
        if let Some(frame) = frame() {
            unsafe { present(&frame) };
        }
    }

    /// Fraction of the pixel span `[p - 0.5, p + 0.5]` inside `[lo, hi]`.
    fn span(p: f64, lo: f64, hi: f64) -> f64 {
        ((p + 0.5).min(hi) - (p - 0.5).max(lo)).clamp(0.0, 1.0)
    }

    /// The cycled gradient `stops` at `t` in [0, 1).
    fn work_color(stops: &[[f64; 3]; 3], t: f64) -> [f64; 3] {
        let scaled = t * stops.len() as f64;
        let index = (scaled.floor() as usize) % stops.len();
        let next = (index + 1) % stops.len();
        let f = scaled.fract();
        // Smoothstep between stops: no visible seams in the sweep.
        let f = f * f * (3.0 - 2.0 * f);
        let mut color = [0.0; 3];
        for i in 0..3 {
            color[i] = stops[index][i] + (stops[next][i] - stops[index][i]) * f;
        }
        color
    }

    /// Premultiplied BGRA pixels: the shape flush with the top edge, bottom
    /// corners rounded and anti-aliased, the working line (while a request
    /// runs, `work` is its phase) and the hover fill bar. Everything else is
    /// alpha 1/255: invisible, but it still takes the hover. `shown` slides the
    /// whole shape up past the top edge (0 is out of sight).
    fn render(
        width: i32,
        height: i32,
        zoom: f64,
        shown: f64,
        progress: Option<f64>,
        work: Option<f64>,
        stops: &[[f64; 3]; 3],
    ) -> Vec<u32> {
        let (sw, sh) = (REST.0 * zoom, REST.1 * zoom);
        let lift = (1.0 - shown.clamp(0.0, 1.0)) * sh;
        // Fully rounded bottom corners: the radius is the whole height.
        let radius = sh;
        let half = sw / 2.0;
        let cx = width as f64 / 2.0;
        let pad = 9.0 * zoom;
        let (bar_top, bar_bottom) = (1.75 * zoom, 4.0 * zoom);
        // The hover fill is thinner than the working line, centred on it
        // (`.agent-notch-fill` in agent.css).
        let (fill_top, fill_bottom) = (2.125 * zoom, 3.625 * zoom);
        let (bar_left, bar_right) = (cx - half + pad, cx + half - pad);
        let mut pixels = Vec::with_capacity((width * height) as usize);
        for y in 0..height {
            // In shape space: the shape is drawn `lift` px higher.
            let py = y as f64 + 0.5 + lift;
            for x in 0..width {
                let px = x as f64 + 0.5;
                let dx = (px - cx).abs();
                let distance = if py <= sh - radius {
                    dx - half
                } else {
                    let qx = dx - (half - radius);
                    let qy = py - (sh - radius);
                    if qx <= 0.0 {
                        py - sh
                    } else {
                        (qx * qx + qy * qy).sqrt() - radius
                    }
                };
                let coverage = (0.5 - distance).clamp(0.0, 1.0);
                if coverage <= 0.0 {
                    pixels.push(1 << 24);
                    continue;
                }
                let mut color = BASE;
                if let Some(phase) = work {
                    let line = span(py, bar_top, bar_bottom) * span(px, bar_left, bar_right);
                    if line > 0.0 {
                        let along = (px - bar_left) / (bar_right - bar_left);
                        let hue = work_color(stops, (along - phase).rem_euclid(1.0));
                        for i in 0..3 {
                            color[i] += (hue[i] - color[i]) * line;
                        }
                    }
                }
                if let Some(progress) = progress {
                    let row = span(py, fill_top, fill_bottom);
                    if row > 0.0 {
                        let eased = 1.0 - (1.0 - progress).powi(2);
                        // The fill grows from the centre out to both ends.
                        let reach = (bar_right - bar_left) / 2.0 * eased;
                        // Over the working line the hover fill alone shows.
                        let track = if work.is_some() {
                            0.0
                        } else {
                            row * span(px, bar_left, bar_right)
                        };
                        // Tapered ends: the fill fades out over the outer
                        // TAPER of each half, scaling with it as it grows.
                        let taper =
                            ((reach - (px - cx).abs()) / (reach * TAPER).max(1e-6)).clamp(0.0, 1.0);
                        let fill = row * span(px, cx - reach, cx + reach) * taper;
                        for i in 0..3 {
                            color[i] += (TRACK[i] - color[i]) * track;
                            color[i] += (BAR[i] - color[i]) * fill;
                        }
                    }
                }
                let alpha = (coverage * 255.0).round().max(1.0);
                let channel = |c: f64| ((c * coverage).round() as u32).min(alpha as u32);
                pixels.push(
                    ((alpha as u32) << 24)
                        | (channel(color[0]) << 16)
                        | (channel(color[1]) << 8)
                        | channel(color[2]),
                );
            }
        }
        pixels
    }

    unsafe fn present(frame: &Frame) {
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: frame.width,
                biHeight: -frame.height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        if let Ok(bitmap) =
            CreateDIBSection(Some(memory), &info, DIB_RGB_COLORS, &mut bits, None, 0)
        {
            if !bits.is_null() {
                std::ptr::copy_nonoverlapping(
                    frame.pixels.as_ptr(),
                    bits.cast::<u32>(),
                    frame.pixels.len(),
                );
                let previous = SelectObject(memory, HGDIOBJ(bitmap.0));
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };
                let _ = UpdateLayeredWindow(
                    frame.hwnd,
                    Some(screen),
                    Some(&POINT {
                        x: frame.x,
                        y: frame.y,
                    }),
                    Some(&SIZE {
                        cx: frame.width,
                        cy: frame.height,
                    }),
                    Some(memory),
                    Some(&POINT { x: 0, y: 0 }),
                    COLORREF(0),
                    Some(&blend),
                    ULW_ALPHA,
                );
                SelectObject(memory, previous);
            }
            let _ = DeleteObject(HGDIOBJ(bitmap.0));
        }
        let _ = DeleteDC(memory);
        ReleaseDC(None, screen);
    }

    /// Start a hover: track the leave, tick the fill, pre-warm the notch.
    fn hover(hwnd: HWND) {
        let Some(app) = SLIVER.with(|cell| {
            let mut slot = cell.try_borrow_mut().ok()?;
            let sliver = slot.as_mut()?;
            if sliver.hidden || sliver.hover_since.is_some() {
                return None;
            }
            sliver.hover_since = Some(Instant::now());
            sliver.fired = false;
            sliver.slide.toward(1.0);
            Some(sliver.app.clone())
        }) else {
            return;
        };
        unsafe {
            let mut track = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            let _ = TrackMouseEvent(&mut track);
            SetTimer(Some(hwnd), TIMER_ID, 15, None);
        }
        repaint();
        post(&app, crate::agent::prewarm_open);
    }

    fn leave(hwnd: HWND) {
        let Some((app, fired)) = SLIVER.with(|cell| {
            let mut slot = cell.try_borrow_mut().ok()?;
            let sliver = slot.as_mut()?;
            sliver.hover_since.take()?;
            sliver.slide.toward(0.0);
            Some((sliver.app.clone(), std::mem::take(&mut sliver.fired)))
        }) else {
            return;
        };
        // Auto-hiding, the timer keeps ticking until it has slid away.
        if !AUTOHIDE.load(Ordering::SeqCst) {
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER_ID);
            }
        }
        repaint();
        if !fired {
            post(&app, crate::agent::cancel_prewarm);
        }
    }

    /// Open the notch once per hover: the bar filled, or the sliver was clicked.
    fn fire(hwnd: HWND, require_full: bool) {
        let Some(app) = SLIVER.with(|cell| {
            let mut slot = cell.try_borrow_mut().ok()?;
            let sliver = slot.as_mut()?;
            if sliver.hidden || sliver.fired {
                return None;
            }
            if require_full && sliver.progress().is_none_or(|progress| progress < 1.0) {
                return None;
            }
            sliver.fired = true;
            Some(sliver.app.clone())
        }) else {
            return;
        };
        unsafe {
            let _ = KillTimer(Some(hwnd), TIMER_ID);
        }
        post(&app, crate::agent::open_notch);
    }

    unsafe extern "system" fn wndproc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_MOUSEMOVE => {
                hover(hwnd);
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                leave(hwnd);
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == TIMER_ID => {
                repaint();
                // Not hovering: only an auto-hide slide is left to animate.
                let idle = SLIVER.with(|cell| {
                    cell.try_borrow().ok().and_then(|slot| {
                        slot.as_ref()
                            .map(|s| s.hover_since.is_none() && s.slide.settled())
                    })
                });
                if idle == Some(true) {
                    let _ = KillTimer(Some(hwnd), TIMER_ID);
                } else {
                    fire(hwnd, true);
                }
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == WORK_TIMER_ID => {
                // While hovering, the hover timer already repaints.
                let hovering = SLIVER.with(|cell| {
                    cell.try_borrow()
                        .ok()
                        .and_then(|slot| slot.as_ref().map(|s| s.hover_since.is_some()))
                        .unwrap_or(false)
                });
                if !hovering {
                    repaint();
                }
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                fire(hwnd, false);
                LRESULT(0)
            }
            WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE => {
                let app = SLIVER.with(|cell| Some(cell.try_borrow().ok()?.as_ref()?.app.clone()));
                if let Some(app) = app {
                    post(&app, |_| reposition());
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}
