use anyhow::{anyhow, Context, Result};
use image::codecs::png::{CompressionType, FilterType as PngFilterType, PngEncoder};
use image::{ExtendedColorType, ImageEncoder, ImageFormat, RgbImage};

use crate::hotkeys::{is_passthrough_editing_shortcut, HotkeySpec};

#[derive(Debug, Clone, Copy, Default)]
pub struct HotkeyStatus {
    pub pause: bool,
    pub restore: bool,
}

#[derive(Debug, Clone)]
pub enum AppEvent {
    ClipboardUpdate { seq: u32 },
    HotkeyPause,
    HotkeyRestore { require_active_clipboard: bool },
    Menu(String),
}

fn dib_layout(w: u32, h: u32) -> Result<(usize, usize, usize, usize)> {
    if w == 0 || h == 0 {
        return Err(anyhow!("Cannot encode empty image as CF_DIB"));
    }
    let w_usize = w as usize;
    let h_usize = h as usize;
    let row_bytes = w_usize
        .checked_mul(3)
        .ok_or_else(|| anyhow!("Image width overflow"))?;
    let stride = (row_bytes + 3) & !3;
    let image_size = stride
        .checked_mul(h_usize)
        .ok_or_else(|| anyhow!("Image size overflow"))?;
    let total = 40usize
        .checked_add(image_size)
        .ok_or_else(|| anyhow!("CF_DIB buffer size overflow"))?;
    Ok((row_bytes, stride, image_size, total))
}

/// Write a 24-bit bottom-up `CF_DIB` (`BITMAPINFOHEADER` + BGR rows) directly into a
/// pre-allocated destination slice (shared by `encode_dib_bytes` and zero-copy Win32 `GlobalAlloc`).
pub fn write_dib_into_slice(img: &RgbImage, dst: &mut [u8]) -> Result<()> {
    let (w, h) = img.dimensions();
    let (row_bytes, stride, image_size, total) = dib_layout(w, h)?;
    if dst.len() < total {
        return Err(anyhow!(
            "CF_DIB destination buffer too small ({} < {total})",
            dst.len()
        ));
    }

    // BITMAPINFOHEADER (40 bytes)
    dst[0..4].copy_from_slice(&40u32.to_le_bytes()); // biSize
    dst[4..8].copy_from_slice(&(w as i32).to_le_bytes()); // biWidth
    dst[8..12].copy_from_slice(&(h as i32).to_le_bytes()); // biHeight (>0 = bottom-up)
    dst[12..14].copy_from_slice(&1u16.to_le_bytes()); // biPlanes
    dst[14..16].copy_from_slice(&24u16.to_le_bytes()); // biBitCount
    dst[16..20].copy_from_slice(&0u32.to_le_bytes()); // biCompression (BI_RGB)
    dst[20..24].copy_from_slice(&(image_size as u32).to_le_bytes()); // biSizeImage
    dst[24..28].copy_from_slice(&0i32.to_le_bytes()); // biXPelsPerMeter
    dst[28..32].copy_from_slice(&0i32.to_le_bytes()); // biYPelsPerMeter
    dst[32..36].copy_from_slice(&0u32.to_le_bytes()); // biClrUsed
    dst[36..40].copy_from_slice(&0u32.to_le_bytes()); // biClrImportant

    let raw = img.as_raw();
    let h_usize = h as usize;
    let pad = stride - row_bytes;
    let mut out_off = 40usize;
    for y in (0..h_usize).rev() {
        let src_row = &raw[y * row_bytes..(y + 1) * row_bytes];
        let dst_row = &mut dst[out_off..out_off + stride];
        for (src_px, dst_px) in src_row.chunks_exact(3).zip(dst_row[..row_bytes].chunks_exact_mut(3))
        {
            dst_px[0] = src_px[2]; // B
            dst_px[1] = src_px[1]; // G
            dst_px[2] = src_px[0]; // R
        }
        if pad > 0 {
            dst_row[row_bytes..stride].fill(0);
        }
        out_off += stride;
    }
    Ok(())
}

/// Encode RGB image as Win32 24-bit bottom-up `CF_DIB` payload in a single allocation.
pub fn encode_dib_bytes(img: &RgbImage) -> Result<Vec<u8>> {
    let (w, h) = img.dimensions();
    let (_, _, _, total) = dib_layout(w, h)?;
    let mut dib = vec![0u8; total];
    write_dib_into_slice(img, &mut dib)?;
    Ok(dib)
}

/// Wrap raw Win32 `CF_DIB` bytes with a valid 14-byte `BITMAPFILEHEADER`.
pub fn dib_to_bmp_bytes(dib: &[u8]) -> Result<Vec<u8>> {
    if dib.len() < 40 {
        return Err(anyhow!("CF_DIB payload too short ({} bytes)", dib.len()));
    }
    let bi_size = u32::from_le_bytes([dib[0], dib[1], dib[2], dib[3]]);
    if bi_size < 40 || (bi_size as usize) > dib.len() {
        return Err(anyhow!("Unsupported DIB header size: {bi_size}"));
    }
    let bi_bit_count = u16::from_le_bytes([dib[14], dib[15]]);
    let bi_compression = u32::from_le_bytes([dib[16], dib[17], dib[18], dib[19]]);
    let bi_clr_used = u32::from_le_bytes([dib[32], dib[33], dib[34], dib[35]]);

    let extra_bytes: u32 = if bi_size == 40 && bi_compression == 3 {
        12
    } else if bi_size == 40 && bi_compression == 6 {
        16
    } else if bi_bit_count <= 8 {
        let palette_entries = if bi_clr_used > 0 {
            bi_clr_used
        } else {
            1u32 << bi_bit_count
        };
        palette_entries * 4
    } else if bi_clr_used > 0 {
        bi_clr_used * 4
    } else {
        0
    };

    let pixel_offset = 14u32.saturating_add(bi_size).saturating_add(extra_bytes);
    let file_size = 14u32.saturating_add(dib.len() as u32);

    let mut bmp = Vec::with_capacity(14 + dib.len());
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&file_size.to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes());
    bmp.extend_from_slice(&pixel_offset.to_le_bytes());
    bmp.extend_from_slice(dib);
    Ok(bmp)
}

/// Fast PNG encoding (`CompressionType::Fast` + `NoFilter`): ~2x faster than `Sub` filter on
/// 2.5K/4K screenshots while keeping clipboard/undo buffers compact.
pub fn encode_png_bytes(img: &RgbImage) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity((img.width() as usize * img.height() as usize) / 2);
    let encoder =
        PngEncoder::new_with_quality(&mut out, CompressionType::Fast, PngFilterType::NoFilter);
    encoder
        .write_image(img.as_raw(), img.width(), img.height(), ExtendedColorType::Rgb8)
        .context("Failed to encode PNG")?;
    Ok(out)
}

pub fn decode_dib_image(dib: &[u8]) -> Result<RgbImage> {
    let bmp = dib_to_bmp_bytes(dib)?;
    let dyn_img = image::load_from_memory_with_format(&bmp, ImageFormat::Bmp)
        .context("Failed to decode CF_DIB BMP payload")?;
    Ok(dyn_img.to_rgb8())
}

#[cfg(target_os = "windows")]
mod platform {
    use super::*;
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
    use std::sync::mpsc::Sender;
    use std::sync::{Arc, Mutex, OnceLock};
    use std::thread;
    use std::time::{Duration, Instant};

    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, GlobalFree, ERROR_ALREADY_EXISTS, HANDLE, HWND, LPARAM,
        LRESULT, WPARAM,
    };
    use windows_sys::Win32::System::DataExchange::{
        AddClipboardFormatListener, CloseClipboard, EmptyClipboard, GetClipboardData,
        GetClipboardSequenceNumber, IsClipboardFormatAvailable, OpenClipboard,
        RegisterClipboardFormatW, RemoveClipboardFormatListener, SetClipboardData,
    };
    use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Memory::{
        GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE,
    };
    use windows_sys::Win32::System::Registry::{
        RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD,
    };
    use windows_sys::Win32::System::Threading::{
        CreateMutexW, GetCurrentProcess, OpenProcess, SetProcessWorkingSetSize,
        PROCESS_QUERY_INFORMATION,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, MapVirtualKeyW, RegisterHotKey, SendInput, UnregisterHotKey, INPUT,
        INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, VK_CONTROL, VK_LWIN,
        VK_MENU, VK_RWIN, VK_SHIFT,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
        GetForegroundWindow, GetMessageW, GetWindowThreadProcessId, PostMessageW, PostQuitMessage,
        RegisterClassExW, SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, HHOOK,
        KBDLLHOOKSTRUCT, LLKHF_INJECTED, MB_OK, MSG, WH_KEYBOARD_LL, WM_APP, WM_CLIPBOARDUPDATE,
        WM_CLOSE, WM_DESTROY, WM_HOTKEY, WM_KEYDOWN, WM_KEYUP, WM_SETTINGCHANGE, WM_SYSKEYDOWN,
        WM_SYSKEYUP, WNDCLASSEXW, WS_EX_TOOLWINDOW,
    };

    const CF_DIB: u32 = 8;
    const CF_DIBV5: u32 = 17;
    const VK_V: u16 = 0x56;
    const OPEN_RETRIES: usize = 12;
    const RETRY_DELAY_MS: u64 = 25;
    /// Hard upper bound for deferring an in-flight `Ctrl+V` so it can never get stuck.
    const IN_FLIGHT_MAX_MS: u64 = 2500;

    const HOTKEY_ID_PAUSE: i32 = 1;
    const HOTKEY_ID_RESTORE: i32 = 2;

    const WM_APP_REFRESH_TRAY: u32 = WM_APP + 1;
    const WM_APP_OPEN_HOTKEYS: u32 = WM_APP + 2;
    const WM_APP_SHOW_TOAST: u32 = WM_APP + 3;

    fn wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Ask Windows to trim idle pages from the process working set after unloading ONNX sessions.
    pub fn trim_process_memory() {
        unsafe {
            let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
        }
    }

    /// Detect whether the Windows taskbar uses Light theme (`SystemUsesLightTheme == 1`).
    pub fn is_system_light_taskbar() -> bool {
        let subkey = wide_null("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
        let value_name = wide_null("SystemUsesLightTheme");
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

    /// Process-wide Windows named mutex preventing duplicate tray instances.
    pub struct SingleInstanceGuard {
        handle: HANDLE,
    }

    impl SingleInstanceGuard {
        pub fn acquire(name: &str) -> Result<Option<Self>> {
            let wname = wide_null(name);
            let handle = unsafe { CreateMutexW(null(), 1, wname.as_ptr()) };
            if handle.is_null() {
                return Err(anyhow!("CreateMutexW failed"));
            }
            if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
                unsafe {
                    CloseHandle(handle);
                }
                return Ok(None);
            }
            Ok(Some(Self { handle }))
        }
    }

    impl Drop for SingleInstanceGuard {
        fn drop(&mut self) {
            if !self.handle.is_null() {
                unsafe {
                    CloseHandle(self.handle);
                }
            }
        }
    }

    fn png_format_id() -> u32 {
        static CF_PNG: OnceLock<u32> = OnceLock::new();
        *CF_PNG.get_or_init(|| {
            let name = wide_null("PNG");
            unsafe { RegisterClipboardFormatW(name.as_ptr()) }
        })
    }

    fn clipboard_history_format_id() -> u32 {
        static CF_HIST: OnceLock<u32> = OnceLock::new();
        *CF_HIST.get_or_init(|| {
            let name = wide_null("CanIncludeInClipboardHistory");
            unsafe { RegisterClipboardFormatW(name.as_ptr()) }
        })
    }

    fn clipboard_cloud_format_id() -> u32 {
        static CF_CLOUD: OnceLock<u32> = OnceLock::new();
        *CF_CLOUD.get_or_init(|| {
            let name = wide_null("CanUploadClipboardDataToCloud");
            unsafe { RegisterClipboardFormatW(name.as_ptr()) }
        })
    }

    struct ClipboardLock;

    impl ClipboardLock {
        fn open_with_retry() -> Result<Self> {
            for attempt in 0..OPEN_RETRIES {
                if unsafe { OpenClipboard(null_mut()) } != 0 {
                    return Ok(Self);
                }
                if attempt + 1 < OPEN_RETRIES {
                    thread::sleep(Duration::from_millis(RETRY_DELAY_MS));
                }
            }
            Err(anyhow!("Win32 OpenClipboard failed after retries"))
        }
    }

    impl Drop for ClipboardLock {
        fn drop(&mut self) {
            unsafe {
                CloseClipboard();
            }
        }
    }

    pub fn get_clipboard_sequence() -> u32 {
        unsafe { GetClipboardSequenceNumber() }
    }

    pub fn play_notify_beep() {
        unsafe {
            MessageBeep(MB_OK);
        }
    }

    /// Directly read `PNG`, `CF_DIB`, or `CF_DIBV5` via Win32 API, avoiding `CF_HDROP` shadowing.
    /// When the clipboard already holds `PNG`, also returns those raw PNG bytes so the caller
    /// does not need to re-encode the original screenshot.
    pub fn read_clipboard_image_with_png() -> Result<Option<(RgbImage, Option<Vec<u8>>)>> {
        let cf_png = png_format_id();
        let has_png = cf_png != 0 && unsafe { IsClipboardFormatAvailable(cf_png) } != 0;
        let has_dib = unsafe { IsClipboardFormatAvailable(CF_DIB) } != 0;
        let has_dibv5 = unsafe { IsClipboardFormatAvailable(CF_DIBV5) } != 0;
        if !has_png && !has_dib && !has_dibv5 {
            return Ok(None);
        }

        enum RawPayload {
            Png(Vec<u8>),
            Dib(Vec<u8>),
        }

        let payload = {
            let _lock = ClipboardLock::open_with_retry()?;
            let mut found = None;

            let candidates: &[(u32, bool)] = &[(cf_png, true), (CF_DIB, false), (CF_DIBV5, false)];
            for &(fmt, is_png) in candidates {
                if fmt == 0 || unsafe { IsClipboardFormatAvailable(fmt) } == 0 {
                    continue;
                }
                let hmem = unsafe { GetClipboardData(fmt) };
                if hmem.is_null() {
                    continue;
                }
                let size = unsafe { GlobalSize(hmem) };
                if size == 0 {
                    continue;
                }
                let ptr = unsafe { GlobalLock(hmem) };
                if ptr.is_null() {
                    continue;
                }
                let bytes = unsafe { std::slice::from_raw_parts(ptr as *const u8, size).to_vec() };
                unsafe {
                    GlobalUnlock(hmem);
                }
                found = Some(if is_png {
                    RawPayload::Png(bytes)
                } else {
                    RawPayload::Dib(bytes)
                });
                break;
            }
            found
        };

        match payload {
            None => Ok(None),
            Some(RawPayload::Png(bytes)) => {
                let img = image::load_from_memory_with_format(&bytes, ImageFormat::Png)
                    .context("Failed to decode clipboard PNG")?;
                Ok(Some((img.to_rgb8(), Some(bytes))))
            }
            Some(RawPayload::Dib(bytes)) => Ok(Some((decode_dib_image(&bytes)?, None))),
        }
    }

    pub fn read_clipboard_image() -> Result<Option<RgbImage>> {
        Ok(read_clipboard_image_with_png()?.map(|(img, _)| img))
    }

    struct GlobalGuard(*mut c_void);

    impl GlobalGuard {
        fn into_raw(mut self) -> *mut c_void {
            let h = self.0;
            self.0 = null_mut();
            h
        }
    }

    impl Drop for GlobalGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    GlobalFree(self.0);
                }
                self.0 = null_mut();
            }
        }
    }

    fn alloc_global(payload: &[u8]) -> Result<*mut c_void> {
        let hmem = unsafe { GlobalAlloc(GMEM_MOVEABLE, payload.len()) };
        if hmem.is_null() {
            return Err(anyhow!("Win32 GlobalAlloc failed"));
        }
        let guard = GlobalGuard(hmem);
        let ptr = unsafe { GlobalLock(hmem) };
        if ptr.is_null() {
            return Err(anyhow!("Win32 GlobalLock failed"));
        }
        unsafe {
            std::ptr::copy_nonoverlapping(payload.as_ptr(), ptr as *mut u8, payload.len());
            GlobalUnlock(hmem);
        }
        Ok(guard.into_raw())
    }

    /// Encode `CF_DIB` directly into a Win32 `GlobalAlloc` block, eliminating the 25 MB
    /// intermediate `Vec<u8>` copy on 4K (`3840x2160`) clipboard writes.
    fn alloc_dib_global(img: &RgbImage) -> Result<GlobalGuard> {
        let (w, h) = img.dimensions();
        let (_, _, _, total) = dib_layout(w, h)?;
        let hmem = unsafe { GlobalAlloc(GMEM_MOVEABLE, total) };
        if hmem.is_null() {
            return Err(anyhow!("Win32 GlobalAlloc(CF_DIB) failed"));
        }
        let guard = GlobalGuard(hmem);
        let ptr = unsafe { GlobalLock(hmem) };
        if ptr.is_null() {
            return Err(anyhow!("Win32 GlobalLock(CF_DIB) failed"));
        }
        let res = {
            let dst = unsafe { std::slice::from_raw_parts_mut(ptr as *mut u8, total) };
            write_dib_into_slice(img, dst)
        };
        unsafe {
            GlobalUnlock(hmem);
        }
        res?;
        Ok(guard)
    }

    /// Write both `CF_DIB` and `PNG` atomically in one `OpenClipboard` / `EmptyClipboard` transaction.
    /// Encodes `CF_DIB` straight into `GlobalAlloc` (zero intermediate `Vec<u8>`) and reuses
    /// `pre_encoded_png` when provided (zero duplicate PNG encode on undo toggle).
    pub fn write_clipboard_image_with_png(
        img: &RgbImage,
        pre_encoded_png: Option<&[u8]>,
        exclude_history: bool,
    ) -> Result<(u32, Vec<u8>)> {
        let dib_guard = alloc_dib_global(img)?;
        let owned_png = if pre_encoded_png.is_some() {
            Vec::new()
        } else {
            encode_png_bytes(img)?
        };
        let png_slice: &[u8] = pre_encoded_png.unwrap_or(&owned_png);
        let cf_png = png_format_id();

        let final_seq = {
            let _own = OwnWriteGuard::enter();
            {
                let _lock = ClipboardLock::open_with_retry()?;
                if unsafe { EmptyClipboard() } == 0 {
                    return Err(anyhow!("Win32 EmptyClipboard failed"));
                }

                let h_dib = dib_guard.into_raw();
                if unsafe { SetClipboardData(CF_DIB, h_dib) }.is_null() {
                    unsafe {
                        GlobalFree(h_dib);
                    }
                    return Err(anyhow!("Win32 SetClipboardData(CF_DIB) failed"));
                }

                if cf_png != 0 {
                    let h_png = alloc_global(png_slice)?;
                    if unsafe { SetClipboardData(cf_png, h_png) }.is_null() {
                        unsafe {
                            GlobalFree(h_png);
                        }
                        return Err(anyhow!("Win32 SetClipboardData(PNG) failed"));
                    }
                }

                if exclude_history {
                    let zero_dword = 0u32.to_le_bytes();
                    for fmt in [clipboard_history_format_id(), clipboard_cloud_format_id()] {
                        if fmt != 0 {
                            if let Ok(h_flag) = alloc_global(&zero_dword) {
                                if unsafe { SetClipboardData(fmt, h_flag) }.is_null() {
                                    unsafe {
                                        GlobalFree(h_flag);
                                    }
                                }
                            }
                        }
                    }
                }

                // Record sequence BEFORE CloseClipboard() fires WM_CLIPBOARDUPDATE
                LAST_OWN_SEQ.store(get_clipboard_sequence(), Ordering::Release);
            }
            // Refresh sequence AFTER CloseClipboard() and BEFORE OWN_WRITE_ACTIVE clears
            let seq = get_clipboard_sequence();
            LAST_OWN_SEQ.store(seq, Ordering::Release);
            seq
        };

        Ok((final_seq, owned_png))
    }

    pub fn write_clipboard_image_with_options(
        img: &RgbImage,
        exclude_history: bool,
    ) -> Result<u32> {
        let (seq, _) = write_clipboard_image_with_png(img, None, exclude_history)?;
        Ok(seq)
    }

    pub fn write_clipboard_image(img: &RgbImage) -> Result<u32> {
        write_clipboard_image_with_options(img, false)
    }

    static EVENT_TX: OnceLock<Arc<Mutex<Option<Sender<AppEvent>>>>> = OnceLock::new();
    static PENDING_TOAST: Mutex<Option<String>> = Mutex::new(None);
    static PASSTHROUGH_UNDO: Mutex<Option<HotkeySpec>> = Mutex::new(None);
    static PASSTHROUGH_PAUSE: Mutex<Option<HotkeySpec>> = Mutex::new(None);
    static UNDO_HELD: AtomicBool = AtomicBool::new(false);
    static PAUSE_HELD: AtomicBool = AtomicBool::new(false);
    static LL_HOOK: AtomicUsize = AtomicUsize::new(0);

    // Zero-race in-flight paste guard state:
    // If a user hits `Ctrl+V` during the brief window while a fresh screenshot is still being
    // inferred/redacted, we defer that single `Ctrl+V` and replay it the instant redaction writes
    // back to the clipboard (or finishes clean), preventing premature unredacted pastes.
    static WATCHER_ACTIVE: AtomicBool = AtomicBool::new(false);
    static OWN_WRITE_ACTIVE: AtomicBool = AtomicBool::new(false);
    static LAST_OWN_SEQ: AtomicU32 = AtomicU32::new(0);
    static IN_FLIGHT_SEQ: AtomicU32 = AtomicU32::new(0);
    static IN_FLIGHT_START_MS: AtomicU64 = AtomicU64::new(0);
    static DEFERRED_PASTE_HWND: AtomicUsize = AtomicUsize::new(0);
    static SWALLOWED_V_DOWN: AtomicBool = AtomicBool::new(false);

    fn monotonic_ms() -> u64 {
        static EPOCH: OnceLock<Instant> = OnceLock::new();
        EPOCH.get_or_init(Instant::now).elapsed().as_millis() as u64
    }

    struct OwnWriteGuard;
    impl OwnWriteGuard {
        fn enter() -> Self {
            OWN_WRITE_ACTIVE.store(true, Ordering::SeqCst);
            Self
        }
    }
    impl Drop for OwnWriteGuard {
        fn drop(&mut self) {
            OWN_WRITE_ACTIVE.store(false, Ordering::SeqCst);
        }
    }

    fn clipboard_has_image_fast() -> bool {
        let cf_png = png_format_id();
        unsafe {
            IsClipboardFormatAvailable(CF_DIB) != 0
                || IsClipboardFormatAvailable(CF_DIBV5) != 0
                || (cf_png != 0 && IsClipboardFormatAvailable(cf_png) != 0)
        }
    }

    fn is_redaction_in_flight() -> bool {
        if IN_FLIGHT_SEQ.load(Ordering::Acquire) == 0 {
            return false;
        }
        let start = IN_FLIGHT_START_MS.load(Ordering::Acquire);
        monotonic_ms().saturating_sub(start) < IN_FLIGHT_MAX_MS
    }

    /// Check UIPI accessibility: if the foreground window runs elevated above us, `SendInput`
    /// would be blocked by Windows UIPI, so we must NOT swallow its `Ctrl+V`.
    unsafe fn can_send_input_to_hwnd(hwnd: HWND) -> bool {
        if hwnd.is_null() {
            return false;
        }
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0 {
            return false;
        }
        let hproc = OpenProcess(PROCESS_QUERY_INFORMATION, 0, pid);
        if hproc.is_null() {
            return false;
        }
        CloseHandle(hproc);
        true
    }

    unsafe fn replay_ctrl_v() {
        // Abort if user already started pressing another modifier chord
        if async_key_down(VK_MENU)
            || async_key_down(VK_SHIFT)
            || async_key_down(VK_LWIN)
            || async_key_down(VK_RWIN)
        {
            return;
        }
        let ctrl_held = async_key_down(VK_CONTROL);
        let make_kb = |vk: u16, key_up: bool| -> INPUT {
            let mut inp: INPUT = std::mem::zeroed();
            inp.r#type = INPUT_KEYBOARD;
            inp.Anonymous.ki = KEYBDINPUT {
                wVk: vk,
                wScan: MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) as u16,
                dwFlags: if key_up { KEYEVENTF_KEYUP } else { 0 },
                time: 0,
                dwExtraInfo: 0,
            };
            inp
        };
        if ctrl_held {
            let inputs = [make_kb(VK_V, false), make_kb(VK_V, true)];
            SendInput(
                inputs.len() as u32,
                inputs.as_ptr(),
                std::mem::size_of::<INPUT>() as i32,
            );
        } else {
            let inputs = [
                make_kb(VK_CONTROL, false),
                make_kb(VK_V, false),
                make_kb(VK_V, true),
                make_kb(VK_CONTROL, true),
            ];
            SendInput(
                inputs.len() as u32,
                inputs.as_ptr(),
                std::mem::size_of::<INPUT>() as i32,
            );
        }
    }

    /// Enable/disable the in-flight `Ctrl+V` paste guard (active only when models are ready and not paused).
    pub fn set_paste_guard_enabled(enabled: bool) {
        WATCHER_ACTIVE.store(enabled, Ordering::Release);
        if !enabled {
            IN_FLIGHT_SEQ.store(0, Ordering::Release);
            IN_FLIGHT_START_MS.store(0, Ordering::Release);
            DEFERRED_PASTE_HWND.store(0, Ordering::Release);
            SWALLOWED_V_DOWN.store(false, Ordering::SeqCst);
        }
    }

    /// Clear in-flight state for `seq` (or any older coalesced sequence) and immediately replay a
    /// deferred `Ctrl+V` if the user pressed paste in the same foreground window while redaction
    /// was still running.
    pub fn finish_clipboard_inflight(seq: u32) {
        if seq == 0 {
            return;
        }
        let cur = IN_FLIGHT_SEQ.load(Ordering::Acquire);
        if cur != 0 && (seq.wrapping_sub(cur) as i32) >= 0 {
            if IN_FLIGHT_SEQ
                .compare_exchange(cur, 0, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                IN_FLIGHT_START_MS.store(0, Ordering::Release);
                let target_hwnd = DEFERRED_PASTE_HWND.swap(0, Ordering::AcqRel);
                if target_hwnd != 0 {
                    unsafe {
                        if GetForegroundWindow() as usize == target_hwnd {
                            replay_ctrl_v();
                        }
                    }
                }
            }
        }
    }

    fn async_key_down(vk: u16) -> bool {
        unsafe { (GetAsyncKeyState(vk as i32) as u16 & 0x8000) != 0 }
    }

    fn modifiers_match(spec: HotkeySpec) -> bool {
        let ctrl = async_key_down(VK_CONTROL);
        let alt = async_key_down(VK_MENU);
        let shift = async_key_down(VK_SHIFT);
        let win = async_key_down(VK_LWIN) || async_key_down(VK_RWIN);
        ctrl == spec.ctrl && alt == spec.alt && shift == spec.shift && win == spec.win
    }

    /// Low-level keyboard hook serving two purposes:
    /// 1. Non-swallowing pass-through observer for editing shortcuts like `Ctrl+Z` (undo redaction).
    /// 2. Zero-race in-flight `Ctrl+V` guard: if the user hits `Ctrl+V` during the brief window
    ///    while a fresh screenshot is still being redacted, defer and replay it once written back.
    unsafe extern "system" fn ll_keyboard_proc(
        ncode: i32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if ncode >= 0 && lparam != 0 {
            let kb = &*(lparam as *const KBDLLHOOKSTRUCT);
            let vk = kb.vkCode;
            let msg = wparam as u32;
            let injected = (kb.flags & LLKHF_INJECTED) != 0;

            if msg == WM_KEYUP || msg == WM_SYSKEYUP {
                if !injected
                    && vk == VK_V as u32
                    && SWALLOWED_V_DOWN.swap(false, Ordering::SeqCst)
                {
                    return 1;
                }
                let is_mod = crate::hotkeys::is_modifier_vk(vk);
                if let Ok(guard) = PASSTHROUGH_UNDO.try_lock() {
                    if is_mod || guard.map(|s| s.vk == vk).unwrap_or(false) {
                        UNDO_HELD.store(false, Ordering::SeqCst);
                    }
                }
                if let Ok(guard) = PASSTHROUGH_PAUSE.try_lock() {
                    if is_mod || guard.map(|s| s.vk == vk).unwrap_or(false) {
                        PAUSE_HELD.store(false, Ordering::SeqCst);
                    }
                }
            } else if msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN {
                if !injected
                    && vk == VK_V as u32
                    && async_key_down(VK_CONTROL)
                    && !async_key_down(VK_MENU)
                    && !async_key_down(VK_SHIFT)
                    && !(async_key_down(VK_LWIN) || async_key_down(VK_RWIN))
                    && is_redaction_in_flight()
                {
                    let fg = GetForegroundWindow();
                    if !fg.is_null() && can_send_input_to_hwnd(fg) {
                        DEFERRED_PASTE_HWND.store(fg as usize, Ordering::Release);
                        SWALLOWED_V_DOWN.store(true, Ordering::SeqCst);
                        return 1;
                    }
                }
                if let Ok(guard) = PASSTHROUGH_UNDO.try_lock() {
                    if let Some(spec) = *guard {
                        if vk == spec.vk && modifiers_match(spec) && !UNDO_HELD.swap(true, Ordering::SeqCst) {
                            if let Some(slot) = EVENT_TX.get() {
                                if let Ok(tx_guard) = slot.try_lock() {
                                    if let Some(tx) = tx_guard.as_ref() {
                                        let _ = tx.send(AppEvent::HotkeyRestore {
                                            require_active_clipboard: true,
                                        });
                                    }
                                }
                            }
                        }
                    }
                }
                if let Ok(guard) = PASSTHROUGH_PAUSE.try_lock() {
                    if let Some(spec) = *guard {
                        if vk == spec.vk && modifiers_match(spec) && !PAUSE_HELD.swap(true, Ordering::SeqCst) {
                            if let Some(slot) = EVENT_TX.get() {
                                if let Ok(tx_guard) = slot.try_lock() {
                                    if let Some(tx) = tx_guard.as_ref() {
                                        let _ = tx.send(AppEvent::HotkeyPause);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        CallNextHookEx(null_mut(), ncode, wparam, lparam)
    }

    fn uninstall_ll_hook() {
        let raw = LL_HOOK.swap(0, Ordering::SeqCst);
        if raw != 0 {
            unsafe {
                UnhookWindowsHookEx(raw as HHOOK);
            }
        }
        UNDO_HELD.store(false, Ordering::SeqCst);
        PAUSE_HELD.store(false, Ordering::SeqCst);
        SWALLOWED_V_DOWN.store(false, Ordering::SeqCst);
    }

    fn ensure_ll_hook_installed() -> bool {
        if LL_HOOK.load(Ordering::SeqCst) != 0 {
            return true;
        }
        unsafe {
            let hmod = GetModuleHandleW(null());
            let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(ll_keyboard_proc), hmod, 0);
            if hook.is_null() {
                false
            } else {
                LL_HOOK.store(hook as usize, Ordering::SeqCst);
                true
            }
        }
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_CLIPBOARDUPDATE => {
                let seq = GetClipboardSequenceNumber();
                if WATCHER_ACTIVE.load(Ordering::Acquire)
                    && !OWN_WRITE_ACTIVE.load(Ordering::Acquire)
                    && seq != 0
                    && seq != LAST_OWN_SEQ.load(Ordering::Acquire)
                {
                    if clipboard_has_image_fast() {
                        IN_FLIGHT_SEQ.store(seq, Ordering::Release);
                        IN_FLIGHT_START_MS.store(monotonic_ms(), Ordering::Release);
                    } else {
                        IN_FLIGHT_SEQ.store(0, Ordering::Release);
                        IN_FLIGHT_START_MS.store(0, Ordering::Release);
                        DEFERRED_PASTE_HWND.store(0, Ordering::Release);
                    }
                }
                if let Some(slot) = EVENT_TX.get() {
                    if let Ok(guard) = slot.lock() {
                        if let Some(tx) = guard.as_ref() {
                            let _ = tx.send(AppEvent::ClipboardUpdate { seq });
                        }
                    }
                }
                0
            }
            WM_HOTKEY => {
                let ev = match wparam as i32 {
                    HOTKEY_ID_PAUSE => Some(AppEvent::HotkeyPause),
                    HOTKEY_ID_RESTORE => Some(AppEvent::HotkeyRestore {
                        require_active_clipboard: false,
                    }),
                    _ => None,
                };
                if let Some(event) = ev {
                    if let Some(slot) = EVENT_TX.get() {
                        if let Ok(guard) = slot.lock() {
                            if let Some(tx) = guard.as_ref() {
                                let _ = tx.send(event);
                            }
                        }
                    }
                }
                0
            }
            WM_SETTINGCHANGE => {
                // Re-adapt tray icon tint whenever user toggles Windows Light/Dark taskbar theme
                PostMessageW(hwnd, WM_APP_REFRESH_TRAY, 0, 0);
                0
            }
            WM_CLOSE => {
                uninstall_ll_hook();
                UnregisterHotKey(hwnd, HOTKEY_ID_PAUSE);
                UnregisterHotKey(hwnd, HOTKEY_ID_RESTORE);
                RemoveClipboardFormatListener(hwnd);
                DestroyWindow(hwnd);
                0
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    /// Thread-safe handle to wake up the main Win32 UI thread for tray updates or shutdown.
    #[derive(Clone, Copy)]
    pub struct UiNotifier {
        hwnd_raw: usize,
    }

    impl UiNotifier {
        pub fn request_tray_refresh(&self) {
            if self.hwnd_raw != 0 {
                unsafe {
                    PostMessageW(self.hwnd_raw as HWND, WM_APP_REFRESH_TRAY, 0, 0);
                }
            }
        }

        pub fn request_open_hotkey_dialog(&self) {
            if self.hwnd_raw != 0 {
                unsafe {
                    PostMessageW(self.hwnd_raw as HWND, WM_APP_OPEN_HOTKEYS, 0, 0);
                }
            }
        }

        pub fn request_toast(&self, message: impl Into<String>) {
            if self.hwnd_raw != 0 {
                if let Ok(mut slot) = PENDING_TOAST.lock() {
                    *slot = Some(message.into());
                }
                unsafe {
                    PostMessageW(self.hwnd_raw as HWND, WM_APP_SHOW_TOAST, 0, 0);
                }
            }
        }

        pub fn request_quit(&self) {
            if self.hwnd_raw != 0 {
                unsafe {
                    PostMessageW(self.hwnd_raw as HWND, WM_CLOSE, 0, 0);
                }
            }
        }
    }

    /// Main-thread hidden `HWND_MESSAGE` window hosting `AddClipboardFormatListener` + `RegisterHotKey`.
    pub struct MessageWindow {
        hwnd: HWND,
    }

    impl MessageWindow {
        pub fn create(
            tx: Sender<AppEvent>,
            initial_pause: Option<HotkeySpec>,
            initial_undo: Option<HotkeySpec>,
        ) -> Result<(Self, UiNotifier, HotkeyStatus)> {
            let slot = EVENT_TX.get_or_init(|| Arc::new(Mutex::new(None)));
            if let Ok(mut guard) = slot.lock() {
                *guard = Some(tx);
            }

            unsafe {
                let hinstance = GetModuleHandleW(null());
                let class_name = wide_null("UIPrivacyRedactMsgWindow");
                let wc = WNDCLASSEXW {
                    cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                    style: 0,
                    lpfnWndProc: Some(wnd_proc),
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

                // Use an invisible top-level tool window (instead of HWND_MESSAGE) so it receives
                // clipboard updates, hotkeys, AND system-wide WM_SETTINGCHANGE theme broadcasts.
                let hwnd = CreateWindowExW(
                    WS_EX_TOOLWINDOW,
                    class_name.as_ptr(),
                    class_name.as_ptr(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    null_mut(),
                    null_mut(),
                    hinstance,
                    null(),
                );
                if hwnd.is_null() {
                    return Err(anyhow!("CreateWindowExW hidden listener window failed"));
                }

                if AddClipboardFormatListener(hwnd) == 0 {
                    DestroyWindow(hwnd);
                    return Err(anyhow!("AddClipboardFormatListener failed"));
                }

                let win = Self { hwnd };
                let hk_status = win.apply_hotkeys(initial_pause, initial_undo);
                let notifier = UiNotifier {
                    hwnd_raw: hwnd as usize,
                };
                Ok((win, notifier, hk_status))
            }
        }

        pub fn suspend_hotkeys(&self) {
            uninstall_ll_hook();
            if let Ok(mut g) = PASSTHROUGH_UNDO.lock() {
                *g = None;
            }
            if let Ok(mut g) = PASSTHROUGH_PAUSE.lock() {
                *g = None;
            }
            unsafe {
                UnregisterHotKey(self.hwnd, HOTKEY_ID_PAUSE);
                UnregisterHotKey(self.hwnd, HOTKEY_ID_RESTORE);
            }
        }

        pub fn apply_hotkeys(
            &self,
            pause: Option<HotkeySpec>,
            undo: Option<HotkeySpec>,
        ) -> HotkeyStatus {
            self.suspend_hotkeys();
            let mut need_hook = false;

            let pause_ok = match pause {
                Some(spec) if is_passthrough_editing_shortcut(spec) => {
                    if let Ok(mut g) = PASSTHROUGH_PAUSE.lock() {
                        *g = Some(spec);
                    }
                    need_hook = true;
                    true
                }
                Some(spec) => unsafe {
                    RegisterHotKey(self.hwnd, HOTKEY_ID_PAUSE, spec.win32_modifiers(), spec.vk) != 0
                },
                None => true,
            };

            let restore_ok = match undo {
                Some(spec) if is_passthrough_editing_shortcut(spec) => {
                    if let Ok(mut g) = PASSTHROUGH_UNDO.lock() {
                        *g = Some(spec);
                    }
                    need_hook = true;
                    true
                }
                Some(spec) => unsafe {
                    RegisterHotKey(
                        self.hwnd,
                        HOTKEY_ID_RESTORE,
                        spec.win32_modifiers(),
                        spec.vk,
                    ) != 0
                },
                None => true,
            };

            // Always install the low-level keyboard hook so the in-flight `Ctrl+V` paste guard
            // works even when the user remaps undo/pause away from pass-through chords.
            let _ = need_hook;
            let hook_ok = ensure_ll_hook_installed();

            HotkeyStatus {
                pause: pause_ok && (!pause.map(is_passthrough_editing_shortcut).unwrap_or(false) || hook_ok),
                restore: restore_ok && (!undo.map(is_passthrough_editing_shortcut).unwrap_or(false) || hook_ok),
            }
        }

        /// Blocking Win32 message loop serving tray icon, native context menu, clipboard, hotkeys, and toast.
        pub fn run_loop<F, G, H>(
            &self,
            mut on_refresh_tray: F,
            mut on_open_hotkeys: G,
            mut on_show_toast: H,
        ) where
            F: FnMut(),
            G: FnMut(&Self),
            H: FnMut(String),
        {
            unsafe {
                let mut msg: MSG = std::mem::zeroed();
                while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                    if msg.hwnd == self.hwnd {
                        if msg.message == WM_APP_REFRESH_TRAY {
                            on_refresh_tray();
                            continue;
                        }
                        if msg.message == WM_APP_OPEN_HOTKEYS {
                            on_open_hotkeys(self);
                            continue;
                        }
                        if msg.message == WM_APP_SHOW_TOAST {
                            let text = PENDING_TOAST.lock().ok().and_then(|mut g| g.take());
                            if let Some(msg_text) = text {
                                on_show_toast(msg_text);
                            }
                            continue;
                        }
                    }
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod platform {
    use super::*;
    use std::sync::mpsc::Sender;

    pub struct SingleInstanceGuard;
    impl SingleInstanceGuard {
        pub fn acquire(_name: &str) -> Result<Option<Self>> {
            Ok(Some(Self))
        }
    }

    #[derive(Clone, Copy)]
    pub struct UiNotifier;
    impl UiNotifier {
        pub fn request_tray_refresh(&self) {}
        pub fn request_open_hotkey_dialog(&self) {}
        pub fn request_toast(&self, _message: impl Into<String>) {}
        pub fn request_quit(&self) {}
    }

    pub struct MessageWindow;
    impl MessageWindow {
        pub fn create(
            _tx: Sender<AppEvent>,
            _initial_pause: Option<HotkeySpec>,
            _initial_undo: Option<HotkeySpec>,
        ) -> Result<(Self, UiNotifier, HotkeyStatus)> {
            Ok((Self, UiNotifier, HotkeyStatus::default()))
        }
        pub fn suspend_hotkeys(&self) {}
        pub fn apply_hotkeys(
            &self,
            _pause: Option<HotkeySpec>,
            _undo: Option<HotkeySpec>,
        ) -> HotkeyStatus {
            HotkeyStatus::default()
        }
        pub fn run_loop<F: FnMut(), G: FnMut(&Self), H: FnMut(String)>(
            &self,
            _on_refresh_tray: F,
            _on_open_hotkeys: G,
            _on_show_toast: H,
        ) {
        }
    }

    pub fn trim_process_memory() {}
    pub fn is_system_light_taskbar() -> bool {
        false
    }
    pub fn set_paste_guard_enabled(_enabled: bool) {}
    pub fn finish_clipboard_inflight(_seq: u32) {}
    pub fn get_clipboard_sequence() -> u32 {
        0
    }
    pub fn play_notify_beep() {}
    pub fn read_clipboard_image_with_png() -> Result<Option<(RgbImage, Option<Vec<u8>>)>> {
        Ok(None)
    }
    pub fn read_clipboard_image() -> Result<Option<RgbImage>> {
        Ok(None)
    }
    pub fn write_clipboard_image_with_png(
        _img: &RgbImage,
        _pre_encoded_png: Option<&[u8]>,
        _exclude_history: bool,
    ) -> Result<(u32, Vec<u8>)> {
        Err(anyhow!("Clipboard write is only implemented on Windows"))
    }
    pub fn write_clipboard_image_with_options(
        _img: &RgbImage,
        _exclude_history: bool,
    ) -> Result<u32> {
        Err(anyhow!("Clipboard write is only implemented on Windows"))
    }
    pub fn write_clipboard_image(img: &RgbImage) -> Result<u32> {
        write_clipboard_image_with_options(img, false)
    }
}

pub use platform::{
    finish_clipboard_inflight, get_clipboard_sequence, is_system_light_taskbar, play_notify_beep,
    read_clipboard_image, read_clipboard_image_with_png, set_paste_guard_enabled,
    trim_process_memory, write_clipboard_image, write_clipboard_image_with_options,
    write_clipboard_image_with_png, MessageWindow, SingleInstanceGuard, UiNotifier,
};

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    #[test]
    fn test_dib_and_png_roundtrip() {
        // Test both 4-byte-aligned (64x48) and odd padded width (65x47)
        for (w, h) in [(64u32, 48u32), (65u32, 47u32)] {
            let mut img = RgbImage::new(w, h);
            for y in 0..h {
                for x in 0..w {
                    img.put_pixel(x, y, Rgb([(x * 3) as u8, (y * 5) as u8, ((x + y) % 255) as u8]));
                }
            }
            let dib = encode_dib_bytes(&img).expect("encode_dib_bytes failed");
            let decoded = decode_dib_image(&dib).expect("decode_dib_image failed");
            assert_eq!(decoded.dimensions(), (w, h));
            assert_eq!(decoded.as_raw(), img.as_raw());

            let png = encode_png_bytes(&img).expect("encode_png_bytes failed");
            let decoded_png = image::load_from_memory_with_format(&png, ImageFormat::Png)
                .expect("decode PNG failed")
                .to_rgb8();
            assert_eq!(decoded_png.as_raw(), img.as_raw());
        }
    }
}
