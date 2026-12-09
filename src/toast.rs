//! Zero-focus, click-through, DPI-aware native Win32 bottom-right toast pill.
//!
//! Runs directly on the main UI thread message loop (zero extra threads, zero WebView, ~0 KB idle).

#[cfg(target_os = "windows")]
mod platform {
    use std::ptr::{null, null_mut};
    use std::sync::{Mutex, OnceLock};

    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{
        BeginPaint, CreateFontW, CreatePen, CreateRoundRectRgn, CreateSolidBrush, DeleteObject,
        DrawTextW, Ellipse, EndPaint, GetDC, GetDeviceCaps, InvalidateRect, ReleaseDC, RoundRect,
        SelectObject, SetBkMode, SetTextColor, SetWindowRgn, CLEARTYPE_QUALITY, DEFAULT_CHARSET,
        DEFAULT_PITCH, DT_CALCRECT, DT_LEFT, DT_SINGLELINE, DT_VCENTER, FF_SWISS, LOGPIXELSY,
        OUT_DEFAULT_PRECIS, PAINTSTRUCT, PS_SOLID, TRANSPARENT,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, KillTimer, RegisterClassExW,
        SetLayeredWindowAttributes, SetTimer, SetWindowPos, ShowWindow, SystemParametersInfoW,
        HWND_TOPMOST, LWA_ALPHA, SPI_GETWORKAREA, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE,
        WM_ERASEBKGND, WM_PAINT, WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
        WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
    };

    use crate::clipboard::is_system_light_taskbar;

    const TIMER_HIDE_ID: usize = 1;
    const DEFAULT_DURATION_MS: u32 = 1800;

    static TOAST_TEXT: OnceLock<Mutex<String>> = OnceLock::new();

    #[inline]
    const fn rgb(r: u8, g: u8, b: u8) -> u32 {
        (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
    }

    fn wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn system_dpi() -> i32 {
        unsafe {
            let hdc = GetDC(null_mut());
            if hdc.is_null() {
                return 96;
            }
            let dpi = GetDeviceCaps(hdc, LOGPIXELSY as i32);
            ReleaseDC(null_mut(), hdc);
            if dpi > 0 {
                dpi
            } else {
                96
            }
        }
    }

    #[inline]
    fn scale_px(px_at_96: i32, dpi: i32) -> i32 {
        (px_at_96 * dpi + 48) / 96
    }

    unsafe fn create_ui_font(dpi: i32) -> *mut std::ffi::c_void {
        let face = wide_null(crate::i18n::current_lang().ui_font_face());
        let height = -scale_px(14, dpi);
        CreateFontW(
            height,
            0,
            0,
            0,
            500, // FW_MEDIUM
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            OUT_DEFAULT_PRECIS as u32,
            0,
            CLEARTYPE_QUALITY as u32,
            (DEFAULT_PITCH | FF_SWISS) as u32,
            face.as_ptr(),
        )
    }

    unsafe extern "system" fn toast_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_ERASEBKGND => 1,
            WM_TIMER => {
                if wparam == TIMER_HIDE_ID {
                    KillTimer(hwnd, TIMER_HIDE_ID);
                    ShowWindow(hwnd, SW_HIDE);
                }
                0
            }
            WM_PAINT => {
                let mut ps: PAINTSTRUCT = std::mem::zeroed();
                let hdc = BeginPaint(hwnd, &mut ps);
                if !hdc.is_null() {
                    let dpi = system_dpi();
                    let light = is_system_light_taskbar();
                    let (bg_col, border_col, dot_col, text_col) = if light {
                        (
                            rgb(250, 251, 253),
                            rgb(210, 215, 224),
                            rgb(16, 163, 110),
                            rgb(24, 26, 32),
                        )
                    } else {
                        (
                            rgb(30, 32, 38),
                            rgb(62, 68, 80),
                            rgb(16, 185, 129),
                            rgb(243, 244, 246),
                        )
                    };

                    let w = ps.rcPaint.right - ps.rcPaint.left;
                    let h = ps.rcPaint.bottom - ps.rcPaint.top;
                    let radius = scale_px(16, dpi);

                    let brush = CreateSolidBrush(bg_col);
                    let pen = CreatePen(PS_SOLID, 1, border_col);
                    let old_brush = SelectObject(hdc, brush);
                    let old_pen = SelectObject(hdc, pen);
                    RoundRect(hdc, 0, 0, w, h, radius, radius);
                    SelectObject(hdc, old_pen);
                    SelectObject(hdc, old_brush);
                    DeleteObject(pen);
                    DeleteObject(brush);

                    // Accent status dot on the left
                    let dot_d = scale_px(8, dpi);
                    let dot_x = scale_px(14, dpi);
                    let dot_y = (h - dot_d) / 2;
                    let dot_brush = CreateSolidBrush(dot_col);
                    let dot_pen = CreatePen(PS_SOLID, 1, dot_col);
                    let ob = SelectObject(hdc, dot_brush);
                    let op = SelectObject(hdc, dot_pen);
                    Ellipse(hdc, dot_x, dot_y, dot_x + dot_d, dot_y + dot_d);
                    SelectObject(hdc, op);
                    SelectObject(hdc, ob);
                    DeleteObject(dot_pen);
                    DeleteObject(dot_brush);

                    // Crisp ClearType label
                    let text = TOAST_TEXT
                        .get()
                        .and_then(|m| m.lock().ok().map(|s| s.clone()))
                        .unwrap_or_default();
                    let wtext: Vec<u16> = text.encode_utf16().collect();
                    let font = create_ui_font(dpi);
                    let old_font = SelectObject(hdc, font);
                    SetBkMode(hdc, TRANSPARENT as i32);
                    SetTextColor(hdc, text_col);

                    let mut text_rc = RECT {
                        left: dot_x + dot_d + scale_px(10, dpi),
                        top: 0,
                        right: w - scale_px(14, dpi),
                        bottom: h,
                    };
                    DrawTextW(
                        hdc,
                        wtext.as_ptr(),
                        wtext.len() as i32,
                        &mut text_rc,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
                    );

                    SelectObject(hdc, old_font);
                    DeleteObject(font);
                }
                EndPaint(hwnd, &ps);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    pub struct ToastWindow {
        hwnd: HWND,
    }

    impl ToastWindow {
        pub fn new() -> Self {
            Self { hwnd: null_mut() }
        }

        fn ensure_created(&mut self) -> bool {
            if !self.hwnd.is_null() {
                return true;
            }
            unsafe {
                let hinstance = GetModuleHandleW(null());
                let class_name = wide_null("UIPrivacyRedactToastWindow");
                let wc = WNDCLASSEXW {
                    cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                    style: 0,
                    lpfnWndProc: Some(toast_wnd_proc),
                    cbClsExtra: 0,
                    cbWndExtra: 0,
                    hInstance: hinstance,
                    hIcon: null_mut(),
                    hCursor: null_mut(),
                    hbrBackground: null_mut(),
                    lpszMenuName: null(),
                    lpszClassName: class_name.as_ptr(),
                    hIconSm: null_mut(),
                };
                RegisterClassExW(&wc);

                let hwnd = CreateWindowExW(
                    WS_EX_TOPMOST
                        | WS_EX_TOOLWINDOW
                        | WS_EX_NOACTIVATE
                        | WS_EX_TRANSPARENT
                        | WS_EX_LAYERED,
                    class_name.as_ptr(),
                    class_name.as_ptr(),
                    WS_POPUP,
                    0,
                    0,
                    1,
                    1,
                    null_mut(),
                    null_mut(),
                    hinstance,
                    null(),
                );
                if hwnd.is_null() {
                    return false;
                }
                SetLayeredWindowAttributes(hwnd, 0, 238, LWA_ALPHA);
                self.hwnd = hwnd;
                true
            }
        }

        pub fn show(&mut self, text: &str) {
            if text.trim().is_empty() || !self.ensure_created() {
                return;
            }
            let slot = TOAST_TEXT.get_or_init(|| Mutex::new(String::new()));
            if let Ok(mut guard) = slot.lock() {
                *guard = text.to_string();
            }

            unsafe {
                let dpi = system_dpi();
                let hdc = GetDC(self.hwnd);
                let mut text_w = scale_px(160, dpi);
                if !hdc.is_null() {
                    let font = create_ui_font(dpi);
                    let old_font = SelectObject(hdc, font);
                    let wtext: Vec<u16> = text.encode_utf16().collect();
                    let mut rc = RECT {
                        left: 0,
                        top: 0,
                        right: 0,
                        bottom: 0,
                    };
                    DrawTextW(
                        hdc,
                        wtext.as_ptr(),
                        wtext.len() as i32,
                        &mut rc,
                        DT_CALCRECT | DT_SINGLELINE,
                    );
                    text_w = rc.right - rc.left;
                    SelectObject(hdc, old_font);
                    DeleteObject(font);
                    ReleaseDC(self.hwnd, hdc);
                }

                let win_w = (text_w + scale_px(48, dpi)).clamp(scale_px(180, dpi), scale_px(460, dpi));
                let win_h = scale_px(38, dpi);

                let mut work = RECT {
                    left: 0,
                    top: 0,
                    right: 1920,
                    bottom: 1040,
                };
                SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut work as *mut RECT).cast(), 0);

                let margin = scale_px(16, dpi);
                let x = work.right - win_w - margin;
                let y = work.bottom - win_h - margin;

                let radius = scale_px(16, dpi);
                let rgn = CreateRoundRectRgn(0, 0, win_w + 1, win_h + 1, radius, radius);
                if !rgn.is_null() {
                    // Ownership of `rgn` transfers to Windows upon SetWindowRgn
                    SetWindowRgn(self.hwnd, rgn, 1);
                }

                SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    x,
                    y,
                    win_w,
                    win_h,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
                InvalidateRect(self.hwnd, null(), 1);
                SetTimer(self.hwnd, TIMER_HIDE_ID, DEFAULT_DURATION_MS, None);
            }
        }
    }

    impl Default for ToastWindow {
        fn default() -> Self {
            Self::new()
        }
    }

    impl Drop for ToastWindow {
        fn drop(&mut self) {
            if !self.hwnd.is_null() {
                unsafe {
                    KillTimer(self.hwnd, TIMER_HIDE_ID);
                    DestroyWindow(self.hwnd);
                }
                self.hwnd = null_mut();
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod platform {
    #[derive(Default)]
    pub struct ToastWindow;
    impl ToastWindow {
        pub fn new() -> Self {
            Self
        }
        pub fn show(&mut self, _text: &str) {}
    }
}

pub use platform::ToastWindow;
