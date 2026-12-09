#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::process::Command;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use auto_launch::AutoLaunchBuilder;
use tray_icon::menu::MenuEvent;

use ui_privacy_redact_desktop::clipboard::{
    AppEvent, MessageWindow, SingleInstanceGuard, UiNotifier,
};
use ui_privacy_redact_desktop::config::{app_data_dir, load_config};
use ui_privacy_redact_desktop::detector::RedactionMode;
use ui_privacy_redact_desktop::hotkeys::{parse_hotkey, show_hotkey_dialog};
use ui_privacy_redact_desktop::manifest::{download_and_verify_model, load_manifest};
use ui_privacy_redact_desktop::toast::ToastWindow;
use ui_privacy_redact_desktop::tray::TrayController;
use ui_privacy_redact_desktop::watcher::{AppState, WatchOutcome};

fn build_auto_launch() -> Option<auto_launch::AutoLaunch> {
    let exe = std::env::current_exe().ok()?;
    let exe_str = exe.to_string_lossy().to_string();
    AutoLaunchBuilder::new()
        .set_app_name("UIPrivacyRedact")
        .set_app_path(&exe_str)
        .build()
        .ok()
}

fn spawn_model_loader(
    rt: &tokio::runtime::Handle,
    state: Arc<AppState>,
    notifier: UiNotifier,
    model_id: String,
) {
    rt.spawn(async move {
        let Some(entry) = state.model_entry(&model_id) else {
            state.set_status_error(Some(format!("未知模型 {model_id}")));
            notifier.request_tray_refresh();
            return;
        };

        let st_cb = state.clone();
        let notify_cb = notifier;
        let path = match download_and_verify_model(&entry, move |prog| {
            st_cb.set_download_progress(Some(prog));
            notify_cb.request_tray_refresh();
        })
        .await
        {
            Ok(p) => p,
            Err(err) => {
                eprintln!("[ui-privacy-redact] Model download error: {err}");
                state.set_download_progress(None);
                state.set_status_error(Some(format!("下载失败: {err}")));
                notifier.request_tray_refresh();
                return;
            }
        };

        let cfg = state.config();
        let preload = cfg.idle_unload_secs == 0;
        let load_state = state.clone();
        let load_id = entry.id.clone();
        let load_res = tokio::task::spawn_blocking(move || {
            load_state.register_verified_model(&load_id, &path, cfg.use_directml, preload)
        })
        .await;

        match load_res {
            Ok(Ok(provider)) => {
                println!(
                    "[ui-privacy-redact] Model {} ready ({provider}).",
                    entry.id
                );
            }
            Ok(Err(err)) => {
                eprintln!("[ui-privacy-redact] ONNX load error: {err}");
                state.set_status_error(Some(format!("模型加载失败: {err}")));
            }
            Err(err) => {
                state.set_status_error(Some(format!("加载任务中断: {err}")));
            }
        }
        notifier.request_tray_refresh();
    });
}

fn main() {
    let _single_instance =
        match SingleInstanceGuard::acquire("Local\\UIPrivacyRedactDesktopSingleInstance") {
            Ok(Some(guard)) => guard,
            Ok(None) => return,
            Err(err) => {
                eprintln!("[ui-privacy-redact] Single instance check error: {err}");
                return;
            }
        };

    let manifest = load_manifest().expect("embedded models-manifest.json must be valid");
    let mut cfg = load_config();
    if let Some(auto) = build_auto_launch() {
        if let Ok(enabled) = auto.is_enabled() {
            cfg.autostart = enabled;
        }
    }

    let initial_pause = parse_hotkey(&cfg.hotkey_pause).ok().flatten();
    let initial_undo = parse_hotkey(&cfg.hotkey_undo).ok().flatten();

    let state = Arc::new(AppState::new(manifest, cfg));
    let (tx, rx) = mpsc::channel::<AppEvent>();

    let (msg_win, notifier, hk_status) =
        match MessageWindow::create(tx.clone(), initial_pause, initial_undo) {
            Ok(v) => v,
            Err(err) => {
                eprintln!("[ui-privacy-redact] Failed to create Win32 message window: {err}");
                return;
            }
        };
    state.set_hotkeys(hk_status);
    println!(
        "[ui-privacy-redact] Started | hotkeys pause={} restore={}",
        hk_status.pause, hk_status.restore
    );

    let menu_tx = std::sync::Mutex::new(tx.clone());
    MenuEvent::set_event_handler(Some(Arc::new(move |ev: MenuEvent| {
        if let Ok(guard) = menu_tx.lock() {
            let _ = guard.send(AppEvent::Menu(ev.id.0));
        }
    })));

    let mut tray = match TrayController::new(&state.snapshot()) {
        Ok(t) => t,
        Err(err) => {
            eprintln!("[ui-privacy-redact] Failed to initialize system tray: {err}");
            return;
        }
    };

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("Failed to start Tokio runtime");
    let rt_handle = rt.handle().clone();

    let initial_model = state.selected_model_entry().id;
    spawn_model_loader(&rt_handle, state.clone(), notifier, initial_model);

    let worker_state = state.clone();
    let worker_rt = rt_handle.clone();
    let worker_join = thread::Builder::new()
        .name("redaction-worker".to_string())
        .spawn(move || {
            let handle_event = |ev: AppEvent| match ev {
                AppEvent::HotkeyPause => {
                    let paused = worker_state.toggle_pause();
                    println!(
                        "[ui-privacy-redact] {}",
                        if paused { "Paused" } else { "Resumed" }
                    );
                    if worker_state.config().show_toast {
                        notifier.request_toast(if paused {
                            "已暂停自动打码"
                        } else {
                            "已恢复自动打码"
                        });
                    }
                    notifier.request_tray_refresh();
                }
                AppEvent::HotkeyRestore {
                    require_active_clipboard,
                } => {
                    if let Ok(Some(showing_original)) =
                        worker_state.toggle_last_redaction(require_active_clipboard)
                    {
                        println!(
                            "[ui-privacy-redact] {}",
                            if showing_original {
                                "Undid redaction -> original screenshot on clipboard."
                            } else {
                                "Re-applied redaction -> redacted screenshot on clipboard."
                            }
                        );
                        let cfg = worker_state.config();
                        if cfg.show_toast {
                            let msg = if showing_original {
                                if cfg.hotkey_undo.is_empty() {
                                    "已还原原图".to_string()
                                } else {
                                    format!("已还原原图 · 再按 {} 恢复打码", cfg.hotkey_undo)
                                }
                            } else {
                                "已恢复打码".to_string()
                            };
                            notifier.request_toast(msg);
                        }
                        notifier.request_tray_refresh();
                    }
                }
                AppEvent::ClipboardUpdate { seq } => match worker_state.handle_clipboard_update(seq) {
                    WatchOutcome::Redacted {
                        count,
                        inference_ms,
                    } => {
                        println!(
                            "[ui-privacy-redact] Redacted {count} region(s) in {inference_ms:.1} ms."
                        );
                        let cfg = worker_state.config();
                        if cfg.show_toast {
                            let msg = if cfg.hotkey_undo.is_empty() {
                                format!("已自动打码 {count} 处")
                            } else {
                                format!("已自动打码 {count} 处 · {} 撤回", cfg.hotkey_undo)
                            };
                            notifier.request_toast(msg);
                        }
                        notifier.request_tray_refresh();
                    }
                    WatchOutcome::Clean { woke_detector } => {
                        if woke_detector {
                            notifier.request_tray_refresh();
                        }
                    }
                    WatchOutcome::Error(err) => {
                        eprintln!("[ui-privacy-redact] {err}");
                        notifier.request_tray_refresh();
                    }
                    WatchOutcome::SkippedSmall | WatchOutcome::Ignored => {}
                },
                AppEvent::Menu(id) => match id.as_str() {
                    "undo_redact" => {
                        if let Ok(Some(showing_original)) = worker_state.toggle_last_redaction(false) {
                            let cfg = worker_state.config();
                            if cfg.show_toast {
                                notifier.request_toast(if showing_original {
                                    "已还原原图"
                                } else {
                                    "已恢复打码"
                                });
                            }
                            notifier.request_tray_refresh();
                        }
                    }
                    "toggle_pause" => {
                        worker_state.toggle_pause();
                        notifier.request_tray_refresh();
                    }
                    "open_hotkeys" => {
                        notifier.request_open_hotkey_dialog();
                    }
                    "mode_blur" | "mode_mosaic" | "mode_solid" => {
                        let mode = match id.as_str() {
                            "mode_mosaic" => RedactionMode::Mosaic,
                            "mode_solid" => RedactionMode::Solid,
                            _ => RedactionMode::Blur,
                        };
                        let _ = worker_state.mutate_config(|c| c.mode = mode);
                        notifier.request_tray_refresh();
                    }
                    "conf_35" | "conf_50" | "conf_65" => {
                        let conf = match id.as_str() {
                            "conf_35" => 0.35,
                            "conf_65" => 0.65,
                            _ => 0.50,
                        };
                        let _ = worker_state.mutate_config(|c| c.conf_thresh = conf);
                        notifier.request_tray_refresh();
                    }
                    "toggle_directml" => {
                        let _ = worker_state.mutate_config(|c| c.use_directml = !c.use_directml);
                        notifier.request_tray_refresh();
                        let model_id = worker_state.selected_model_entry().id;
                        spawn_model_loader(&worker_rt, worker_state.clone(), notifier, model_id);
                    }
                    "toggle_idle_unload" => {
                        let _ = worker_state.mutate_config(|c| {
                            c.idle_unload_secs = if c.idle_unload_secs > 0 { 0 } else { 180 };
                        });
                        notifier.request_tray_refresh();
                        let model_id = worker_state.selected_model_entry().id;
                        spawn_model_loader(&worker_rt, worker_state.clone(), notifier, model_id);
                    }
                    "toggle_exclude_history" => {
                        let _ = worker_state.mutate_config(|c| {
                            c.exclude_clipboard_history = !c.exclude_clipboard_history
                        });
                        notifier.request_tray_refresh();
                    }
                    "toggle_toast" => {
                        let _ = worker_state.mutate_config(|c| c.show_toast = !c.show_toast);
                        notifier.request_tray_refresh();
                    }
                    "toggle_beep" => {
                        let _ = worker_state.mutate_config(|c| c.beep_on_redact = !c.beep_on_redact);
                        notifier.request_tray_refresh();
                    }
                    "toggle_autostart" => {
                        if let Some(auto) = build_auto_launch() {
                            let target = !worker_state.config().autostart;
                            let res = if target { auto.enable() } else { auto.disable() };
                            if res.is_ok() {
                                let _ = worker_state.mutate_config(|c| c.autostart = target);
                            }
                        }
                        notifier.request_tray_refresh();
                    }
                    "open_data_dir" => {
                        let dir = app_data_dir();
                        let _ = std::fs::create_dir_all(&dir);
                        let _ = Command::new("explorer").arg(dir).spawn();
                    }
                    "quit" => {
                        notifier.request_quit();
                    }
                    other => {
                        if let Some(cat) = other.strip_prefix("cat_") {
                            let _ = worker_state.mutate_config(|c| {
                                if let Some(pos) = c.categories.iter().position(|x| x == cat) {
                                    c.categories.remove(pos);
                                } else {
                                    c.categories.push(cat.to_string());
                                }
                            });
                            notifier.request_tray_refresh();
                        } else if let Some(s_str) = other.strip_prefix("strength_") {
                            if let Ok(val) = s_str.parse::<u32>() {
                                let _ = worker_state.mutate_config(|c| c.strength = val);
                                notifier.request_tray_refresh();
                            }
                        } else if let Some(model_id) = other.strip_prefix("model_") {
                            spawn_model_loader(
                                &worker_rt,
                                worker_state.clone(),
                                notifier,
                                model_id.to_string(),
                            );
                        }
                    }
                },
            };

            // Wake every 15s while idle to check whether the ONNX session can be unloaded to save RAM
            loop {
                match rx.recv_timeout(Duration::from_secs(15)) {
                    Ok(AppEvent::ClipboardUpdate { mut seq }) => {
                        let mut deferred = Vec::new();
                        loop {
                            match rx.recv_timeout(Duration::from_millis(35)) {
                                Ok(AppEvent::ClipboardUpdate { seq: newer }) => seq = newer,
                                Ok(other) => deferred.push(other),
                                Err(RecvTimeoutError::Timeout) => break,
                                Err(RecvTimeoutError::Disconnected) => return,
                            }
                        }
                        handle_event(AppEvent::ClipboardUpdate { seq });
                        for ev in deferred {
                            let is_quit = matches!(&ev, AppEvent::Menu(id) if id == "quit");
                            handle_event(ev);
                            if is_quit {
                                return;
                            }
                        }
                    }
                    Ok(other) => {
                        let is_quit = matches!(&other, AppEvent::Menu(id) if id == "quit");
                        handle_event(other);
                        if is_quit {
                            return;
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => {
                        if worker_state.unload_if_idle() {
                            println!("[ui-privacy-redact] Unloaded idle ONNX session to save memory.");
                            notifier.request_tray_refresh();
                        }
                    }
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
        })
        .expect("Failed to spawn worker thread");

    let mut toast = ToastWindow::new();

    msg_win.run_loop(
        || {
            tray.refresh(&state.snapshot());
        },
        |win| {
            let cur_cfg = state.config();
            let old_pause = parse_hotkey(&cur_cfg.hotkey_pause).ok().flatten();
            let old_undo = parse_hotkey(&cur_cfg.hotkey_undo).ok().flatten();

            win.suspend_hotkeys();

            let mut applied_status = None;
            let dialog_res = show_hotkey_dialog(
                &cur_cfg.hotkey_undo,
                &cur_cfg.hotkey_pause,
                |new_pause, new_undo| {
                    let st = win.apply_hotkeys(new_pause, new_undo);
                    let mut conflicts = Vec::new();
                    if new_undo.is_some() && !st.restore {
                        conflicts.push(format!(
                            "撤回快捷键（{}）",
                            new_undo.unwrap().to_canonical_string()
                        ));
                    }
                    if new_pause.is_some() && !st.pause {
                        conflicts.push(format!(
                            "暂停快捷键（{}）",
                            new_pause.unwrap().to_canonical_string()
                        ));
                    }
                    if !conflicts.is_empty() {
                        win.suspend_hotkeys();
                        return Err(format!(
                            "{} 已被其他程序占用，请更换其他组合键。",
                            conflicts.join("、")
                        ));
                    }
                    applied_status = Some(st);
                    Ok(())
                },
            );

            if let Some(res) = dialog_res {
                let _ = state.mutate_config(|c| {
                    c.hotkey_undo = res.hotkey_undo;
                    c.hotkey_pause = res.hotkey_pause;
                });
                if let Some(st) = applied_status {
                    state.set_hotkeys(st);
                }
                notifier.request_tray_refresh();
            } else {
                let st = win.apply_hotkeys(old_pause, old_undo);
                state.set_hotkeys(st);
            }
        },
        |msg| {
            toast.show(&msg);
        },
    );

    drop(toast);
    drop(tray);
    drop(tx);
    let _ = worker_join.join();
    drop(rt);
}
