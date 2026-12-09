//! Zero-dependency static internationalization with Windows OS UI language auto-detection.
//!
//! Supported locales:
//! - Simplified Chinese (`zh-CN`, `zh-SG`)
//! - Traditional Chinese (`zh-TW`, `zh-HK`, `zh-MO`)
//! - English (`en`, default fallback for all other system locales)
//! - Japanese (`ja`)
//! - Korean (`ko`)

use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Lang {
    ZhHans = 0,
    ZhHant = 1,
    En = 2,
    Ja = 3,
    Ko = 4,
}

const UNSET: u8 = 255;
static ACTIVE_LANG: AtomicU8 = AtomicU8::new(UNSET);

impl Lang {
    pub fn from_tag(raw: &str) -> Option<Self> {
        let s = raw.trim().to_ascii_lowercase().replace('_', "-");
        if s.is_empty() || s == "auto" {
            return None;
        }
        if s.starts_with("zh") {
            if s.contains("tw") || s.contains("hk") || s.contains("mo") || s.contains("hant") {
                Some(Self::ZhHant)
            } else {
                Some(Self::ZhHans)
            }
        } else if s.starts_with("ja") || s == "jp" {
            Some(Self::Ja)
        } else if s.starts_with("ko") || s == "kr" {
            Some(Self::Ko)
        } else if s.starts_with("en") {
            Some(Self::En)
        } else {
            None
        }
    }

    /// Map a Win32 `LANGID` (from `GetUserDefaultUILanguage`) to a supported `Lang`.
    pub fn from_win32_langid(langid: u16) -> Self {
        let primary = langid & 0x03FF;
        let sub = langid >> 10;
        match primary {
            0x04 => match sub {
                0x01 | 0x03 | 0x05 => Self::ZhHant, // zh-TW, zh-HK, zh-MO
                _ => Self::ZhHans,                  // zh-CN, zh-SG, etc.
            },
            0x11 => Self::Ja,
            0x12 => Self::Ko,
            _ => Self::En,
        }
    }

    pub fn ui_font_face(self) -> &'static str {
        match self {
            Self::ZhHans => "Microsoft YaHei UI",
            Self::ZhHant => "Microsoft JhengHei UI",
            Self::Ja => "Yu Gothic UI",
            Self::Ko => "Malgun Gothic",
            Self::En => "Segoe UI",
        }
    }
}

#[cfg(target_os = "windows")]
fn detect_os_lang() -> Lang {
    use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;
    let langid = unsafe { GetUserDefaultUILanguage() };
    Lang::from_win32_langid(langid)
}

#[cfg(not(target_os = "windows"))]
fn detect_os_lang() -> Lang {
    for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(val) = std::env::var(key) {
            if let Some(lang) = Lang::from_tag(&val) {
                return lang;
            }
        }
    }
    Lang::En
}

/// Initialize the active UI language from `UI_PRIVACY_LANG` env, optional `config.json` override,
/// or automatic OS UI language detection (`"auto"`).
pub fn init_lang(config_override: &str) -> Lang {
    let resolved = std::env::var("UI_PRIVACY_LANG")
        .ok()
        .and_then(|v| Lang::from_tag(&v))
        .or_else(|| Lang::from_tag(config_override))
        .unwrap_or_else(detect_os_lang);
    ACTIVE_LANG.store(resolved as u8, Ordering::Relaxed);
    resolved
}

pub fn current_lang() -> Lang {
    let raw = ACTIVE_LANG.load(Ordering::Relaxed);
    match raw {
        0 => Lang::ZhHans,
        1 => Lang::ZhHant,
        2 => Lang::En,
        3 => Lang::Ja,
        4 => Lang::Ko,
        _ => init_lang("auto"),
    }
}

pub struct Strings {
    // Tray tooltip & status
    pub status_preparing: &'static str,
    pub status_initializing: &'static str,
    pub status_running: &'static str,
    pub status_paused: &'static str,
    pub status_admin_badge: &'static str,
    pub status_error_prefix: &'static str,
    pub provider_standby: &'static str,
    pub provider_sleeping: &'static str,

    // Main tray menu items
    pub menu_undo: &'static str,
    pub menu_redo: &'static str,
    pub menu_pause: &'static str,
    pub menu_resume: &'static str,
    pub menu_mode: &'static str,
    pub menu_regions: &'static str,
    pub menu_hotkeys: &'static str,
    pub menu_settings: &'static str,
    pub menu_quit: &'static str,

    // Redaction modes & strengths
    pub mode_blur: &'static str,
    pub mode_mosaic: &'static str,
    pub mode_solid: &'static str,
    pub strength_light: &'static str,
    pub strength_medium: &'static str,
    pub strength_heavy: &'static str,

    // Protected regions
    pub cat_chat_sidebar: &'static str,
    pub cat_contact_list: &'static str,
    pub cat_project_tree: &'static str,
    pub cat_browser_tabs: &'static str,
    pub cat_unknown: &'static str,

    // Settings submenu
    pub menu_sensitivity: &'static str,
    pub sens_high: &'static str,
    pub sens_standard: &'static str,
    pub sens_strict: &'static str,
    pub opt_toast: &'static str,
    pub opt_beep: &'static str,
    pub opt_idle_sleep: &'static str,
    pub opt_exclude_history: &'static str,
    pub opt_autostart: &'static str,
    pub opt_elevated_autostart: &'static str,
    pub opt_open_data_dir: &'static str,

    // Toast messages
    pub toast_paused: &'static str,
    pub toast_resumed: &'static str,
    pub toast_restored: &'static str,
    pub toast_reapplied: &'static str,
    pub toast_admin_autostart_on: &'static str,
    pub toast_admin_autostart_off: &'static str,

    // Hotkey dialog
    pub hk_title: &'static str,
    pub hk_label_undo: &'static str,
    pub hk_label_pause: &'static str,
    pub hk_unset: &'static str,
    pub hk_recording: &'static str,
    pub hk_btn_clear: &'static str,
    pub hk_btn_reset: &'static str,
    pub hk_btn_save: &'static str,
    pub hk_btn_cancel: &'static str,
    pub hk_err_duplicate: &'static str,
    pub hk_name_undo: &'static str,
    pub hk_name_pause: &'static str,

    // Errors
    pub err_unknown_model: &'static str,
    pub err_download_failed: &'static str,
    pub err_model_load_failed: &'static str,
    pub err_task_interrupted: &'static str,
    pub err_wakeup_failed: &'static str,
}

const ZH_HANS: Strings = Strings {
    status_preparing: "准备中...",
    status_initializing: "正在初始化模型...",
    status_running: "运行中",
    status_paused: "已暂停",
    status_admin_badge: "管理员",
    status_error_prefix: "错误：",
    provider_standby: "待命",
    provider_sleeping: "休眠",

    menu_undo: "撤回打码",
    menu_redo: "恢复打码",
    menu_pause: "暂停自动打码",
    menu_resume: "恢复自动打码",
    menu_mode: "打码方式",
    menu_regions: "保护区域",
    menu_hotkeys: "快捷键...",
    menu_settings: "设置",
    menu_quit: "退出",

    mode_blur: "模糊",
    mode_mosaic: "马赛克",
    mode_solid: "纯色",
    strength_light: "强度：轻",
    strength_medium: "强度：中",
    strength_heavy: "强度：重",

    cat_chat_sidebar: "聊天侧栏",
    cat_contact_list: "联系人列表",
    cat_project_tree: "项目文件树",
    cat_browser_tabs: "浏览器标签栏",
    cat_unknown: "未知区域",

    menu_sensitivity: "灵敏度",
    sens_high: "高",
    sens_standard: "标准",
    sens_strict: "严格",
    opt_toast: "轻提示",
    opt_beep: "提示音",
    opt_idle_sleep: "空闲休眠",
    opt_exclude_history: "撤回不入历史",
    opt_autostart: "开机自启",
    opt_elevated_autostart: "管理员权限自启",
    opt_open_data_dir: "打开数据目录",

    toast_paused: "已暂停",
    toast_resumed: "已恢复",
    toast_restored: "已还原原图",
    toast_reapplied: "已恢复打码",
    toast_admin_autostart_on: "已开启管理员权限自启",
    toast_admin_autostart_off: "已关闭管理员权限自启",

    hk_title: "快捷键设置",
    hk_label_undo: "撤回/恢复：",
    hk_label_pause: "暂停/恢复：",
    hk_unset: "未设置",
    hk_recording: "请按下快捷键...",
    hk_btn_clear: "清除",
    hk_btn_reset: "恢复默认",
    hk_btn_save: "保存",
    hk_btn_cancel: "取消",
    hk_err_duplicate: "两个功能不能使用相同的快捷键。",
    hk_name_undo: "撤回快捷键",
    hk_name_pause: "暂停快捷键",

    err_unknown_model: "未知模型",
    err_download_failed: "下载失败",
    err_model_load_failed: "模型加载失败",
    err_task_interrupted: "加载任务中断",
    err_wakeup_failed: "模型唤醒失败",
};

const ZH_HANT: Strings = Strings {
    status_preparing: "準備中...",
    status_initializing: "正在初始化模型...",
    status_running: "執行中",
    status_paused: "已暫停",
    status_admin_badge: "管理員",
    status_error_prefix: "錯誤：",
    provider_standby: "待命",
    provider_sleeping: "休眠",

    menu_undo: "還原打碼",
    menu_redo: "恢復打碼",
    menu_pause: "暫停自動打碼",
    menu_resume: "恢復自動打碼",
    menu_mode: "打碼方式",
    menu_regions: "保護區域",
    menu_hotkeys: "快捷鍵...",
    menu_settings: "設定",
    menu_quit: "結束",

    mode_blur: "模糊",
    mode_mosaic: "馬賽克",
    mode_solid: "純色",
    strength_light: "強度：輕",
    strength_medium: "強度：中",
    strength_heavy: "強度：重",

    cat_chat_sidebar: "聊天側欄",
    cat_contact_list: "聯絡人清單",
    cat_project_tree: "專案檔案樹",
    cat_browser_tabs: "瀏覽器分頁列",
    cat_unknown: "未知區域",

    menu_sensitivity: "靈敏度",
    sens_high: "高",
    sens_standard: "標準",
    sens_strict: "嚴格",
    opt_toast: "輕提示",
    opt_beep: "提示音",
    opt_idle_sleep: "閒置休眠",
    opt_exclude_history: "還原不入歷史",
    opt_autostart: "開機自動啟動",
    opt_elevated_autostart: "管理員權限自啟",
    opt_open_data_dir: "開啟資料夾",

    toast_paused: "已暫停",
    toast_resumed: "已恢復",
    toast_restored: "已還原原圖",
    toast_reapplied: "已恢復打碼",
    toast_admin_autostart_on: "已開啟管理員權限自啟",
    toast_admin_autostart_off: "已關閉管理員權限自啟",

    hk_title: "快捷鍵設定",
    hk_label_undo: "還原/恢復：",
    hk_label_pause: "暫停/恢復：",
    hk_unset: "未設定",
    hk_recording: "請按下快捷鍵...",
    hk_btn_clear: "清除",
    hk_btn_reset: "重設預設",
    hk_btn_save: "儲存",
    hk_btn_cancel: "取消",
    hk_err_duplicate: "兩個功能不能使用相同的快捷鍵。",
    hk_name_undo: "還原快捷鍵",
    hk_name_pause: "暫停快捷鍵",

    err_unknown_model: "未知模型",
    err_download_failed: "下載失敗",
    err_model_load_failed: "模型載入失敗",
    err_task_interrupted: "載入工作已中斷",
    err_wakeup_failed: "模型喚醒失敗",
};

const EN: Strings = Strings {
    status_preparing: "Preparing...",
    status_initializing: "Initializing model...",
    status_running: "Active",
    status_paused: "Paused",
    status_admin_badge: "Admin",
    status_error_prefix: "Error: ",
    provider_standby: "Standby",
    provider_sleeping: "Sleeping",

    menu_undo: "Undo Redaction",
    menu_redo: "Reapply Redaction",
    menu_pause: "Pause",
    menu_resume: "Resume",
    menu_mode: "Style",
    menu_regions: "Regions",
    menu_hotkeys: "Hotkeys...",
    menu_settings: "Settings",
    menu_quit: "Quit",

    mode_blur: "Blur",
    mode_mosaic: "Mosaic",
    mode_solid: "Solid",
    strength_light: "Strength: Light",
    strength_medium: "Strength: Medium",
    strength_heavy: "Strength: Heavy",

    cat_chat_sidebar: "Chat Sidebar",
    cat_contact_list: "Contact List",
    cat_project_tree: "Project Tree",
    cat_browser_tabs: "Browser Tabs",
    cat_unknown: "Unknown",

    menu_sensitivity: "Sensitivity",
    sens_high: "High",
    sens_standard: "Standard",
    sens_strict: "Strict",
    opt_toast: "Toast Notice",
    opt_beep: "Sound",
    opt_idle_sleep: "Idle Sleep",
    opt_exclude_history: "Skip Win+V History",
    opt_autostart: "Launch at Startup",
    opt_elevated_autostart: "Launch as Admin",
    opt_open_data_dir: "Open Data Folder",

    toast_paused: "Paused",
    toast_resumed: "Resumed",
    toast_restored: "Original restored",
    toast_reapplied: "Redaction reapplied",
    toast_admin_autostart_on: "Admin autostart enabled",
    toast_admin_autostart_off: "Admin autostart disabled",

    hk_title: "Hotkeys",
    hk_label_undo: "Undo / Redo:",
    hk_label_pause: "Pause / Resume:",
    hk_unset: "Unset",
    hk_recording: "Press shortcut...",
    hk_btn_clear: "Clear",
    hk_btn_reset: "Reset Default",
    hk_btn_save: "Save",
    hk_btn_cancel: "Cancel",
    hk_err_duplicate: "Both actions cannot use the same shortcut.",
    hk_name_undo: "Undo hotkey",
    hk_name_pause: "Pause hotkey",

    err_unknown_model: "Unknown model",
    err_download_failed: "Download failed",
    err_model_load_failed: "Model load failed",
    err_task_interrupted: "Load task interrupted",
    err_wakeup_failed: "Model wake-up failed",
};

const JA: Strings = Strings {
    status_preparing: "準備中...",
    status_initializing: "モデルを初期化中...",
    status_running: "動作中",
    status_paused: "一時停止",
    status_admin_badge: "管理者",
    status_error_prefix: "エラー：",
    provider_standby: "待機中",
    provider_sleeping: "スリープ中",

    menu_undo: "ぼかしを元に戻す",
    menu_redo: "ぼかしを再適用",
    menu_pause: "一時停止",
    menu_resume: "再開",
    menu_mode: "加工スタイル",
    menu_regions: "保護領域",
    menu_hotkeys: "ショートカット...",
    menu_settings: "設定",
    menu_quit: "終了",

    mode_blur: "ぼかし",
    mode_mosaic: "モザイク",
    mode_solid: "塗りつぶし",
    strength_light: "強さ：弱",
    strength_medium: "強さ：中",
    strength_heavy: "強さ：強",

    cat_chat_sidebar: "チャットサイドバー",
    cat_contact_list: "連絡先リスト",
    cat_project_tree: "ファイルツリー",
    cat_browser_tabs: "ブラウザタブ",
    cat_unknown: "不明な領域",

    menu_sensitivity: "検出感度",
    sens_high: "高",
    sens_standard: "標準",
    sens_strict: "厳格",
    opt_toast: "通知バッジ",
    opt_beep: "通知音",
    opt_idle_sleep: "アイドル休止",
    opt_exclude_history: "履歴に残さない",
    opt_autostart: "自動起動",
    opt_elevated_autostart: "管理者権限で自動起動",
    opt_open_data_dir: "データフォルダを開く",

    toast_paused: "一時停止しました",
    toast_resumed: "再開しました",
    toast_restored: "元画像に戻しました",
    toast_reapplied: "ぼかしを再適用しました",
    toast_admin_autostart_on: "管理者権限の自動起動を有効化",
    toast_admin_autostart_off: "管理者権限の自動起動を無効化",

    hk_title: "ショートカット設定",
    hk_label_undo: "戻す / 再適用：",
    hk_label_pause: "停止 / 再開：",
    hk_unset: "未設定",
    hk_recording: "キーを押してください...",
    hk_btn_clear: "クリア",
    hk_btn_reset: "初期設定",
    hk_btn_save: "保存",
    hk_btn_cancel: "キャンセル",
    hk_err_duplicate: "同じショートカットは設定できません。",
    hk_name_undo: "元に戻すキー",
    hk_name_pause: "一時停止キー",

    err_unknown_model: "不明なモデル",
    err_download_failed: "ダウンロード失敗",
    err_model_load_failed: "モデル読込失敗",
    err_task_interrupted: "読込が中断されました",
    err_wakeup_failed: "モデル起動失敗",
};

const KO: Strings = Strings {
    status_preparing: "준비 중...",
    status_initializing: "모델 초기화 중...",
    status_running: "실행 중",
    status_paused: "일시 중지",
    status_admin_badge: "관리자",
    status_error_prefix: "오류: ",
    provider_standby: "대기 중",
    provider_sleeping: "절전 중",

    menu_undo: "가리기 취소",
    menu_redo: "가리기 복원",
    menu_pause: "일시 중지",
    menu_resume: "다시 시작",
    menu_mode: "가리기 방식",
    menu_regions: "보호 영역",
    menu_hotkeys: "단축키...",
    menu_settings: "설정",
    menu_quit: "종료",

    mode_blur: "블러",
    mode_mosaic: "모자이크",
    mode_solid: "단색 가림",
    strength_light: "강도: 약함",
    strength_medium: "강도: 보통",
    strength_heavy: "강도: 강함",

    cat_chat_sidebar: "채팅 사이드바",
    cat_contact_list: "연락처 목록",
    cat_project_tree: "프로젝트 트리",
    cat_browser_tabs: "브라우저 탭",
    cat_unknown: "알 수 없음",

    menu_sensitivity: "감도",
    sens_high: "높음",
    sens_standard: "보통",
    sens_strict: "엄격",
    opt_toast: "알림 표시",
    opt_beep: "알림음",
    opt_idle_sleep: "유휴 절전",
    opt_exclude_history: "기록 제외",
    opt_autostart: "자동 실행",
    opt_elevated_autostart: "관리자 권한 자동 시작",
    opt_open_data_dir: "데이터 폴더 열기",

    toast_paused: "일시 중지됨",
    toast_resumed: "다시 시작됨",
    toast_restored: "원본 복원됨",
    toast_reapplied: "가리기 복원됨",
    toast_admin_autostart_on: "관리자 권한 자동 시작 켜짐",
    toast_admin_autostart_off: "관리자 권한 자동 시작 꺼짐",

    hk_title: "단축키 설정",
    hk_label_undo: "취소 / 복원:",
    hk_label_pause: "중지 / 재개:",
    hk_unset: "미설정",
    hk_recording: "단축키 입력...",
    hk_btn_clear: "지우기",
    hk_btn_reset: "기본값",
    hk_btn_save: "저장",
    hk_btn_cancel: "취소",
    hk_err_duplicate: "두 기능에 같은 단축키를 지정할 수 없습니다.",
    hk_name_undo: "취소 단축키",
    hk_name_pause: "일시 중지 단축키",

    err_unknown_model: "알 수 없는 모델",
    err_download_failed: "다운로드 실패",
    err_model_load_failed: "모델 로드 실패",
    err_task_interrupted: "로드 작업 중단됨",
    err_wakeup_failed: "모델 깨우기 실패",
};

pub fn tr() -> &'static Strings {
    tr_for(current_lang())
}

pub fn tr_for(lang: Lang) -> &'static Strings {
    match lang {
        Lang::ZhHans => &ZH_HANS,
        Lang::ZhHant => &ZH_HANT,
        Lang::En => &EN,
        Lang::Ja => &JA,
        Lang::Ko => &KO,
    }
}

pub fn fmt_redacted_count_tooltip(count: u64) -> String {
    match current_lang() {
        Lang::ZhHans => format!("UI Privacy Redact · 已打码 {count} 张"),
        Lang::ZhHant => format!("UI Privacy Redact · 已打碼 {count} 張"),
        Lang::En => format!("UI Privacy Redact · {count} redacted"),
        Lang::Ja => format!("UI Privacy Redact · {count} 枚処理済"),
        Lang::Ko => format!("UI Privacy Redact · {count}장 처리됨"),
    }
}

pub fn fmt_status_running_count(count: u64) -> String {
    match current_lang() {
        Lang::ZhHans => format!("运行中 · 已打码 {count} 张"),
        Lang::ZhHant => format!("執行中 · 已打碼 {count} 張"),
        Lang::En => format!("Active · {count} redacted"),
        Lang::Ja => format!("動作中 · {count} 枚処理済"),
        Lang::Ko => format!("실행 중 · {count}장 처리됨"),
    }
}

pub fn fmt_toast_redacted(count: usize) -> String {
    match current_lang() {
        Lang::ZhHans => format!("已打码 {count} 处"),
        Lang::ZhHant => format!("已打碼 {count} 處"),
        Lang::En => {
            if count == 1 {
                "Redacted 1 region".to_string()
            } else {
                format!("Redacted {count} regions")
            }
        }
        Lang::Ja => format!("{count} 箇所をぼかしました"),
        Lang::Ko => format!("{count}곳 가림 완료"),
    }
}

pub fn fmt_downloading(model_id: &str, pct: Option<u32>) -> String {
    match (current_lang(), pct) {
        (Lang::ZhHans, None) => format!("正在下载 {model_id}..."),
        (Lang::ZhHans, Some(p)) => format!("正在下载 {model_id} ({p}%)"),
        (Lang::ZhHant, None) => format!("正在下載 {model_id}..."),
        (Lang::ZhHant, Some(p)) => format!("正在下載 {model_id} ({p}%)"),
        (Lang::En, None) => format!("Downloading {model_id}..."),
        (Lang::En, Some(p)) => format!("Downloading {model_id} ({p}%)"),
        (Lang::Ja, None) => format!("{model_id} をダウンロード中..."),
        (Lang::Ja, Some(p)) => format!("{model_id} をダウンロード中 ({p}%)"),
        (Lang::Ko, None) => format!("{model_id} 다운로드 중..."),
        (Lang::Ko, Some(p)) => format!("{model_id} 다운로드 중 ({p}%)"),
    }
}

pub fn fmt_verifying_sha(model_id: &str) -> String {
    match current_lang() {
        Lang::ZhHans => format!("校验 {model_id} SHA-256..."),
        Lang::ZhHant => format!("驗證 {model_id} SHA-256..."),
        Lang::En => format!("Verifying {model_id} SHA-256..."),
        Lang::Ja => format!("{model_id} の SHA-256 を検証中..."),
        Lang::Ko => format!("{model_id} SHA-256 검증 중..."),
    }
}

pub fn fmt_hotkey_conflict(items: &[String]) -> String {
    match current_lang() {
        Lang::ZhHans => format!("{} 已被其他程序占用，请更换组合键。", items.join("、")),
        Lang::ZhHant => format!("{} 已被其他程式佔用，請更換組合鍵。", items.join("、")),
        Lang::En => format!(
            "{} is already in use by another app. Please choose another shortcut.",
            items.join(", ")
        ),
        Lang::Ja => format!(
            "{} は他のアプリで使用中です。別のショートカットを選択してください。",
            items.join("、")
        ),
        Lang::Ko => format!(
            "{}이(가) 다른 앱에서 사용 중입니다. 다른 단축키를 선택하세요.",
            items.join(", ")
        ),
    }
}

pub fn fmt_hotkey_invalid_format(raw: &str) -> String {
    match current_lang() {
        Lang::ZhHans => format!("无效快捷键格式: {raw}"),
        Lang::ZhHant => format!("無效快捷鍵格式: {raw}"),
        Lang::En => format!("Invalid shortcut format: {raw}"),
        Lang::Ja => format!("無効なショートカット形式: {raw}"),
        Lang::Ko => format!("잘못된 단축키 형식: {raw}"),
    }
}

pub fn fmt_hotkey_multi_key(raw: &str) -> String {
    match current_lang() {
        Lang::ZhHans => format!("包含多个主键: {raw}"),
        Lang::ZhHant => format!("包含多個主鍵: {raw}"),
        Lang::En => format!("Multiple primary keys in shortcut: {raw}"),
        Lang::Ja => format!("複数のメインキーが含まれています: {raw}"),
        Lang::Ko => format!("여러 기본 키가 포함되어 있습니다: {raw}"),
    }
}

pub fn fmt_hotkey_unsupported_key(tok: &str) -> String {
    match current_lang() {
        Lang::ZhHans => format!("不支持的按键: {tok}"),
        Lang::ZhHant => format!("不支援的按鍵: {tok}"),
        Lang::En => format!("Unsupported key: {tok}"),
        Lang::Ja => format!("未対応のキー: {tok}"),
        Lang::Ko => format!("지원되지 않는 키: {tok}"),
    }
}

pub fn fmt_hotkey_need_modifier(raw: &str) -> String {
    match current_lang() {
        Lang::ZhHans => format!("快捷键需包含修饰键（Ctrl/Alt/Shift/Win）或功能键 F1-F12: {raw}"),
        Lang::ZhHant => format!("快捷鍵需包含修飾鍵（Ctrl/Alt/Shift/Win）或功能鍵 F1-F12: {raw}"),
        Lang::En => format!("Shortcut requires a modifier (Ctrl/Alt/Shift/Win) or F1-F12: {raw}"),
        Lang::Ja => format!("修飾キー (Ctrl/Alt/Shift/Win) または F1-F12 が必要です: {raw}"),
        Lang::Ko => format!("보조 키(Ctrl/Alt/Shift/Win) 또는 F1-F12가 필요합니다: {raw}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_win32_langid_and_tag_detection() {
        assert_eq!(Lang::from_win32_langid(0x0804), Lang::ZhHans); // zh-CN
        assert_eq!(Lang::from_win32_langid(0x1004), Lang::ZhHans); // zh-SG
        assert_eq!(Lang::from_win32_langid(0x0404), Lang::ZhHant); // zh-TW
        assert_eq!(Lang::from_win32_langid(0x0C04), Lang::ZhHant); // zh-HK
        assert_eq!(Lang::from_win32_langid(0x1404), Lang::ZhHant); // zh-MO
        assert_eq!(Lang::from_win32_langid(0x0409), Lang::En); // en-US
        assert_eq!(Lang::from_win32_langid(0x0407), Lang::En); // de-DE -> fallback En
        assert_eq!(Lang::from_win32_langid(0x0411), Lang::Ja); // ja-JP
        assert_eq!(Lang::from_win32_langid(0x0412), Lang::Ko); // ko-KR

        assert_eq!(Lang::from_tag("auto"), None);
        assert_eq!(Lang::from_tag("zh-CN"), Some(Lang::ZhHans));
        assert_eq!(Lang::from_tag("zh_TW"), Some(Lang::ZhHant));
        assert_eq!(Lang::from_tag("en-US"), Some(Lang::En));
        assert_eq!(Lang::from_tag("ja"), Some(Lang::Ja));
        assert_eq!(Lang::from_tag("ko-KR"), Some(Lang::Ko));

        // Verify all 5 locale tables have non-empty strings & valid font faces
        for lang in [Lang::ZhHans, Lang::ZhHant, Lang::En, Lang::Ja, Lang::Ko] {
            let s = tr_for(lang);
            assert!(!s.menu_quit.is_empty());
            assert!(!s.hk_title.is_empty());
            assert!(!lang.ui_font_face().is_empty());
        }
    }
}
