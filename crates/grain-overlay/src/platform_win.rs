//! Ultra-low-RAM Windows Slint platform backed by `SoftwareRenderer` +
//! Win32 `UpdateLayeredWindow`.
//!
//! Why this exists:
//! - Slint's `winit` + `softbuffer` backend calls GDI `BitBlt(..., SRCCOPY)` on
//!   Windows, which strips per-pixel alpha and renders opaque black corners.
//! - Slint's `winit` + `femtovg` backend loads the GPU OpenGL driver into the
//!   process (~30–50 MB Private Working Set).
//! - Presenting Slint's pure-Rust `SoftwareRenderer` premultiplied BGRA pixels
//!   directly through `UpdateLayeredWindow` (`ULW_ALPHA | AC_SRC_ALPHA`) gives
//!   pixel-perfect transparency, native click-through on alpha=0 pixels,
//!   non-activating topmost behavior, and ~2–3 MB total RAM.

#![cfg(windows)]

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::ptr;
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use slint::platform::software_renderer::{
    PremultipliedRgbaColor, RepaintBufferType, SoftwareRenderer, TargetPixel,
};
use slint::platform::{
    EventLoopProxy, Platform, PlatformError, PointerEventButton, WindowAdapter, WindowEvent,
};
use slint::{LogicalPosition, PhysicalPosition, PhysicalSize, Window, WindowPosition, WindowSize};

use windows_sys::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject,
    AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS,
    HBITMAP, HDC, HGDIOBJ,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, LoadCursorW,
    MsgWaitForMultipleObjects, PeekMessageW, PostMessageW, PostQuitMessage, RegisterClassW,
    SetCursor, SetWindowPos, ShowWindow, TranslateMessage, UpdateLayeredWindow,
    CS_HREDRAW, CS_VREDRAW, HWND_TOPMOST, IDC_ARROW, MA_NOACTIVATE, MSG, PM_REMOVE, QS_ALLINPUT,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_HIDE, SW_SHOWNOACTIVATE, ULW_ALPHA, WM_APP,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_QUIT, WM_SETCURSOR, WM_TIMER,
    WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

const WM_SLINT_WAKE: u32 = WM_APP + 1;
const WM_MOUSELEAVE_MSG: u32 = 0x02A3;
const INFINITE_MS: u32 = 0xFFFF_FFFF;

/// Premultiplied BGRA pixel matching Win32 32-bit top-down DIB + `AC_SRC_ALPHA`.
#[repr(transparent)]
#[derive(Copy, Clone, Default)]
struct BgraPixel(u32);

impl From<BgraPixel> for PremultipliedRgbaColor {
    #[inline]
    fn from(p: BgraPixel) -> Self {
        let v = p.0;
        PremultipliedRgbaColor {
            alpha: (v >> 24) as u8,
            red: (v >> 16) as u8,
            green: (v >> 8) as u8,
            blue: v as u8,
        }
    }
}

impl From<PremultipliedRgbaColor> for BgraPixel {
    #[inline]
    fn from(c: PremultipliedRgbaColor) -> Self {
        Self(
            ((c.alpha as u32) << 24)
                | ((c.red as u32) << 16)
                | ((c.green as u32) << 8)
                | (c.blue as u32),
        )
    }
}

impl TargetPixel for BgraPixel {
    #[inline]
    fn blend(&mut self, color: PremultipliedRgbaColor) {
        let mut x = PremultipliedRgbaColor::from(*self);
        x.blend(color);
        *self = x.into();
    }

    #[inline]
    fn from_rgb(r: u8, g: u8, b: u8) -> Self {
        Self(0xff00_0000 | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32))
    }

    #[inline]
    fn background() -> Self {
        Self(0)
    }
}

struct DibSurface {
    mem_dc: HDC,
    bitmap: HBITMAP,
    old_obj: HGDIOBJ,
    bits: *mut BgraPixel,
    width: u32,
    height: u32,
}

impl DibSurface {
    fn new(width: u32, height: u32) -> Option<Self> {
        let w = width.max(1);
        let h = height.max(1);
        unsafe {
            let screen_dc = GetDC(ptr::null_mut());
            let mem_dc = CreateCompatibleDC(screen_dc);
            ReleaseDC(ptr::null_mut(), screen_dc);
            if mem_dc.is_null() {
                return None;
            }
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w as i32,
                    // Negative height = top-down DIB matching Slint's row order.
                    biHeight: -(h as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    biSizeImage: 0,
                    biXPelsPerMeter: 0,
                    biYPelsPerMeter: 0,
                    biClrUsed: 0,
                    biClrImportant: 0,
                },
                bmiColors: [std::mem::zeroed()],
            };
            let mut bits_ptr: *mut core::ffi::c_void = ptr::null_mut();
            let bitmap = CreateDIBSection(
                mem_dc,
                &bmi,
                DIB_RGB_COLORS,
                &mut bits_ptr,
                ptr::null_mut(),
                0,
            );
            if bitmap.is_null() || bits_ptr.is_null() {
                DeleteDC(mem_dc);
                return None;
            }
            let old_obj = SelectObject(mem_dc, bitmap as HGDIOBJ);
            Some(Self {
                mem_dc,
                bitmap,
                old_obj,
                bits: bits_ptr as *mut BgraPixel,
                width: w,
                height: h,
            })
        }
    }

    fn pixels_mut(&mut self) -> &mut [BgraPixel] {
        unsafe { std::slice::from_raw_parts_mut(self.bits, (self.width * self.height) as usize) }
    }
}

impl Drop for DibSurface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.mem_dc, self.old_obj);
            DeleteObject(self.bitmap as HGDIOBJ);
            DeleteDC(self.mem_dc);
        }
    }
}

struct SharedQueue {
    tasks: Mutex<VecDeque<Box<dyn FnOnce() + Send>>>,
    hwnd: AtomicIsize,
    quit: AtomicBool,
}

impl SharedQueue {
    fn wake(&self) {
        let h = self.hwnd.load(Ordering::Acquire);
        if h != 0 {
            unsafe {
                PostMessageW(h as HWND, WM_SLINT_WAKE, 0, 0);
            }
        }
    }
}

struct WinEventLoopProxy {
    queue: Arc<SharedQueue>,
}

impl EventLoopProxy for WinEventLoopProxy {
    fn quit_event_loop(&self) -> Result<(), slint::EventLoopError> {
        self.queue.quit.store(true, Ordering::Release);
        self.queue.wake();
        Ok(())
    }

    fn invoke_from_event_loop(
        &self,
        event: Box<dyn FnOnce() + Send>,
    ) -> Result<(), slint::EventLoopError> {
        self.queue
            .tasks
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push_back(event);
        self.queue.wake();
        Ok(())
    }
}

struct LayeredWindowAdapter {
    window: Window,
    renderer: SoftwareRenderer,
    needs_redraw: Cell<bool>,
    size: Cell<PhysicalSize>,
    hwnd: HWND,
    pos: Cell<PhysicalPosition>,
    visible: Cell<bool>,
    scale_factor: Cell<f32>,
    /// Internal supersampling multiplier (2 on 100%-150% DPI screens for crisp
    /// Chromium-grade anti-aliased rounded borders, circles, and icons).
    ssaa: Cell<u32>,
    tracking_mouse: Cell<bool>,
    surface: RefCell<Option<DibSurface>>,
    ssaa_buf: RefCell<Vec<BgraPixel>>,
    /// The renderer reuses last frame's pixels and repaints only dirty rects;
    /// set whenever those pixels are gone (new buffer, resize, rescale) so the
    /// next frame repaints everything once.
    full_repaint: Cell<bool>,
    /// Window position last handed to UpdateLayeredWindow; a frame with no
    /// dirty pixels still presents when a pending move rides on it.
    presented_pos: Cell<Option<PhysicalPosition>>,
}

thread_local! {
    static ACTIVE_ADAPTER: RefCell<Option<Rc<LayeredWindowAdapter>>> = const { RefCell::new(None) };
}

fn ssaa_for_scale(scale: f32) -> u32 {
    if scale < 1.75 {
        2
    } else {
        1
    }
}

/// Box-filter the 2x2 premultiplied BGRA supersampled buffer down into the 1x
/// output DIB, for the output rect `x0..x1` x `y0..y1` only (partial repaint).
fn downsample_2x(
    src: &[BgraPixel],
    src_w: usize,
    dst: &mut [BgraPixel],
    dst_w: usize,
    (x0, y0, x1, y1): (usize, usize, usize, usize),
) {
    for y in y0..y1 {
        let r0 = (y * 2) * src_w;
        let r1 = r0 + src_w;
        let out_row = y * dst_w;
        for x in x0..x1 {
            let sx = x * 2;
            let p00 = src[r0 + sx].0;
            let p10 = src[r0 + sx + 1].0;
            let p01 = src[r1 + sx].0;
            let p11 = src[r1 + sx + 1].0;
            if (p00 | p10 | p01 | p11) == 0 {
                dst[out_row + x] = BgraPixel(0);
                continue;
            }
            let a = (((p00 >> 24) + (p10 >> 24) + (p01 >> 24) + (p11 >> 24) + 2) >> 2) & 0xff;
            let r = ((((p00 >> 16) & 0xff)
                + ((p10 >> 16) & 0xff)
                + ((p01 >> 16) & 0xff)
                + ((p11 >> 16) & 0xff)
                + 2)
                >> 2)
                & 0xff;
            let g = ((((p00 >> 8) & 0xff)
                + ((p10 >> 8) & 0xff)
                + ((p01 >> 8) & 0xff)
                + ((p11 >> 8) & 0xff)
                + 2)
                >> 2)
                & 0xff;
            let b = (((p00 & 0xff) + (p10 & 0xff) + (p01 & 0xff) + (p11 & 0xff) + 2) >> 2) & 0xff;
            dst[out_row + x] = BgraPixel((a << 24) | (r << 16) | (g << 8) | b);
        }
    }
}

impl LayeredWindowAdapter {
    fn new(hwnd: HWND) -> Rc<Self> {
        let adapter = Rc::new_cyclic(|w: &Weak<Self>| Self {
            window: Window::new(w.clone()),
            renderer: SoftwareRenderer::new_with_repaint_buffer_type(
                RepaintBufferType::ReusedBuffer,
            ),
            needs_redraw: Cell::new(true),
            size: Cell::new(PhysicalSize::new(266, 50)),
            hwnd,
            pos: Cell::new(PhysicalPosition::new(0, 0)),
            visible: Cell::new(false),
            scale_factor: Cell::new(1.0),
            ssaa: Cell::new(2),
            tracking_mouse: Cell::new(false),
            surface: RefCell::new(None),
            ssaa_buf: RefCell::new(Vec::new()),
            full_repaint: Cell::new(true),
            presented_pos: Cell::new(None),
        });
        adapter.sync_slint_geometry();
        adapter
    }

    fn effective_scale(&self) -> f32 {
        self.scale_factor.get() * self.ssaa.get() as f32
    }

    fn sync_slint_geometry(&self) {
        let eff = self.effective_scale();
        let logical = WindowSize::Physical(self.size.get()).to_logical(self.scale_factor.get());
        self.window
            .dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: eff });
        self.window
            .dispatch_event(WindowEvent::Resized { size: logical });
    }

    fn set_scale_factor(&self, scale: f32) {
        let s = scale.clamp(0.5, 4.0);
        let next_ssaa = ssaa_for_scale(s);
        if (self.scale_factor.get() - s).abs() > 0.001 || self.ssaa.get() != next_ssaa {
            self.scale_factor.set(s);
            self.ssaa.set(next_ssaa);
            if next_ssaa == 1 {
                let mut ss = self.ssaa_buf.borrow_mut();
                ss.clear();
                ss.shrink_to_fit();
            }
            self.sync_slint_geometry();
            self.needs_redraw.set(true);
            self.full_repaint.set(true);
        }
    }

    fn redraw_if_needed(&self, force: bool) {
        if !self.visible.get() {
            return;
        }
        let size = self.size.get();
        if size.width == 0 || size.height == 0 {
            return;
        }
        let mut surface_slot = self.surface.borrow_mut();
        let resized = surface_slot
            .as_ref()
            .is_none_or(|s| s.width != size.width || s.height != size.height);
        if resized {
            *surface_slot = DibSurface::new(size.width, size.height);
            self.needs_redraw.set(true);
            self.full_repaint.set(true);
        }
        let Some(surface) = surface_slot.as_mut() else {
            return;
        };

        let should_draw =
            force || self.needs_redraw.replace(false) || self.window.has_active_animations();
        if !should_draw {
            return;
        }

        let (w, h) = (surface.width, surface.height);
        let pixels = surface.pixels_mut();
        let ssaa = self.ssaa.get() as usize;

        // Partial repaint: the buffers keep last frame's pixels and Slint
        // repaints (clearing to the transparent window background first) only
        // what changed, e.g. the waveform bars while recording. When those
        // pixels are gone, render one full frame.
        let mut ss = self.ssaa_buf.borrow_mut();
        if ssaa == 2 {
            let needed = (w as usize * 2) * (h as usize * 2);
            if ss.len() != needed {
                ss.clear();
                ss.resize(needed, BgraPixel(0));
                self.full_repaint.set(true);
            }
        }
        let full = self.full_repaint.replace(false);
        if full {
            self.renderer.set_repaint_buffer_type(RepaintBufferType::NewBuffer);
        }
        let region = if ssaa == 2 {
            self.renderer.render(&mut ss, w as usize * 2)
        } else {
            self.renderer.render(pixels, w as usize)
        };
        if full {
            self.renderer.set_repaint_buffer_type(RepaintBufferType::ReusedBuffer);
        }

        let mut dirty = false;
        for (origin, rect) in region.iter() {
            if rect.width == 0 || rect.height == 0 {
                continue;
            }
            dirty = true;
            if ssaa == 2 {
                // Supersampled rect -> the 1x pixels it touches; a 2x2 block
                // straddling the edge reads kept (still valid) neighbours.
                let x0 = (origin.x.max(0) as usize) / 2;
                let y0 = (origin.y.max(0) as usize) / 2;
                let x1 = ((origin.x.max(0) as usize + rect.width as usize).div_ceil(2))
                    .min(w as usize);
                let y1 = ((origin.y.max(0) as usize + rect.height as usize).div_ceil(2))
                    .min(h as usize);
                downsample_2x(&ss, w as usize * 2, pixels, w as usize, (x0, y0, x1, y1));
            }
        }
        drop(ss);

        let pos = self.pos.get();
        // Nothing changed on screen (an animation that moved no pixel): skip
        // the present unless a window move is waiting to ride on it.
        if !full && !dirty && self.presented_pos.get() == Some(pos) {
            return;
        }
        self.presented_pos.set(Some(pos));
        let dst_pt = POINT { x: pos.x, y: pos.y };
        let src_pt = POINT { x: 0, y: 0 };
        let win_size = SIZE {
            cx: w as i32,
            cy: h as i32,
        };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        unsafe {
            let screen_dc = GetDC(ptr::null_mut());
            UpdateLayeredWindow(
                self.hwnd,
                screen_dc,
                &dst_pt,
                &win_size,
                surface.mem_dc,
                &src_pt,
                0 as COLORREF,
                &blend,
                ULW_ALPHA,
            );
            ReleaseDC(ptr::null_mut(), screen_dc);
        }
    }

    fn pointer_pos(&self, lparam: LPARAM) -> LogicalPosition {
        let px = (lparam & 0xffff) as i16 as f32;
        let py = ((lparam >> 16) & 0xffff) as i16 as f32;
        let scale = self.scale_factor.get().max(0.5);
        LogicalPosition::new(px / scale, py / scale)
    }
}

impl WindowAdapter for LayeredWindowAdapter {
    fn window(&self) -> &slint::Window {
        &self.window
    }

    fn renderer(&self) -> &dyn slint::platform::Renderer {
        &self.renderer
    }

    fn size(&self) -> PhysicalSize {
        let s = self.size.get();
        let m = self.ssaa.get();
        PhysicalSize::new(s.width * m, s.height * m)
    }

    fn set_size(&self, size: WindowSize) {
        let sf = self.scale_factor.get();
        let phys = size.to_physical(sf);
        if self.size.get() == phys {
            return;
        }
        self.size.set(phys);
        self.sync_slint_geometry();
        self.needs_redraw.set(true);
    }

    fn position(&self) -> Option<PhysicalPosition> {
        Some(self.pos.get())
    }

    fn set_position(&self, position: WindowPosition) {
        let sf = self.scale_factor.get();
        let phys = position.to_physical(sf);
        if self.pos.get() == phys {
            return;
        }
        self.pos.set(phys);
        // If a resize/redraw is already pending this frame, let UpdateLayeredWindow
        // apply the new position + size + pixels atomically (no 1-frame jump).
        if self.visible.get() && !self.needs_redraw.get() {
            unsafe {
                SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    phys.x,
                    phys.y,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
            self.presented_pos.set(Some(phys));
        }
    }

    fn set_visible(&self, visible: bool) -> Result<(), PlatformError> {
        self.visible.set(visible);
        if visible {
            // Ensure the attached Slint component has the exact current scale &
            // logical size before painting the first frame.
            self.sync_slint_geometry();
            // Paint the first frame BEFORE revealing the layered window so
            // there is zero blank flash on show.
            self.redraw_if_needed(true);
            unsafe {
                ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        } else {
            unsafe {
                ShowWindow(self.hwnd, SW_HIDE);
            }
            // Release pixel buffers while hidden to minimize idle RAM.
            *self.surface.borrow_mut() = None;
            self.ssaa_buf.borrow_mut().clear();
            self.ssaa_buf.borrow_mut().shrink_to_fit();
            self.full_repaint.set(true);
            self.presented_pos.set(None);
            self.tracking_mouse.set(false);
        }
        Ok(())
    }

    fn request_redraw(&self) {
        self.needs_redraw.set(true);
    }

    fn update_window_properties(&self, properties: slint::platform::WindowProperties<'_>) {
        let _ = properties;
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
        WM_SETCURSOR => {
            SetCursor(LoadCursorW(ptr::null_mut(), IDC_ARROW));
            return 1;
        }
        WM_MOUSEMOVE => {
            ACTIVE_ADAPTER.with(|slot| {
                if let Some(adapter) = slot.borrow().as_ref() {
                    if !adapter.tracking_mouse.replace(true) {
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: hwnd,
                            dwHoverTime: 0,
                        };
                        TrackMouseEvent(&mut tme);
                    }
                    let pos = adapter.pointer_pos(lparam);
                    adapter
                        .window
                        .dispatch_event(WindowEvent::PointerMoved { position: pos });
                }
            });
            return 0;
        }
        WM_MOUSELEAVE_MSG => {
            ACTIVE_ADAPTER.with(|slot| {
                if let Some(adapter) = slot.borrow().as_ref() {
                    adapter.tracking_mouse.set(false);
                    adapter
                        .window
                        .dispatch_event(WindowEvent::PointerExited);
                }
            });
            return 0;
        }
        WM_LBUTTONDOWN => {
            ACTIVE_ADAPTER.with(|slot| {
                if let Some(adapter) = slot.borrow().as_ref() {
                    let pos = adapter.pointer_pos(lparam);
                    adapter
                        .window
                        .dispatch_event(WindowEvent::PointerPressed {
                            position: pos,
                            button: PointerEventButton::Left,
                        });
                }
            });
            return 0;
        }
        WM_LBUTTONUP => {
            ACTIVE_ADAPTER.with(|slot| {
                if let Some(adapter) = slot.borrow().as_ref() {
                    let pos = adapter.pointer_pos(lparam);
                    adapter
                        .window
                        .dispatch_event(WindowEvent::PointerReleased {
                            position: pos,
                            button: PointerEventButton::Left,
                        });
                }
            });
            return 0;
        }
        WM_SLINT_WAKE | WM_TIMER => return 0,
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

fn create_layered_hwnd() -> Result<HWND, PlatformError> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let hinstance: HINSTANCE = GetModuleHandleW(ptr::null());
        let class_name: Vec<u16> = "GrainSlintOverlayWnd\0".encode_utf16().collect();
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: ptr::null_mut(),
            hCursor: LoadCursorW(ptr::null_mut(), IDC_ARROW),
            hbrBackground: ptr::null_mut(),
            lpszMenuName: ptr::null(),
            lpszClassName: class_name.as_ptr(),
        };
        RegisterClassW(&wc);

        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class_name.as_ptr(),
            ptr::null(),
            WS_POPUP,
            0,
            0,
            266,
            50,
            ptr::null_mut(),
            ptr::null_mut(),
            hinstance,
            ptr::null(),
        );
        if hwnd.is_null() {
            return Err("CreateWindowExW failed for Grain Slint overlay".into());
        }
        Ok(hwnd)
    }
}

pub struct WinLayeredPlatform {
    start: Instant,
    queue: Arc<SharedQueue>,
}

impl WinLayeredPlatform {
    pub fn install() -> Result<(), PlatformError> {
        let platform = Self {
            start: Instant::now(),
            queue: Arc::new(SharedQueue {
                tasks: Mutex::new(VecDeque::new()),
                hwnd: AtomicIsize::new(0),
                quit: AtomicBool::new(false),
            }),
        };
        slint::platform::set_platform(Box::new(platform))
            .map_err(|e| PlatformError::from(format!("set_platform failed: {e}")))
    }
}

/// Update the active layered window's logical scale factor (monitor DPI * text scale).
pub fn set_window_scale(scale: f32) {
    ACTIVE_ADAPTER.with(|slot| {
        if let Some(adapter) = slot.borrow().as_ref() {
            adapter.set_scale_factor(scale);
        }
    });
}

impl Platform for WinLayeredPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        let hwnd = create_layered_hwnd()?;
        self.queue.hwnd.store(hwnd as isize, Ordering::Release);
        let adapter = LayeredWindowAdapter::new(hwnd);
        ACTIVE_ADAPTER.with(|slot| *slot.borrow_mut() = Some(adapter.clone()));
        Ok(adapter)
    }

    fn duration_since_start(&self) -> Duration {
        self.start.elapsed()
    }

    fn new_event_loop_proxy(&self) -> Option<Box<dyn EventLoopProxy>> {
        Some(Box::new(WinEventLoopProxy {
            queue: self.queue.clone(),
        }))
    }

    fn run_event_loop(&self) -> Result<(), PlatformError> {
        loop {
            // 1. Bring Slint's animation clock up to now BEFORE running host work.
            //    An animation starts at the clock's last tick; after an idle sleep
            //    that tick is stale, so a host-driven change (Escape's notch close)
            //    would begin "in the past" and finish on the next frame (a pop).
            slint::platform::update_timers_and_animations();

            // Drain cross-thread closures posted via invoke_from_event_loop.
            loop {
                let task = self
                    .queue
                    .tasks
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .pop_front();
                match task {
                    Some(f) => f(),
                    None => break,
                }
            }

            if self.queue.quit.load(Ordering::Acquire) {
                break;
            }

            // 2. Advance Slint timers & animations.
            slint::platform::update_timers_and_animations();

            // 3. Render & present to the layered window if anything changed.
            ACTIVE_ADAPTER.with(|slot| {
                if let Some(adapter) = slot.borrow().as_ref() {
                    adapter.redraw_if_needed(false);
                }
            });

            if self.queue.quit.load(Ordering::Acquire) {
                break;
            }

            // 4. Process any queued Win32 messages immediately without blocking.
            let mut msg: MSG = unsafe { std::mem::zeroed() };
            let mut got_quit = false;
            unsafe {
                while PeekMessageW(&mut msg, ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                    if msg.message == WM_QUIT {
                        got_quit = true;
                        break;
                    }
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            if got_quit || self.queue.quit.load(Ordering::Acquire) {
                break;
            }

            // If a message handler queued work or triggered a redraw, loop right away.
            if !self
                .queue
                .tasks
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_empty()
            {
                continue;
            }

            // 5. Sleep efficiently with 0% CPU until either the next Slint animation
            //    frame/timer or a Win32/IPC wakeup message arrives.
            //    `duration_until_next_timer_update()` does NOT include active
            //    property animations. Using 8ms (half of Windows' 15.6ms timer tick)
            //    guarantees waking on the very next system tick (~64fps) instead of
            //    overshooting into alternating 32fps/64fps jitter.
            let animating = ACTIVE_ADAPTER.with(|slot| {
                slot.borrow()
                    .as_ref()
                    .is_some_and(|a| a.visible.get() && a.window.has_active_animations())
            });
            let timer_wait = slint::platform::duration_until_next_timer_update()
                .map(|d| d.as_millis().clamp(1, u32::MAX as u128) as u32);
            let timeout_ms = match (animating, timer_wait) {
                (true, Some(ms)) => ms.min(8),
                (true, None) => 8,
                (false, Some(ms)) => ms,
                (false, None) => INFINITE_MS,
            };

            unsafe {
                MsgWaitForMultipleObjects(0, ptr::null(), 0, timeout_ms, QS_ALLINPUT);
            }
        }

        ACTIVE_ADAPTER.with(|slot| {
            if let Some(adapter) = slot.borrow_mut().take() {
                unsafe {
                    DestroyWindow(adapter.hwnd);
                    PostQuitMessage(0);
                }
            }
        });
        Ok(())
    }
}
