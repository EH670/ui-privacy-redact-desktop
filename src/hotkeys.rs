use std::fmt;

pub const DEFAULT_HOTKEY_UNDO: &str = "Ctrl+Z";
pub const DEFAULT_HOTKEY_PAUSE: &str = "Ctrl+Alt+Shift+P";

/// Standard bare-Ctrl editing shortcuts (e.g. `Ctrl+Z`) that must use a non-swallowing
/// pass-through keyboard hook instead of `RegisterHotKey` so normal Undo/Copy/Paste in other apps
/// keeps working uninterrupted.
pub fn is_passthrough_editing_shortcut(spec: HotkeySpec) -> bool {
    spec.ctrl
        && !spec.alt
        && !spec.shift
        && !spec.win
        && matches!(
            spec.vk,
            0x5A | 0x59 | 0x43 | 0x56 | 0x58 | 0x41 | 0x53
        )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HotkeySpec {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    pub vk: u32,
}

impl HotkeySpec {
    pub fn has_modifier(&self) -> bool {
        self.ctrl || self.alt || self.shift || self.win
    }

    pub fn is_valid(&self) -> bool {
        if is_modifier_vk(self.vk) || vk_to_name(self.vk).is_none() {
            return false;
        }
        // Require at least one modifier unless it's a function key (F1..F12)
        self.has_modifier() || is_function_vk(self.vk)
    }

    #[cfg(target_os = "windows")]
    pub fn win32_modifiers(&self) -> u32 {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
            MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN,
        };
        let mut m = MOD_NOREPEAT;
        if self.ctrl {
            m |= MOD_CONTROL;
        }
        if self.alt {
            m |= MOD_ALT;
        }
        if self.shift {
            m |= MOD_SHIFT;
        }
        if self.win {
            m |= MOD_WIN;
        }
        m
    }

    pub fn to_canonical_string(&self) -> String {
        self.to_string()
    }
}

impl fmt::Display for HotkeySpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut parts: Vec<&str> = Vec::with_capacity(5);
        if self.ctrl {
            parts.push("Ctrl");
        }
        if self.alt {
            parts.push("Alt");
        }
        if self.shift {
            parts.push("Shift");
        }
        if self.win {
            parts.push("Win");
        }
        if let Some(name) = vk_to_name(self.vk) {
            parts.push(name);
        }
        write!(f, "{}", parts.join("+"))
    }
}

pub fn is_modifier_vk(vk: u32) -> bool {
    matches!(
        vk,
        0x10 | 0x11 | 0x12 | 0x5B | 0x5C | 0xA0..=0xA5
    )
}

pub fn is_function_vk(vk: u32) -> bool {
    (0x70..=0x7B).contains(&vk)
}

pub fn vk_to_name(vk: u32) -> Option<&'static str> {
    Some(match vk {
        0x41 => "A",
        0x42 => "B",
        0x43 => "C",
        0x44 => "D",
        0x45 => "E",
        0x46 => "F",
        0x47 => "G",
        0x48 => "H",
        0x49 => "I",
        0x4A => "J",
        0x4B => "K",
        0x4C => "L",
        0x4D => "M",
        0x4E => "N",
        0x4F => "O",
        0x50 => "P",
        0x51 => "Q",
        0x52 => "R",
        0x53 => "S",
        0x54 => "T",
        0x55 => "U",
        0x56 => "V",
        0x57 => "W",
        0x58 => "X",
        0x59 => "Y",
        0x5A => "Z",
        0x30 => "0",
        0x31 => "1",
        0x32 => "2",
        0x33 => "3",
        0x34 => "4",
        0x35 => "5",
        0x36 => "6",
        0x37 => "7",
        0x38 => "8",
        0x39 => "9",
        0x70 => "F1",
        0x71 => "F2",
        0x72 => "F3",
        0x73 => "F4",
        0x74 => "F5",
        0x75 => "F6",
        0x76 => "F7",
        0x77 => "F8",
        0x78 => "F9",
        0x79 => "F10",
        0x7A => "F11",
        0x7B => "F12",
        0x20 => "Space",
        0x09 => "Tab",
        0x2D => "Insert",
        0x2E => "Delete",
        0x24 => "Home",
        0x23 => "End",
        0x21 => "PageUp",
        0x22 => "PageDown",
        0x26 => "Up",
        0x28 => "Down",
        0x25 => "Left",
        0x27 => "Right",
        0xC0 => "`",
        0xBD => "-",
        0xBB => "=",
        0xDB => "[",
        0xDD => "]",
        0xDC => "\\",
        0xBA => ";",
        0xDE => "'",
        0xBC => ",",
        0xBE => ".",
        0xBF => "/",
        _ => return None,
    })
}

fn name_to_vk(token: &str) -> Option<u32> {
    let upper = token.trim().to_ascii_uppercase();
    if upper.len() == 1 {
        let b = upper.as_bytes()[0];
        if b.is_ascii_uppercase() || b.is_ascii_digit() {
            return Some(b as u32);
        }
    }
    Some(match upper.as_str() {
        "F1" => 0x70,
        "F2" => 0x71,
        "F3" => 0x72,
        "F4" => 0x73,
        "F5" => 0x74,
        "F6" => 0x75,
        "F7" => 0x76,
        "F8" => 0x77,
        "F9" => 0x78,
        "F10" => 0x79,
        "F11" => 0x7A,
        "F12" => 0x7B,
        "SPACE" => 0x20,
        "TAB" => 0x09,
        "INSERT" | "INS" => 0x2D,
        "DELETE" | "DEL" => 0x2E,
        "HOME" => 0x24,
        "END" => 0x23,
        "PAGEUP" | "PGUP" => 0x21,
        "PAGEDOWN" | "PGDN" => 0x22,
        "UP" => 0x26,
        "DOWN" => 0x28,
        "LEFT" => 0x25,
        "RIGHT" => 0x27,
        "`" | "BACKQUOTE" => 0xC0,
        "-" | "MINUS" => 0xBD,
        "=" | "EQUAL" => 0xBB,
        "[" => 0xDB,
        "]" => 0xDD,
        "\\" => 0xDC,
        ";" => 0xBA,
        "'" => 0xDE,
        "," => 0xBC,
        "." => 0xBE,
        "/" => 0xBF,
        _ => return None,
    })
}

/// Parse a hotkey string like `"Ctrl+Alt+Shift+Z"` or `"F9"`. Empty string returns `Ok(None)`.
pub fn parse_hotkey(raw: &str) -> Result<Option<HotkeySpec>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let mut spec = HotkeySpec {
        ctrl: false,
        alt: false,
        shift: false,
        win: false,
        vk: 0,
    };
    let mut got_key = false;

    for part in trimmed.split('+') {
        let tok = part.trim();
        if tok.is_empty() {
            return Err(format!("无效快捷键格式: {raw}"));
        }
        match tok.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => spec.ctrl = true,
            "alt" => spec.alt = true,
            "shift" => spec.shift = true,
            "win" | "super" | "meta" => spec.win = true,
            _ => {
                if got_key {
                    return Err(format!("包含多个主键: {raw}"));
                }
                let vk = name_to_vk(tok).ok_or_else(|| format!("不支持的按键: {tok}"))?;
                spec.vk = vk;
                got_key = true;
            }
        }
    }

    if !got_key || !spec.is_valid() {
        return Err(format!("快捷键需包含修饰键（Ctrl/Alt/Shift/Win）或功能键 F1-F12: {raw}"));
    }
    Ok(Some(spec))
}

#[derive(Debug, Clone)]
pub struct HotkeyDialogResult {
    pub hotkey_undo: String,
    pub hotkey_pause: String,
}

#[cfg(target_os = "windows")]
mod dialog {
    use super::*;
    use std::cell::RefCell;
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Foundation::{FreeLibrary, HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{
        BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreatePen,
        CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, EndPaint, FillRect, GetDC,
        GetDeviceCaps, GetStockObject, InvalidateRect, LineTo, MoveToEx, ReleaseDC, RoundRect,
        SelectObject, SetBkMode, SetTextColor, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS,
        DEFAULT_CHARSET, DEFAULT_PITCH, DT_CALCRECT, DT_CENTER, DT_LEFT, DT_SINGLELINE,
        DT_VCENTER, DT_WORDBREAK, FF_SWISS, HFONT, LOGPIXELSX, NULL_BRUSH, OUT_DEFAULT_PRECIS,
        PAINTSTRUCT, PS_SOLID, SRCCOPY, TRANSPARENT,
    };
    use windows_sys::Win32::System::LibraryLoader::{
        GetModuleHandleW, GetProcAddress, LoadLibraryW,
    };
    use windows_sys::Win32::System::Registry::{
        RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyState, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_BACK, VK_CONTROL, VK_DELETE,
        VK_ESCAPE, VK_LWIN, VK_MENU, VK_RETURN, VK_RWIN, VK_SHIFT,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AdjustWindowRectEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
        GetClientRect, GetMessageW, GetSystemMetrics, IsWindow, LoadCursorW, RegisterClassExW,
        SetCursor, SetForegroundWindow, ShowWindow, TranslateMessage, IDC_ARROW, IDC_HAND, MSG,
        SM_CXSCREEN, SM_CYSCREEN, SW_SHOW, WM_CLOSE, WM_DESTROY, WM_ERASEBKGND, WM_KEYDOWN,
        WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_SETCURSOR, WM_SETTINGCHANGE,
        WM_SYSKEYDOWN, WNDCLASSEXW, WS_CAPTION, WS_EX_TOPMOST, WS_OVERLAPPED, WS_SYSMENU,
    };

    const WM_MOUSELEAVE_MSG: u32 = 0x02A3;
    const CLIENT_W_96: i32 = 520;
    const CLIENT_H_96: i32 = 340;

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Slot {
        Undo,
        Pause,
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum ControlId {
        UndoRec,
        UndoClr,
        PauseRec,
        PauseClr,
        Reset,
        Cancel,
        Save,
    }

    #[derive(Clone, Copy)]
    struct Palette {
        bg: u32,
        card_bg: u32,
        card_border: u32,
        divider: u32,
        text_primary: u32,
        text_secondary: u32,
        text_muted: u32,
        accent: u32,
        accent_hover: u32,
        accent_pressed: u32,
        accent_text: u32,
        input_bg: u32,
        input_hover: u32,
        input_border: u32,
        input_hover_border: u32,
        input_rec_bg: u32,
        input_rec_border: u32,
        input_rec_text: u32,
        btn_bg: u32,
        btn_hover: u32,
        btn_pressed: u32,
        btn_border: u32,
        btn_text: u32,
        info_bg: u32,
        info_border: u32,
        info_text: u32,
        err_bg: u32,
        err_border: u32,
        err_text: u32,
    }

    #[inline]
    const fn rgb(r: u8, g: u8, b: u8) -> u32 {
        (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
    }

    fn palette(light: bool) -> Palette {
        if light {
            Palette {
                bg: rgb(243, 245, 249),
                card_bg: rgb(255, 255, 255),
                card_border: rgb(222, 227, 236),
                divider: rgb(235, 238, 244),
                text_primary: rgb(17, 24, 39),
                text_secondary: rgb(75, 85, 99),
                text_muted: rgb(148, 163, 184),
                accent: rgb(5, 150, 105),
                accent_hover: rgb(4, 120, 87),
                accent_pressed: rgb(6, 95, 70),
                accent_text: rgb(255, 255, 255),
                input_bg: rgb(248, 250, 252),
                input_hover: rgb(241, 245, 249),
                input_border: rgb(203, 213, 225),
                input_hover_border: rgb(148, 163, 184),
                input_rec_bg: rgb(236, 253, 245),
                input_rec_border: rgb(5, 150, 105),
                input_rec_text: rgb(4, 120, 87),
                btn_bg: rgb(255, 255, 255),
                btn_hover: rgb(243, 244, 246),
                btn_pressed: rgb(229, 231, 235),
                btn_border: rgb(209, 213, 219),
                btn_text: rgb(31, 41, 55),
                info_bg: rgb(239, 246, 255),
                info_border: rgb(191, 219, 254),
                info_text: rgb(29, 78, 216),
                err_bg: rgb(254, 242, 242),
                err_border: rgb(248, 113, 113),
                err_text: rgb(185, 28, 28),
            }
        } else {
            Palette {
                bg: rgb(23, 25, 31),
                card_bg: rgb(31, 34, 42),
                card_border: rgb(46, 51, 64),
                divider: rgb(43, 48, 60),
                text_primary: rgb(243, 244, 246),
                text_secondary: rgb(156, 163, 175),
                text_muted: rgb(107, 114, 128),
                accent: rgb(16, 185, 129),
                accent_hover: rgb(5, 150, 105),
                accent_pressed: rgb(4, 120, 87),
                accent_text: rgb(255, 255, 255),
                input_bg: rgb(19, 21, 27),
                input_hover: rgb(25, 28, 36),
                input_border: rgb(50, 56, 70),
                input_hover_border: rgb(78, 88, 110),
                input_rec_bg: rgb(16, 40, 33),
                input_rec_border: rgb(16, 185, 129),
                input_rec_text: rgb(52, 211, 153),
                btn_bg: rgb(38, 42, 52),
                btn_hover: rgb(49, 55, 69),
                btn_pressed: rgb(31, 35, 44),
                btn_border: rgb(58, 65, 82),
                btn_text: rgb(229, 231, 235),
                info_bg: rgb(25, 34, 48),
                info_border: rgb(42, 56, 78),
                info_text: rgb(147, 197, 253),
                err_bg: rgb(47, 25, 30),
                err_border: rgb(239, 68, 68),
                err_text: rgb(252, 165, 165),
            }
        }
    }

    struct DialogState {
        hwnd: HWND,
        dpi: i32,
        light_theme: bool,
        undo_val: String,
        pause_val: String,
        recording: Option<Slot>,
        hovered: Option<ControlId>,
        pressed: Option<ControlId>,
        tracking_mouse: bool,
        error_msg: Option<String>,
        save_requested: bool,
        confirmed: bool,
        closed: bool,
    }

    thread_local! {
        static ACTIVE_DIALOG: RefCell<Option<DialogState>> = const { RefCell::new(None) };
    }

    fn wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn is_apps_light_theme() -> bool {
        let subkey = wide_null("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
        let value_name = wide_null("AppsUseLightTheme");
        let mut val: u32 = 0;
        let mut size: u32 = std::mem::size_of::<u32>() as u32;
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                value_name.as_ptr(),
                RRF_RT_REG_DWORD,
                null_mut(),
                (&mut val as *mut u32).cast(),
                &mut size,
            )
        };
        status == 0 && val != 0
    }

    /// Apply Windows 10/11 native dark title bar (`DWMWA_USE_IMMERSIVE_DARK_MODE`) & rounded corners.
    unsafe fn apply_dwm_chrome(hwnd: HWND, light_theme: bool) {
        let lib_name = wide_null("dwmapi.dll");
        let hmod = LoadLibraryW(lib_name.as_ptr());
        if hmod.is_null() {
            return;
        }
        let proc = GetProcAddress(hmod, b"DwmSetWindowAttribute\0".as_ptr());
        if let Some(func) = proc {
            type DwmSetAttrFn =
                unsafe extern "system" fn(HWND, u32, *const c_void, u32) -> i32;
            let dwm_set: DwmSetAttrFn = std::mem::transmute(func);
            let dark_val: i32 = if light_theme { 0 } else { 1 };
            // 20 = DWMWA_USE_IMMERSIVE_DARK_MODE (Win10 2004+ / Win11), 19 = older Win10 fallback
            let _ = dwm_set(hwnd, 20, (&dark_val as *const i32).cast(), 4);
            let _ = dwm_set(hwnd, 19, (&dark_val as *const i32).cast(), 4);
            // 33 = DWMWA_WINDOW_CORNER_PREFERENCE, 2 = DWMWCP_ROUND
            let corner: u32 = 2;
            let _ = dwm_set(hwnd, 33, (&corner as *const u32).cast(), 4);
        }
        FreeLibrary(hmod);
    }

    #[inline]
    fn sc(px_at_96: i32, dpi: i32) -> i32 {
        (px_at_96 * dpi + 48) / 96
    }

    #[inline]
    fn rect(x: i32, y: i32, w: i32, h: i32, dpi: i32) -> RECT {
        RECT {
            left: sc(x, dpi),
            top: sc(y, dpi),
            right: sc(x + w, dpi),
            bottom: sc(y + h, dpi),
        }
    }

    #[inline]
    fn pt_in_rect(x: i32, y: i32, r: RECT) -> bool {
        x >= r.left && x < r.right && y >= r.top && y < r.bottom
    }

    fn control_rect(id: ControlId, dpi: i32) -> RECT {
        match id {
            ControlId::UndoRec => rect(232, 92, 198, 36, dpi),
            ControlId::UndoClr => rect(438, 92, 46, 36, dpi),
            ControlId::PauseRec => rect(232, 164, 198, 36, dpi),
            ControlId::PauseClr => rect(438, 164, 46, 36, dpi),
            ControlId::Reset => rect(20, 288, 96, 34, dpi),
            ControlId::Cancel => rect(326, 288, 82, 34, dpi),
            ControlId::Save => rect(416, 288, 84, 34, dpi),
        }
    }

    const ALL_CONTROLS: [ControlId; 7] = [
        ControlId::UndoRec,
        ControlId::UndoClr,
        ControlId::PauseRec,
        ControlId::PauseClr,
        ControlId::Reset,
        ControlId::Cancel,
        ControlId::Save,
    ];

    fn hit_test(x: i32, y: i32, dpi: i32) -> Option<ControlId> {
        ALL_CONTROLS
            .into_iter()
            .find(|&id| pt_in_rect(x, y, control_rect(id, dpi)))
    }

    fn format_display_binding(val: &str) -> String {
        if val.trim().is_empty() {
            "未设置（点击录入）".to_string()
        } else {
            val.split('+')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" + ")
        }
    }

    unsafe fn make_font(dpi: i32, px: i32, weight: i32, face: &str) -> HFONT {
        let wface = wide_null(face);
        CreateFontW(
            -sc(px, dpi),
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            OUT_DEFAULT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            CLEARTYPE_QUALITY as u32,
            (DEFAULT_PITCH | FF_SWISS) as u32,
            wface.as_ptr(),
        )
    }

    unsafe fn draw_round_box(
        hdc: *mut c_void,
        r: RECT,
        radius: i32,
        fill_col: u32,
        border_col: u32,
        border_w: i32,
    ) {
        let brush = CreateSolidBrush(fill_col);
        let pen = CreatePen(PS_SOLID, border_w.max(1), border_col);
        let ob = SelectObject(hdc, brush);
        let op = SelectObject(hdc, pen);
        RoundRect(hdc, r.left, r.top, r.right, r.bottom, radius, radius);
        SelectObject(hdc, op);
        SelectObject(hdc, ob);
        DeleteObject(pen);
        DeleteObject(brush);
    }

    unsafe fn draw_text_single(
        hdc: *mut c_void,
        text: &str,
        mut r: RECT,
        font: HFONT,
        color: u32,
        flags: u32,
    ) {
        let wt: Vec<u16> = text.encode_utf16().collect();
        let of = SelectObject(hdc, font);
        SetTextColor(hdc, color);
        DrawTextW(hdc, wt.as_ptr(), wt.len() as i32, &mut r, flags);
        SelectObject(hdc, of);
    }

    unsafe fn draw_text_wrapped_centered(
        hdc: *mut c_void,
        text: &str,
        r: RECT,
        font: HFONT,
        color: u32,
    ) {
        let wt: Vec<u16> = text.encode_utf16().collect();
        let of = SelectObject(hdc, font);
        SetTextColor(hdc, color);
        let mut calc = RECT {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        };
        DrawTextW(
            hdc,
            wt.as_ptr(),
            wt.len() as i32,
            &mut calc,
            DT_LEFT | DT_WORDBREAK | DT_CALCRECT,
        );
        let th = calc.bottom - calc.top;
        let box_h = r.bottom - r.top;
        let top_y = r.top + ((box_h - th) / 2).max(0);
        let mut draw_rc = RECT {
            left: r.left,
            top: top_y,
            right: r.right,
            bottom: r.bottom,
        };
        DrawTextW(
            hdc,
            wt.as_ptr(),
            wt.len() as i32,
            &mut draw_rc,
            DT_LEFT | DT_WORDBREAK,
        );
        SelectObject(hdc, of);
    }

    /// Draw a crisp wireframe logo mark matching `icons/logo.svg` in the dialog header.
    unsafe fn draw_brand_badge(hdc: *mut c_void, x: i32, y: i32, size: i32, dpi: i32, accent: u32) {
        let stroke = sc(2, dpi).max(1);
        let pen = CreatePen(PS_SOLID, stroke, accent);
        let op = SelectObject(hdc, pen);
        let ob = SelectObject(hdc, GetStockObject(NULL_BRUSH));
        let rad = sc(6, dpi);
        RoundRect(hdc, x, y, x + size, y + size, rad, rad);

        // Inner sidebar divider + 3 redacted dashes
        let pad = sc(4, dpi);
        let bar_x = x + pad;
        let bar_r = x + size * 42 / 100;
        MoveToEx(hdc, bar_r + sc(2, dpi), y + pad, null_mut());
        LineTo(hdc, bar_r + sc(2, dpi), y + size - pad);
        for frac in [30, 50, 70] {
            let ly = y + size * frac / 100;
            MoveToEx(hdc, bar_x, ly, null_mut());
            LineTo(hdc, bar_r - sc(1, dpi), ly);
        }
        SelectObject(hdc, ob);
        SelectObject(hdc, op);
        DeleteObject(pen);
    }

    unsafe fn paint_dialog_surface(
        hdc: *mut c_void,
        client_w: i32,
        client_h: i32,
        dpi: i32,
        light_theme: bool,
        undo_val: &str,
        pause_val: &str,
        recording: Option<Slot>,
        hovered: Option<ControlId>,
        pressed: Option<ControlId>,
        error_msg: Option<&str>,
    ) {
        let p = palette(light_theme);
        SetBkMode(hdc, TRANSPARENT as i32);

        // Background canvas
        let bg_brush = CreateSolidBrush(p.bg);
        let full_rc = RECT {
            left: 0,
            top: 0,
            right: client_w,
            bottom: client_h,
        };
        FillRect(hdc, &full_rc, bg_brush);
        DeleteObject(bg_brush);

        let f_title = make_font(dpi, 17, 600, "Microsoft YaHei UI");
        let f_sub = make_font(dpi, 12, 400, "Microsoft YaHei UI");
        let f_label = make_font(dpi, 14, 600, "Microsoft YaHei UI");
        let f_hint = make_font(dpi, 12, 400, "Microsoft YaHei UI");
        let f_key = make_font(dpi, 13, 600, "Segoe UI");
        let f_btn = make_font(dpi, 13, 500, "Microsoft YaHei UI");
        let f_btn_bold = make_font(dpi, 13, 600, "Microsoft YaHei UI");

        // Header: wireframe badge + title + subtitle
        draw_brand_badge(hdc, sc(22, dpi), sc(19, dpi), sc(22, dpi), dpi, p.accent);
        draw_text_single(
            hdc,
            "快捷键设置",
            rect(52, 16, 300, 26, dpi),
            f_title,
            p.text_primary,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
        draw_text_single(
            hdc,
            "点击右侧按键框后直接按下新组合键，按 Esc 取消录入",
            rect(22, 46, 456, 20, dpi),
            f_sub,
            p.text_secondary,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );

        // Main elevated card
        draw_round_box(
            hdc,
            rect(20, 74, 480, 144, dpi),
            sc(14, dpi),
            p.card_bg,
            p.card_border,
            1,
        );

        // Card horizontal divider
        let div_pen = CreatePen(PS_SOLID, 1, p.divider);
        let old_pen = SelectObject(hdc, div_pen);
        MoveToEx(hdc, sc(36, dpi), sc(146, dpi), null_mut());
        LineTo(hdc, sc(484, dpi), sc(146, dpi));
        SelectObject(hdc, old_pen);
        DeleteObject(div_pen);

        // Row 1 labels
        draw_text_single(
            hdc,
            "撤回 / 恢复打码",
            rect(36, 87, 184, 22, dpi),
            f_label,
            p.text_primary,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
        draw_text_single(
            hdc,
            "按 1 次还原原图，再按恢复打码",
            rect(36, 111, 188, 18, dpi),
            f_hint,
            p.text_secondary,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );

        // Row 2 labels
        draw_text_single(
            hdc,
            "暂停 / 恢复打码",
            rect(36, 159, 184, 22, dpi),
            f_label,
            p.text_primary,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
        draw_text_single(
            hdc,
            "暂停期间新截图不会自动处理",
            rect(36, 183, 188, 18, dpi),
            f_hint,
            p.text_secondary,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );

        // Helper closure for recorder input pills
        let draw_recorder = |id: ControlId, slot: Slot, val: &str| {
            let r = control_rect(id, dpi);
            let is_rec = recording == Some(slot);
            let is_hov = hovered == Some(id);
            let (bg, border, bw, fg) = if is_rec {
                (p.input_rec_bg, p.input_rec_border, sc(2, dpi).max(2), p.input_rec_text)
            } else if is_hov {
                (p.input_hover, p.input_hover_border, 1, p.text_primary)
            } else {
                let txt_col = if val.trim().is_empty() {
                    p.text_muted
                } else {
                    p.text_primary
                };
                (p.input_bg, p.input_border, 1, txt_col)
            };
            draw_round_box(hdc, r, sc(10, dpi), bg, border, bw);
            let label = if is_rec {
                "请按下新组合键…".to_string()
            } else {
                format_display_binding(val)
            };
            let font_use = if is_rec || val.trim().is_empty() {
                f_btn
            } else {
                f_key
            };
            draw_text_single(
                hdc,
                &label,
                r,
                font_use,
                fg,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
        };

        draw_recorder(ControlId::UndoRec, Slot::Undo, undo_val);
        draw_recorder(ControlId::PauseRec, Slot::Pause, pause_val);

        // Secondary & primary buttons
        let draw_button = |id: ControlId, text: &str, primary: bool| {
            let r = control_rect(id, dpi);
            let is_hov = hovered == Some(id);
            let is_prs = pressed == Some(id);
            let (bg, border, fg, font_use) = if primary {
                let c = if is_prs {
                    p.accent_pressed
                } else if is_hov {
                    p.accent_hover
                } else {
                    p.accent
                };
                (c, c, p.accent_text, f_btn_bold)
            } else {
                let c = if is_prs {
                    p.btn_pressed
                } else if is_hov {
                    p.btn_hover
                } else {
                    p.btn_bg
                };
                (c, p.btn_border, p.btn_text, f_btn)
            };
            draw_round_box(hdc, r, sc(10, dpi), bg, border, 1);
            draw_text_single(
                hdc,
                text,
                r,
                font_use,
                fg,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
        };

        draw_button(ControlId::UndoClr, "清除", false);
        draw_button(ControlId::PauseClr, "清除", false);
        draw_button(ControlId::Reset, "恢复默认", false);
        draw_button(ControlId::Cancel, "取消", false);
        draw_button(ControlId::Save, "保存", true);

        // Bottom info / inline error callout box (generous height, auto-wrapped, vertically centered!)
        let callout_rc = rect(20, 228, 480, 46, dpi);
        let (c_bg, c_border, c_text, msg) = if let Some(err) = error_msg {
            (p.err_bg, p.err_border, p.err_text, err)
        } else {
            (
                p.info_bg,
                p.info_border,
                p.info_text,
                "Ctrl+Z 透传监听，不拦截软件正常撤销；仅当前剪贴板为打码截图时生效。",
            )
        };
        draw_round_box(hdc, callout_rc, sc(10, dpi), c_bg, c_border, 1);
        let text_pad = RECT {
            left: callout_rc.left + sc(12, dpi),
            top: callout_rc.top + sc(4, dpi),
            right: callout_rc.right - sc(12, dpi),
            bottom: callout_rc.bottom - sc(4, dpi),
        };
        draw_text_wrapped_centered(hdc, msg, text_pad, f_hint, c_text);

        DeleteObject(f_title);
        DeleteObject(f_sub);
        DeleteObject(f_label);
        DeleteObject(f_hint);
        DeleteObject(f_key);
        DeleteObject(f_btn);
        DeleteObject(f_btn_bold);
    }

    fn invalidate(hwnd: HWND) {
        unsafe {
            InvalidateRect(hwnd, null(), 0);
        }
    }

    unsafe extern "system" fn dlg_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_ERASEBKGND => 1,
            WM_SETTINGCHANGE => {
                ACTIVE_DIALOG.with(|cell| {
                    if let Some(st) = cell.borrow_mut().as_mut() {
                        st.light_theme = is_apps_light_theme();
                        apply_dwm_chrome(hwnd, st.light_theme);
                        invalidate(hwnd);
                    }
                });
                0
            }
            WM_SETCURSOR => {
                if (lparam & 0xFFFF) as u32 == 1 {
                    let is_hand = ACTIVE_DIALOG
                        .with(|c| c.borrow().as_ref().and_then(|s| s.hovered).is_some());
                    SetCursor(LoadCursorW(
                        null_mut(),
                        if is_hand { IDC_HAND } else { IDC_ARROW },
                    ));
                    return 1;
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_MOUSEMOVE => {
                let x = (lparam & 0xFFFF) as i16 as i32;
                let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                ACTIVE_DIALOG.with(|cell| {
                    let mut borrow = cell.borrow_mut();
                    let Some(st) = borrow.as_mut() else { return };
                    if !st.tracking_mouse {
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: hwnd,
                            dwHoverTime: 0,
                        };
                        TrackMouseEvent(&mut tme);
                        st.tracking_mouse = true;
                    }
                    let next = hit_test(x, y, st.dpi);
                    if st.hovered != next {
                        st.hovered = next;
                        invalidate(hwnd);
                    }
                });
                0
            }
            WM_MOUSELEAVE_MSG => {
                ACTIVE_DIALOG.with(|cell| {
                    if let Some(st) = cell.borrow_mut().as_mut() {
                        st.tracking_mouse = false;
                        if st.hovered.is_some() || st.pressed.is_some() {
                            st.hovered = None;
                            st.pressed = None;
                            invalidate(hwnd);
                        }
                    }
                });
                0
            }
            WM_LBUTTONDOWN => {
                let x = (lparam & 0xFFFF) as i16 as i32;
                let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                ACTIVE_DIALOG.with(|cell| {
                    if let Some(st) = cell.borrow_mut().as_mut() {
                        let hit = hit_test(x, y, st.dpi);
                        st.pressed = hit;
                        if hit.is_none() && st.recording.is_some() {
                            st.recording = None;
                        }
                        invalidate(hwnd);
                    }
                });
                0
            }
            WM_LBUTTONUP => {
                let x = (lparam & 0xFFFF) as i16 as i32;
                let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                let mut should_close = false;
                ACTIVE_DIALOG.with(|cell| {
                    let mut borrow = cell.borrow_mut();
                    let Some(st) = borrow.as_mut() else { return };
                    let clicked = hit_test(x, y, st.dpi);
                    let was_pressed = st.pressed.take();
                    if clicked.is_some() && clicked == was_pressed {
                        match clicked.unwrap() {
                            ControlId::UndoRec => {
                                st.error_msg = None;
                                st.recording = if st.recording == Some(Slot::Undo) {
                                    None
                                } else {
                                    Some(Slot::Undo)
                                };
                            }
                            ControlId::UndoClr => {
                                st.error_msg = None;
                                st.recording = None;
                                st.undo_val.clear();
                            }
                            ControlId::PauseRec => {
                                st.error_msg = None;
                                st.recording = if st.recording == Some(Slot::Pause) {
                                    None
                                } else {
                                    Some(Slot::Pause)
                                };
                            }
                            ControlId::PauseClr => {
                                st.error_msg = None;
                                st.recording = None;
                                st.pause_val.clear();
                            }
                            ControlId::Reset => {
                                st.error_msg = None;
                                st.recording = None;
                                st.undo_val = DEFAULT_HOTKEY_UNDO.to_string();
                                st.pause_val = DEFAULT_HOTKEY_PAUSE.to_string();
                            }
                            ControlId::Save => {
                                st.recording = None;
                                if !st.undo_val.is_empty()
                                    && !st.pause_val.is_empty()
                                    && st.undo_val.eq_ignore_ascii_case(&st.pause_val)
                                {
                                    st.error_msg =
                                        Some("两个功能不能使用相同的快捷键，请重新设置。".to_string());
                                } else {
                                    st.error_msg = None;
                                    st.save_requested = true;
                                }
                            }
                            ControlId::Cancel => {
                                st.recording = None;
                                st.confirmed = false;
                                should_close = true;
                            }
                        }
                    }
                    invalidate(hwnd);
                });
                if should_close {
                    DestroyWindow(hwnd);
                }
                0
            }
            WM_PAINT => {
                let mut ps: PAINTSTRUCT = std::mem::zeroed();
                let hdc = BeginPaint(hwnd, &mut ps);
                if !hdc.is_null() {
                    let mut rc: RECT = std::mem::zeroed();
                    GetClientRect(hwnd, &mut rc);
                    let w = (rc.right - rc.left).max(1);
                    let h = (rc.bottom - rc.top).max(1);

                    // Double-buffered offscreen paint for zero flicker
                    let mem_dc = CreateCompatibleDC(hdc);
                    let mem_bmp = CreateCompatibleBitmap(hdc, w, h);
                    let old_bmp = SelectObject(mem_dc, mem_bmp);

                    ACTIVE_DIALOG.with(|cell| {
                        if let Some(st) = cell.borrow().as_ref() {
                            paint_dialog_surface(
                                mem_dc,
                                w,
                                h,
                                st.dpi,
                                st.light_theme,
                                &st.undo_val,
                                &st.pause_val,
                                st.recording,
                                st.hovered,
                                st.pressed,
                                st.error_msg.as_deref(),
                            );
                        }
                    });

                    BitBlt(hdc, 0, 0, w, h, mem_dc, 0, 0, SRCCOPY);
                    SelectObject(mem_dc, old_bmp);
                    DeleteObject(mem_bmp);
                    DeleteDC(mem_dc);
                }
                EndPaint(hwnd, &ps);
                0
            }
            WM_CLOSE => {
                ACTIVE_DIALOG.with(|cell| {
                    if let Some(st) = cell.borrow_mut().as_mut() {
                        st.confirmed = false;
                    }
                });
                DestroyWindow(hwnd);
                0
            }
            WM_DESTROY => {
                ACTIVE_DIALOG.with(|cell| {
                    if let Some(st) = cell.borrow_mut().as_mut() {
                        st.closed = true;
                    }
                });
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    fn key_down(vk: u16) -> bool {
        unsafe { (GetKeyState(vk as i32) as u16 & 0x8000) != 0 }
    }

    /// Open a modern Fluent Dark/Light native Win32 hotkey recorder dialog on the main UI thread.
    /// Calls `try_apply` inline when user clicks Save so conflicts display directly inside the dialog.
    pub fn show_hotkey_dialog<F>(
        current_undo: &str,
        current_pause: &str,
        mut try_apply: F,
    ) -> Option<HotkeyDialogResult>
    where
        F: FnMut(Option<HotkeySpec>, Option<HotkeySpec>) -> Result<(), String>,
    {
        let already_open = ACTIVE_DIALOG.with(|c| {
            c.borrow()
                .as_ref()
                .map(|s| !s.closed && unsafe { IsWindow(s.hwnd) != 0 })
                .unwrap_or(false)
        });
        if already_open {
            ACTIVE_DIALOG.with(|c| {
                if let Some(s) = c.borrow().as_ref() {
                    unsafe {
                        SetForegroundWindow(s.hwnd);
                    }
                }
            });
            return None;
        }

        unsafe {
            let hinst = GetModuleHandleW(null());
            let cls_name = wide_null("UIPrivacyRedactHotkeyDlgV2");
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: 0,
                lpfnWndProc: Some(dlg_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinst,
                hIcon: null_mut(),
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                hbrBackground: null_mut(),
                lpszMenuName: null(),
                lpszClassName: cls_name.as_ptr(),
                hIconSm: null_mut(),
            };
            RegisterClassExW(&wc);

            let dpi = {
                let hdc = GetDC(null_mut());
                if !hdc.is_null() {
                    let d = GetDeviceCaps(hdc, LOGPIXELSX as i32);
                    ReleaseDC(null_mut(), hdc);
                    if d > 0 { d } else { 96 }
                } else {
                    96
                }
            };

            let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU;
            let ex_style = WS_EX_TOPMOST;
            let mut wr = RECT {
                left: 0,
                top: 0,
                right: sc(CLIENT_W_96, dpi),
                bottom: sc(CLIENT_H_96, dpi),
            };
            AdjustWindowRectEx(&mut wr, style, 0, ex_style);
            let win_w = wr.right - wr.left;
            let win_h = wr.bottom - wr.top;
            let screen_w = GetSystemMetrics(SM_CXSCREEN);
            let screen_h = GetSystemMetrics(SM_CYSCREEN);
            let pos_x = ((screen_w - win_w) / 2).max(0);
            let pos_y = ((screen_h - win_h) / 2).max(0);

            let title = wide_null("快捷键设置 — UI Privacy Redact");
            let hwnd = CreateWindowExW(
                ex_style,
                cls_name.as_ptr(),
                title.as_ptr(),
                style,
                pos_x,
                pos_y,
                win_w,
                win_h,
                null_mut(),
                null_mut(),
                hinst,
                null(),
            );
            if hwnd.is_null() {
                return None;
            }

            let light_theme = is_apps_light_theme();
            apply_dwm_chrome(hwnd, light_theme);

            ACTIVE_DIALOG.with(|cell| {
                *cell.borrow_mut() = Some(DialogState {
                    hwnd,
                    dpi,
                    light_theme,
                    undo_val: current_undo.to_string(),
                    pause_val: current_pause.to_string(),
                    recording: None,
                    hovered: None,
                    pressed: None,
                    tracking_mouse: false,
                    error_msg: None,
                    save_requested: false,
                    confirmed: false,
                    closed: false,
                });
            });

            ShowWindow(hwnd, SW_SHOW);
            SetForegroundWindow(hwnd);
            invalidate(hwnd);

            let mut msg: MSG = std::mem::zeroed();
            while IsWindow(hwnd) != 0 {
                let r = GetMessageW(&mut msg, null_mut(), 0, 0);
                if r <= 0 {
                    break;
                }

                // Intercept keyboard events for hotkey recording, Enter to save, Esc to cancel
                if msg.message == WM_KEYDOWN || msg.message == WM_SYSKEYDOWN {
                    let vk = msg.wParam as u32;
                    let recording_slot =
                        ACTIVE_DIALOG.with(|c| c.borrow().as_ref().and_then(|s| s.recording));
                    if let Some(slot) = recording_slot {
                        if vk == VK_ESCAPE as u32 {
                            ACTIVE_DIALOG.with(|c| {
                                if let Some(st) = c.borrow_mut().as_mut() {
                                    st.recording = None;
                                    invalidate(hwnd);
                                }
                            });
                            continue;
                        }
                        if (vk == VK_BACK as u32 || vk == VK_DELETE as u32)
                            && !key_down(VK_CONTROL)
                            && !key_down(VK_MENU)
                            && !key_down(VK_SHIFT)
                        {
                            ACTIVE_DIALOG.with(|c| {
                                if let Some(st) = c.borrow_mut().as_mut() {
                                    match slot {
                                        Slot::Undo => st.undo_val.clear(),
                                        Slot::Pause => st.pause_val.clear(),
                                    }
                                    st.recording = None;
                                    st.error_msg = None;
                                    invalidate(hwnd);
                                }
                            });
                            continue;
                        }
                        if is_modifier_vk(vk) {
                            continue;
                        }
                        let spec = HotkeySpec {
                            ctrl: key_down(VK_CONTROL),
                            alt: key_down(VK_MENU),
                            shift: key_down(VK_SHIFT),
                            win: key_down(VK_LWIN) || key_down(VK_RWIN),
                            vk,
                        };
                        if spec.is_valid() {
                            let formatted = spec.to_canonical_string();
                            ACTIVE_DIALOG.with(|c| {
                                if let Some(st) = c.borrow_mut().as_mut() {
                                    match slot {
                                        Slot::Undo => st.undo_val = formatted,
                                        Slot::Pause => st.pause_val = formatted,
                                    }
                                    st.recording = None;
                                    st.error_msg = None;
                                    invalidate(hwnd);
                                }
                            });
                        } else {
                            ACTIVE_DIALOG.with(|c| {
                                if let Some(st) = c.borrow_mut().as_mut() {
                                    st.error_msg = Some(
                                        "请搭配修饰键（Ctrl / Alt / Shift / Win）或使用 F1–F12 功能键。"
                                            .to_string(),
                                    );
                                    invalidate(hwnd);
                                }
                            });
                        }
                        continue;
                    } else if vk == VK_ESCAPE as u32 {
                        DestroyWindow(hwnd);
                        continue;
                    } else if vk == VK_RETURN as u32 {
                        ACTIVE_DIALOG.with(|c| {
                            if let Some(st) = c.borrow_mut().as_mut() {
                                if !st.undo_val.is_empty()
                                    && !st.pause_val.is_empty()
                                    && st.undo_val.eq_ignore_ascii_case(&st.pause_val)
                                {
                                    st.error_msg =
                                        Some("两个功能不能使用相同的快捷键，请重新设置。".to_string());
                                    invalidate(hwnd);
                                } else {
                                    st.save_requested = true;
                                }
                            }
                        });
                    }
                }

                TranslateMessage(&msg);
                DispatchMessageW(&msg);

                // Validate and apply inline when Save was triggered
                let pending = ACTIVE_DIALOG.with(|c| {
                    let mut borrow = c.borrow_mut();
                    let st = borrow.as_mut()?;
                    if st.save_requested {
                        st.save_requested = false;
                        Some((st.undo_val.clone(), st.pause_val.clone()))
                    } else {
                        None
                    }
                });
                if let Some((undo_str, pause_str)) = pending {
                    let validation = (|| -> Result<(), String> {
                        let parsed_undo = parse_hotkey(&undo_str)?;
                        let parsed_pause = parse_hotkey(&pause_str)?;
                        try_apply(parsed_pause, parsed_undo)
                    })();
                    match validation {
                        Ok(()) => {
                            ACTIVE_DIALOG.with(|c| {
                                if let Some(st) = c.borrow_mut().as_mut() {
                                    st.confirmed = true;
                                }
                            });
                            DestroyWindow(hwnd);
                        }
                        Err(err_msg) => {
                            ACTIVE_DIALOG.with(|c| {
                                if let Some(st) = c.borrow_mut().as_mut() {
                                    st.error_msg = Some(err_msg);
                                }
                            });
                            invalidate(hwnd);
                        }
                    }
                }
            }

            ACTIVE_DIALOG.with(|cell| {
                let st = cell.borrow_mut().take()?;
                if st.confirmed {
                    Some(HotkeyDialogResult {
                        hotkey_undo: st.undo_val,
                        hotkey_pause: st.pause_val,
                    })
                } else {
                    None
                }
            })
        }
    }

    #[cfg(test)]
    pub(super) fn render_preview_png(
        path: &std::path::Path,
        light_theme: bool,
        dpi: i32,
        recording_undo: bool,
        error_msg: Option<&str>,
    ) {
        use windows_sys::Win32::Graphics::Gdi::{
            CreateDIBSection, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
        };
        unsafe {
            let w = sc(CLIENT_W_96, dpi);
            let h = sc(CLIENT_H_96, dpi);
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h, // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    biSizeImage: 0,
                    biXPelsPerMeter: 0,
                    biYPelsPerMeter: 0,
                    biClrUsed: 0,
                    biClrImportant: 0,
                },
                bmiColors: [std::mem::zeroed(); 1],
            };
            let screen_dc = GetDC(null_mut());
            let mem_dc = CreateCompatibleDC(screen_dc);
            let mut bits: *mut c_void = null_mut();
            let hbmp = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            let old = SelectObject(mem_dc, hbmp);

            paint_dialog_surface(
                mem_dc,
                w,
                h,
                dpi,
                light_theme,
                DEFAULT_HOTKEY_UNDO,
                DEFAULT_HOTKEY_PAUSE,
                if recording_undo { Some(Slot::Undo) } else { None },
                Some(ControlId::Save),
                None,
                error_msg,
            );

            let bgra = std::slice::from_raw_parts(bits as *const u8, (w * h * 4) as usize);
            let mut img = image::RgbImage::new(w as u32, h as u32);
            for (i, px) in img.pixels_mut().enumerate() {
                px.0 = [bgra[i * 4 + 2], bgra[i * 4 + 1], bgra[i * 4]];
            }
            img.save(path).expect("save preview png");

            SelectObject(mem_dc, old);
            DeleteObject(hbmp);
            DeleteDC(mem_dc);
            ReleaseDC(null_mut(), screen_dc);
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod dialog {
    use super::*;

    pub fn show_hotkey_dialog<F>(
        _current_undo: &str,
        _current_pause: &str,
        _try_apply: F,
    ) -> Option<HotkeyDialogResult>
    where
        F: FnMut(Option<HotkeySpec>, Option<HotkeySpec>) -> Result<(), String>,
    {
        None
    }
}

pub use dialog::show_hotkey_dialog;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_and_format_hotkeys() {
        let hk = parse_hotkey("ctrl + shift + alt + z").unwrap().unwrap();
        assert_eq!(hk.to_canonical_string(), "Ctrl+Alt+Shift+Z");
        assert_eq!(hk.vk, 0x5A);

        let fn_key = parse_hotkey("f9").unwrap().unwrap();
        assert_eq!(fn_key.to_canonical_string(), "F9");
        assert!(!fn_key.has_modifier());

        let space = parse_hotkey("Alt+Space").unwrap().unwrap();
        assert_eq!(space.to_canonical_string(), "Alt+Space");
        assert!(!is_passthrough_editing_shortcut(space));

        let ctrl_z = parse_hotkey(DEFAULT_HOTKEY_UNDO).unwrap().unwrap();
        assert_eq!(ctrl_z.to_canonical_string(), "Ctrl+Z");
        assert!(is_passthrough_editing_shortcut(ctrl_z));
        assert!(!is_passthrough_editing_shortcut(hk));

        assert_eq!(parse_hotkey("  ").unwrap(), None);
        assert!(parse_hotkey("Z").is_err(), "bare letter must be rejected");
        assert!(parse_hotkey("Ctrl+").is_err(), "trailing plus must be rejected");
        assert!(parse_hotkey("Ctrl+Shift").is_err(), "modifiers only must be rejected");

        #[cfg(target_os = "windows")]
        if let Ok(dir) = std::env::var("HOTKEY_PREVIEW_DIR") {
            let p = std::path::PathBuf::from(dir);
            let _ = std::fs::create_dir_all(&p);
            dialog::render_preview_png(&p.join("dark_normal_150.png"), false, 144, false, None);
            dialog::render_preview_png(
                &p.join("dark_rec_err_150.png"),
                false,
                144,
                true,
                Some("撤回快捷键（Ctrl+Alt+Z）已被其他程序占用，请更换其他组合键。"),
            );
            dialog::render_preview_png(&p.join("light_normal_150.png"), true, 144, false, None);
        }
    }
}
