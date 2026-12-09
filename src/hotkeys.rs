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
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{
        CreateFontW, DeleteObject, GetDC, GetDeviceCaps, GetSysColorBrush, ReleaseDC, SetBkMode,
        CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, COLOR_BTNFACE, DEFAULT_CHARSET, DEFAULT_PITCH,
        FF_DONTCARE, FW_NORMAL, HFONT, LOGPIXELSX, OUT_DEFAULT_PRECIS, TRANSPARENT,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyState, VK_CONTROL, VK_ESCAPE, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AdjustWindowRectEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
        GetMessageW, GetSystemMetrics, IsWindow, LoadCursorW, MessageBoxW, RegisterClassExW,
        SendMessageW, SetForegroundWindow, SetWindowTextW, ShowWindow, TranslateMessage,
        BS_DEFPUSHBUTTON, BS_PUSHBUTTON, IDC_ARROW, MB_ICONWARNING, MB_OK, MSG, SM_CXSCREEN,
        SM_CYSCREEN, SW_SHOW, WM_CLOSE, WM_COMMAND, WM_CTLCOLORSTATIC, WM_DESTROY, WM_KEYDOWN,
        WM_SETFONT, WM_SYSKEYDOWN, WNDCLASSEXW, WS_CAPTION, WS_CHILD, WS_EX_DLGMODALFRAME,
        WS_EX_TOPMOST, WS_OVERLAPPED, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
    };

    const SS_CENTERIMAGE: u32 = 0x0200;

    const ID_BTN_UNDO_REC: usize = 101;
    const ID_BTN_UNDO_CLR: usize = 102;
    const ID_BTN_PAUSE_REC: usize = 103;
    const ID_BTN_PAUSE_CLR: usize = 104;
    const ID_BTN_RESET: usize = 105;
    const ID_BTN_SAVE: usize = 106;
    const ID_BTN_CANCEL: usize = 107;

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Slot {
        Undo,
        Pause,
    }

    struct DialogState {
        hwnd: HWND,
        btn_undo: HWND,
        btn_pause: HWND,
        undo_val: String,
        pause_val: String,
        recording: Option<Slot>,
        confirmed: bool,
        closed: bool,
    }

    thread_local! {
        static ACTIVE_DIALOG: RefCell<Option<DialogState>> = const { RefCell::new(None) };
    }

    fn wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn display_binding(val: &str) -> String {
        if val.trim().is_empty() {
            "未设置（点击录入）".to_string()
        } else {
            val.to_string()
        }
    }

    fn refresh_buttons(st: &DialogState) {
        let undo_text = if st.recording == Some(Slot::Undo) {
            "请按下新组合键... (Esc 取消)".to_string()
        } else {
            display_binding(&st.undo_val)
        };
        let pause_text = if st.recording == Some(Slot::Pause) {
            "请按下新组合键... (Esc 取消)".to_string()
        } else {
            display_binding(&st.pause_val)
        };
        let wu = wide_null(&undo_text);
        let wp = wide_null(&pause_text);
        unsafe {
            SetWindowTextW(st.btn_undo, wu.as_ptr());
            SetWindowTextW(st.btn_pause, wp.as_ptr());
        }
    }

    fn show_warning(parent: HWND, msg: &str) {
        let title = wide_null("快捷键设置");
        let text = wide_null(msg);
        unsafe {
            MessageBoxW(parent, text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONWARNING);
        }
    }

    unsafe extern "system" fn dlg_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_CTLCOLORSTATIC => {
                SetBkMode(wparam as _, TRANSPARENT as i32);
                GetSysColorBrush(COLOR_BTNFACE) as LRESULT
            }
            WM_COMMAND => {
                let id = wparam & 0xFFFF;
                let mut should_close = false;
                ACTIVE_DIALOG.with(|cell| {
                    let mut borrow = cell.borrow_mut();
                    let Some(st) = borrow.as_mut() else { return };
                    match id {
                        ID_BTN_UNDO_REC => {
                            st.recording = if st.recording == Some(Slot::Undo) {
                                None
                            } else {
                                Some(Slot::Undo)
                            };
                            refresh_buttons(st);
                        }
                        ID_BTN_UNDO_CLR => {
                            st.recording = None;
                            st.undo_val.clear();
                            refresh_buttons(st);
                        }
                        ID_BTN_PAUSE_REC => {
                            st.recording = if st.recording == Some(Slot::Pause) {
                                None
                            } else {
                                Some(Slot::Pause)
                            };
                            refresh_buttons(st);
                        }
                        ID_BTN_PAUSE_CLR => {
                            st.recording = None;
                            st.pause_val.clear();
                            refresh_buttons(st);
                        }
                        ID_BTN_RESET => {
                            st.recording = None;
                            st.undo_val = DEFAULT_HOTKEY_UNDO.to_string();
                            st.pause_val = DEFAULT_HOTKEY_PAUSE.to_string();
                            refresh_buttons(st);
                        }
                        ID_BTN_SAVE => {
                            st.recording = None;
                            if !st.undo_val.is_empty()
                                && !st.pause_val.is_empty()
                                && st.undo_val.eq_ignore_ascii_case(&st.pause_val)
                            {
                                show_warning(hwnd, "两个功能不能使用相同的快捷键。");
                                return;
                            }
                            st.confirmed = true;
                            should_close = true;
                        }
                        ID_BTN_CANCEL => {
                            st.recording = None;
                            st.confirmed = false;
                            should_close = true;
                        }
                        _ => {}
                    }
                });
                if should_close {
                    DestroyWindow(hwnd);
                }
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

    fn create_child(
        class: &str,
        text: &str,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: HWND,
        id: usize,
        hinst: *mut core::ffi::c_void,
        font: HFONT,
    ) -> HWND {
        let wc = wide_null(class);
        let wt = wide_null(text);
        unsafe {
            let child = CreateWindowExW(
                0,
                wc.as_ptr(),
                wt.as_ptr(),
                WS_CHILD | WS_VISIBLE | style,
                x,
                y,
                w,
                h,
                parent,
                id as _,
                hinst,
                null(),
            );
            if !child.is_null() && !font.is_null() {
                SendMessageW(child, WM_SETFONT, font as WPARAM, 1);
            }
            child
        }
    }

    /// Open a lightweight native Win32 hotkey recorder dialog on the main UI thread.
    /// Calls `try_apply` when user clicks Save so hotkey conflicts are caught before closing.
    pub fn show_hotkey_dialog<F>(
        current_undo: &str,
        current_pause: &str,
        mut try_apply: F,
    ) -> Option<HotkeyDialogResult>
    where
        F: FnMut(Option<HotkeySpec>, Option<HotkeySpec>) -> Result<(), String>,
    {
        // Prevent duplicate open dialog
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

        let mut cur_undo = current_undo.to_string();
        let mut cur_pause = current_pause.to_string();

        loop {
            let result = run_dialog_once(&cur_undo, &cur_pause)?;
            let parsed_undo = match parse_hotkey(&result.hotkey_undo) {
                Ok(v) => v,
                Err(err) => {
                    show_warning(null_mut(), &err);
                    cur_undo = result.hotkey_undo;
                    cur_pause = result.hotkey_pause;
                    continue;
                }
            };
            let parsed_pause = match parse_hotkey(&result.hotkey_pause) {
                Ok(v) => v,
                Err(err) => {
                    show_warning(null_mut(), &err);
                    cur_undo = result.hotkey_undo;
                    cur_pause = result.hotkey_pause;
                    continue;
                }
            };

            match try_apply(parsed_pause, parsed_undo) {
                Ok(()) => return Some(result),
                Err(conflict_msg) => {
                    show_warning(null_mut(), &conflict_msg);
                    cur_undo = result.hotkey_undo;
                    cur_pause = result.hotkey_pause;
                }
            }
        }
    }

    fn run_dialog_once(initial_undo: &str, initial_pause: &str) -> Option<HotkeyDialogResult> {
        unsafe {
            let hinst = GetModuleHandleW(null());
            let cls_name = wide_null("UIPrivacyRedactHotkeyDlg");
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: 0,
                lpfnWndProc: Some(dlg_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinst,
                hIcon: null_mut(),
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                hbrBackground: GetSysColorBrush(COLOR_BTNFACE),
                lpszMenuName: null(),
                lpszClassName: cls_name.as_ptr(),
                hIconSm: null_mut(),
            };
            RegisterClassExW(&wc);

            let dpi = {
                let hdc = GetDC(null_mut());
                let val = if !hdc.is_null() {
                    let d = GetDeviceCaps(hdc, LOGPIXELSX as i32);
                    ReleaseDC(null_mut(), hdc);
                    if d > 0 { d } else { 96 }
                } else {
                    96
                };
                val
            };
            let sc = |v: i32| ((v as f64) * (dpi as f64) / 96.0).round() as i32;

            let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU;
            let ex_style = WS_EX_TOPMOST | WS_EX_DLGMODALFRAME;
            let mut wr = RECT {
                left: 0,
                top: 0,
                right: sc(460),
                bottom: sc(208),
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

            let font_face = wide_null("Microsoft YaHei UI");
            let font = CreateFontW(
                -sc(14),
                0,
                0,
                0,
                FW_NORMAL as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                OUT_DEFAULT_PRECIS as u32,
                CLIP_DEFAULT_PRECIS as u32,
                CLEARTYPE_QUALITY as u32,
                (DEFAULT_PITCH | FF_DONTCARE) as u32,
                font_face.as_ptr(),
            );

            // Row 1: Undo / Toggle redaction (symmetric 20px left/right margins)
            create_child(
                "STATIC",
                "撤回/恢复打码：",
                SS_CENTERIMAGE,
                sc(20),
                sc(22),
                sc(118),
                sc(30),
                hwnd,
                0,
                hinst,
                font,
            );
            let btn_undo = create_child(
                "BUTTON",
                &display_binding(initial_undo),
                WS_TABSTOP | BS_PUSHBUTTON as u32,
                sc(142),
                sc(22),
                sc(230),
                sc(30),
                hwnd,
                ID_BTN_UNDO_REC,
                hinst,
                font,
            );
            create_child(
                "BUTTON",
                "清除",
                WS_TABSTOP | BS_PUSHBUTTON as u32,
                sc(380),
                sc(22),
                sc(60),
                sc(30),
                hwnd,
                ID_BTN_UNDO_CLR,
                hinst,
                font,
            );

            // Row 2: Pause / Resume
            create_child(
                "STATIC",
                "暂停/恢复打码：",
                SS_CENTERIMAGE,
                sc(20),
                sc(64),
                sc(118),
                sc(30),
                hwnd,
                0,
                hinst,
                font,
            );
            let btn_pause = create_child(
                "BUTTON",
                &display_binding(initial_pause),
                WS_TABSTOP | BS_PUSHBUTTON as u32,
                sc(142),
                sc(64),
                sc(230),
                sc(30),
                hwnd,
                ID_BTN_PAUSE_REC,
                hinst,
                font,
            );
            create_child(
                "BUTTON",
                "清除",
                WS_TABSTOP | BS_PUSHBUTTON as u32,
                sc(380),
                sc(64),
                sc(60),
                sc(30),
                hwnd,
                ID_BTN_PAUSE_CLR,
                hinst,
                font,
            );

            // Hint (generous 2-line height so text never clips at any DPI)
            create_child(
                "STATIC",
                "点击按钮后按下新组合键；Ctrl+Z 透传不抢占软件撤销，连按两次恢复打码。",
                0,
                sc(20),
                sc(108),
                sc(420),
                sc(40),
                hwnd,
                0,
                hinst,
                font,
            );

            // Bottom action buttons (aligned flush with x=20 left and x=440 right)
            create_child(
                "BUTTON",
                "恢复默认",
                WS_TABSTOP | BS_PUSHBUTTON as u32,
                sc(20),
                sc(158),
                sc(92),
                sc(30),
                hwnd,
                ID_BTN_RESET,
                hinst,
                font,
            );
            create_child(
                "BUTTON",
                "保存",
                WS_TABSTOP | BS_DEFPUSHBUTTON as u32,
                sc(256),
                sc(158),
                sc(88),
                sc(30),
                hwnd,
                ID_BTN_SAVE,
                hinst,
                font,
            );
            create_child(
                "BUTTON",
                "取消",
                WS_TABSTOP | BS_PUSHBUTTON as u32,
                sc(352),
                sc(158),
                sc(88),
                sc(30),
                hwnd,
                ID_BTN_CANCEL,
                hinst,
                font,
            );

            ACTIVE_DIALOG.with(|cell| {
                *cell.borrow_mut() = Some(DialogState {
                    hwnd,
                    btn_undo,
                    btn_pause,
                    undo_val: initial_undo.to_string(),
                    pause_val: initial_pause.to_string(),
                    recording: None,
                    confirmed: false,
                    closed: false,
                });
            });

            ShowWindow(hwnd, SW_SHOW);
            SetForegroundWindow(hwnd);

            let mut msg: MSG = std::mem::zeroed();
            while IsWindow(hwnd) != 0 {
                let r = GetMessageW(&mut msg, null_mut(), 0, 0);
                if r <= 0 {
                    break;
                }

                // Intercept keyboard input globally for this dialog while recording a hotkey
                let recording_slot = ACTIVE_DIALOG.with(|c| c.borrow().as_ref().and_then(|s| s.recording));
                if let Some(slot) = recording_slot {
                    if msg.message == WM_KEYDOWN || msg.message == WM_SYSKEYDOWN {
                        let vk = msg.wParam as u32;
                        if vk == VK_ESCAPE as u32 {
                            ACTIVE_DIALOG.with(|c| {
                                if let Some(st) = c.borrow_mut().as_mut() {
                                    st.recording = None;
                                    refresh_buttons(st);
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
                                    refresh_buttons(st);
                                }
                            });
                        }
                        continue;
                    }
                }

                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            if !font.is_null() {
                DeleteObject(font as _);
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
    }
}
