//! Windows startup management supporting both standard `HKCU\...\Run` and UAC-free
//! elevated Task Scheduler logon tasks (`ONLOGON` + `RunLevel=HighestAvailable`).

use std::path::Path;

use anyhow::{anyhow, Context, Result};
use auto_launch::AutoLaunchBuilder;

pub const AUTOSTART_APP_NAME: &str = "UIPrivacyRedact";
pub const ADMIN_TASK_NAME: &str = "UIPrivacyRedactDesktop";

pub const ARG_ENABLE_ADMIN_AUTOSTART: &str = "--enable-admin-autostart";
pub const ARG_DISABLE_ADMIN_AUTOSTART: &str = "--disable-admin-autostart";

fn build_auto_launch() -> Option<auto_launch::AutoLaunch> {
    let exe = std::env::current_exe().ok()?;
    let exe_str = exe.to_string_lossy().to_string();
    AutoLaunchBuilder::new()
        .set_app_name(AUTOSTART_APP_NAME)
        .set_app_path(&exe_str)
        .build()
        .ok()
}

pub fn set_registry_autostart(enabled: bool) -> Result<()> {
    let auto = build_auto_launch().ok_or_else(|| anyhow!("Failed to initialize AutoLaunch"))?;
    if enabled {
        auto.enable()
            .map_err(|e| anyhow!("Failed to enable HKCU Run autostart: {e}"))?;
    } else if auto.is_enabled().unwrap_or(false) {
        auto.disable()
            .map_err(|e| anyhow!("Failed to disable HKCU Run autostart: {e}"))?;
    }
    Ok(())
}

pub fn is_registry_autostart_enabled() -> bool {
    build_auto_launch()
        .and_then(|a| a.is_enabled().ok())
        .unwrap_or(false)
}

fn xml_escape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 8);
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}

/// Format raw Windows binary `SID` bytes (`MS-DTYP` layout) as `S-1-...`.
pub fn format_sid_bytes(bytes: &[u8]) -> Result<String> {
    if bytes.len() < 8 {
        return Err(anyhow!("Binary SID too short ({} bytes)", bytes.len()));
    }
    let revision = bytes[0];
    let sub_count = bytes[1] as usize;
    let expected_len = 8 + sub_count * 4;
    if bytes.len() < expected_len {
        return Err(anyhow!(
            "Binary SID truncated ({} < {expected_len} bytes)",
            bytes.len()
        ));
    }
    let mut authority: u64 = 0;
    for &b in &bytes[2..8] {
        authority = (authority << 8) | (b as u64);
    }
    let mut sid = format!("S-{revision}-{authority}");
    for i in 0..sub_count {
        let off = 8 + i * 4;
        let sub = u32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]]);
        sid.push('-');
        sid.push_str(&sub.to_string());
    }
    Ok(sid)
}

/// Build Task Scheduler 1.2 XML for a UAC-free elevated logon task.
/// Explicitly disables battery restrictions and the default 72-hour execution timeout.
pub fn build_admin_task_xml(exe_path: &Path, user_sid: &str) -> String {
    let exe_esc = xml_escape(&exe_path.to_string_lossy());
    let dir_esc = exe_path
        .parent()
        .map(|p| xml_escape(&p.to_string_lossy()))
        .unwrap_or_default();
    let sid_esc = xml_escape(user_sid);

    let wd_tag = if dir_esc.is_empty() {
        String::new()
    } else {
        format!("\n      <WorkingDirectory>{dir_esc}</WorkingDirectory>")
    };

    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\r\n\
<Task version=\"1.2\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\r\n\
  <RegistrationInfo>\r\n\
    <Description>UI Privacy Redact auto-start with Administrator privileges (UAC-free)</Description>\r\n\
  </RegistrationInfo>\r\n\
  <Triggers>\r\n\
    <LogonTrigger>\r\n\
      <Enabled>true</Enabled>\r\n\
      <UserId>{sid_esc}</UserId>\r\n\
    </LogonTrigger>\r\n\
  </Triggers>\r\n\
  <Principals>\r\n\
    <Principal id=\"Author\">\r\n\
      <UserId>{sid_esc}</UserId>\r\n\
      <LogonType>InteractiveToken</LogonType>\r\n\
      <RunLevel>HighestAvailable</RunLevel>\r\n\
    </Principal>\r\n\
  </Principals>\r\n\
  <Settings>\r\n\
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>\r\n\
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>\r\n\
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>\r\n\
    <AllowHardTerminate>false</AllowHardTerminate>\r\n\
    <StartWhenAvailable>true</StartWhenAvailable>\r\n\
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>\r\n\
    <AllowStartOnDemand>true</AllowStartOnDemand>\r\n\
    <Enabled>true</Enabled>\r\n\
    <Hidden>false</Hidden>\r\n\
    <RunOnlyIfIdle>false</RunOnlyIfIdle>\r\n\
    <WakeToRun>false</WakeToRun>\r\n\
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>\r\n\
    <Priority>7</Priority>\r\n\
  </Settings>\r\n\
  <Actions Context=\"Author\">\r\n\
    <Exec>\r\n\
      <Command>{exe_esc}</Command>{wd_tag}\r\n\
    </Exec>\r\n\
  </Actions>\r\n\
</Task>\r\n"
    )
}

#[cfg(target_os = "windows")]
mod platform {
    use super::*;
    use std::fs;
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
    use windows_sys::Win32::Security::{
        GetTokenInformation, TokenElevation, TokenUser, TOKEN_ELEVATION, TOKEN_QUERY, TOKEN_USER,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetExitCodeProcess, OpenProcessToken, WaitForSingleObject,
    };
    use windows_sys::Win32::UI::Shell::{
        ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, PostMessageW, SW_HIDE, WM_CLOSE,
    };

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    fn wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn is_process_elevated() -> bool {
        unsafe {
            let mut token: HANDLE = null_mut();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
                return false;
            }
            let mut elev = TOKEN_ELEVATION { TokenIsElevated: 0 };
            let mut ret_len: u32 = 0;
            let ok = GetTokenInformation(
                token,
                TokenElevation,
                (&mut elev as *mut TOKEN_ELEVATION).cast(),
                std::mem::size_of::<TOKEN_ELEVATION>() as u32,
                &mut ret_len,
            );
            CloseHandle(token);
            ok != 0 && elev.TokenIsElevated != 0
        }
    }

    pub fn current_user_sid() -> Result<String> {
        unsafe {
            let mut token: HANDLE = null_mut();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
                return Err(anyhow!("OpenProcessToken failed"));
            }
            let mut needed: u32 = 0;
            GetTokenInformation(token, TokenUser, null_mut(), 0, &mut needed);
            if needed == 0 {
                CloseHandle(token);
                return Err(anyhow!("GetTokenInformation(TokenUser) size query failed"));
            }
            let mut buf = vec![0u8; needed as usize];
            let ok = GetTokenInformation(
                token,
                TokenUser,
                buf.as_mut_ptr().cast(),
                needed,
                &mut needed,
            );
            CloseHandle(token);
            if ok == 0 {
                return Err(anyhow!("GetTokenInformation(TokenUser) failed"));
            }
            let tu = &*(buf.as_ptr() as *const TOKEN_USER);
            if tu.User.Sid.is_null() {
                return Err(anyhow!("TokenUser SID pointer is null"));
            }
            // Read revision & sub-authority count to determine exact SID byte length
            let header = std::slice::from_raw_parts(tu.User.Sid as *const u8, 2);
            let sub_count = header[1] as usize;
            let total_len = 8 + sub_count * 4;
            let sid_bytes = std::slice::from_raw_parts(tu.User.Sid as *const u8, total_len);
            format_sid_bytes(sid_bytes)
        }
    }

    pub fn is_admin_task_installed() -> bool {
        Command::new("schtasks.exe")
            .args(["/Query", "/TN", ADMIN_TASK_NAME])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }

    pub fn install_admin_task(exe_path: &Path, user_sid: &str) -> Result<()> {
        let xml = build_admin_task_xml(exe_path, user_sid);
        // Task Scheduler XML expects UTF-16LE with BOM
        let mut utf16_bytes = Vec::with_capacity(2 + xml.len() * 2);
        utf16_bytes.extend_from_slice(&[0xFF, 0xFE]);
        for u in xml.encode_utf16() {
            utf16_bytes.extend_from_slice(&u.to_le_bytes());
        }

        let tmp_xml = std::env::temp_dir().join(format!(
            "ui-privacy-redact-task-{}.xml",
            std::process::id()
        ));
        fs::write(&tmp_xml, &utf16_bytes)
            .with_context(|| format!("Failed to write temp task XML {}", tmp_xml.display()))?;

        let xml_arg = tmp_xml.to_string_lossy().to_string();
        let output = Command::new("schtasks.exe")
            .args(["/Create", "/TN", ADMIN_TASK_NAME, "/XML", &xml_arg, "/F"])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        let _ = fs::remove_file(&tmp_xml);

        let output = output.context("Failed to execute schtasks.exe /Create")?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let stdout = String::from_utf8_lossy(&output.stdout);
            return Err(anyhow!(
                "schtasks /Create failed (code {:?}): {} {}",
                output.status.code(),
                stdout.trim(),
                stderr.trim()
            ));
        }
        Ok(())
    }

    pub fn uninstall_admin_task() -> Result<()> {
        let output = Command::new("schtasks.exe")
            .args(["/Delete", "/TN", ADMIN_TASK_NAME, "/F"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .context("Failed to execute schtasks.exe /Delete")?;
        if output.status.success() {
            return Ok(());
        }
        // If already absent, treat as success
        if !is_admin_task_installed() {
            return Ok(());
        }
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        Err(anyhow!(
            "schtasks /Delete failed (code {:?}): {} {}",
            output.status.code(),
            stdout.trim(),
            stderr.trim()
        ))
    }

    /// Spawn the current executable elevated via Windows UAC (`ShellExecuteExW` `"runas"`).
    /// Returns `Ok(Some(exit_code))` when `wait == true`, or `Err` if the user cancels UAC.
    pub fn run_elevated_self(args: &str, wait_ms: Option<u32>) -> Result<Option<u32>> {
        let exe = std::env::current_exe().context("Failed to resolve current_exe")?;
        let verb_w = wide_null("runas");
        let file_w = wide_null(&exe.to_string_lossy());
        let params_w = wide_null(args);

        unsafe {
            let mut sei: SHELLEXECUTEINFOW = std::mem::zeroed();
            sei.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
            sei.fMask = SEE_MASK_NOCLOSEPROCESS;
            sei.lpVerb = verb_w.as_ptr();
            sei.lpFile = file_w.as_ptr();
            sei.lpParameters = params_w.as_ptr();
            sei.nShow = SW_HIDE;

            if ShellExecuteExW(&mut sei) == 0 {
                return Err(anyhow!("UAC elevation cancelled or failed"));
            }

            if sei.hProcess.is_null() {
                return Ok(None);
            }

            let code = if let Some(timeout) = wait_ms {
                let wait_res = WaitForSingleObject(sei.hProcess, timeout);
                if wait_res == WAIT_OBJECT_0 {
                    let mut exit_code: u32 = 1;
                    GetExitCodeProcess(sei.hProcess, &mut exit_code);
                    Some(exit_code)
                } else {
                    None
                }
            } else {
                None
            };
            CloseHandle(sei.hProcess);
            Ok(code)
        }
    }

    /// Gracefully ask an existing tray instance to close so a newly elevated instance can take over.
    pub fn close_existing_tray_window() {
        let class_w = wide_null("UIPrivacyRedactMsgWindow");
        unsafe {
            let hwnd = FindWindowW(class_w.as_ptr(), null());
            if !hwnd.is_null() {
                PostMessageW(hwnd, WM_CLOSE, 0, 0);
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod platform {
    use super::*;

    pub fn is_process_elevated() -> bool {
        false
    }
    pub fn current_user_sid() -> Result<String> {
        Err(anyhow!("Windows-only"))
    }
    pub fn is_admin_task_installed() -> bool {
        false
    }
    pub fn install_admin_task(_exe_path: &Path, _user_sid: &str) -> Result<()> {
        Err(anyhow!("Windows-only"))
    }
    pub fn uninstall_admin_task() -> Result<()> {
        Ok(())
    }
    pub fn run_elevated_self(_args: &str, _wait_ms: Option<u32>) -> Result<Option<u32>> {
        Err(anyhow!("Windows-only"))
    }
    pub fn close_existing_tray_window() {}
}

pub use platform::{
    close_existing_tray_window, current_user_sid, install_admin_task, is_admin_task_installed,
    is_process_elevated, run_elevated_self, uninstall_admin_task,
};

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn test_format_sid_bytes_and_current_user_sid() {
        // S-1-5-21-2332882414-3477341314-1960510251-1001
        let mut raw = vec![1u8, 5u8, 0, 0, 0, 0, 0, 5];
        for sub in [21u32, 2332882414, 3477341314, 1960510251, 1001] {
            raw.extend_from_slice(&sub.to_le_bytes());
        }
        assert_eq!(
            format_sid_bytes(&raw).unwrap(),
            "S-1-5-21-2332882414-3477341314-1960510251-1001"
        );

        #[cfg(target_os = "windows")]
        {
            let sid = current_user_sid().expect("current_user_sid must succeed on Windows");
            assert!(sid.starts_with("S-1-5-"), "Unexpected SID format: {sid}");
        }
    }

    #[test]
    fn test_build_admin_task_xml_escapes_and_settings() {
        let path = PathBuf::from(r"C:\Tools\A & B\ui-privacy-redact-desktop.exe");
        let xml = build_admin_task_xml(&path, "S-1-5-21-1-2-3-1001");
        assert!(xml.contains("<RunLevel>HighestAvailable</RunLevel>"));
        assert!(xml.contains("<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>"));
        assert!(xml.contains("<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>"));
        assert!(xml.contains("<Command>C:\\Tools\\A &amp; B\\ui-privacy-redact-desktop.exe</Command>"));
        assert!(xml.contains("<WorkingDirectory>C:\\Tools\\A &amp; B</WorkingDirectory>"));
        assert!(xml.contains("<UserId>S-1-5-21-1-2-3-1001</UserId>"));
    }
}
