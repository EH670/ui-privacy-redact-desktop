#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::process::Command;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use tray_icon::menu::MenuEvent;

use ui_privacy_redact_desktop::autostart::{
    close_existing_tray_window, current_user_sid, install_admin_task, is_admin_task_installed,
    is_process_elevated, is_registry_autostart_enabled, run_elevated_self, set_registry_autostart,
    uninstall_admin_task, ARG_DISABLE_ADMIN_AUTOSTART, ARG_ENABLE_ADMIN_AUTOSTART,
};
use ui_privacy_redact_desktop::clipboard::{
    AppEvent, MessageWindow, SingleInstanceGuard, UiNotifier,
};
use ui_privacy_redact_desktop::config::{app_data_dir, load_config, save_config};
use ui_privacy_redact_desktop::detector::RedactionMode;
use ui_privacy_redact_desktop::hotkeys::{parse_hotkey, show_hotkey_dialog};
use ui_privacy_redact_desktop::i18n::{fmt_hotkey_conflict, fmt_toast_redacted, init_lang, tr};
use ui_privacy_redact_desktop::manifest::{download_and_verify_model, load_manifest};
use ui_privacy_redact_desktop::toast::ToastWindow;
use ui_privacy_redact_desktop::tray::TrayController;
use ui_privacy_redact_desktop::watcher::{AppState, WatchOutcome};

fn spawn_models_loader(
    rt: &tokio::runtime::Handle,
    state: Arc<AppState>,
    notifier: UiNotifier,
) {
    rt.spawn(async move {
        let entries = state.manifest.models.clone();
        if entries.is_empty() {
            state.set_status_error(Some(tr().err_unknown_model.to_string()));
            notifier.request_tray_refresh();
            return;
        }

        let mut verified = Vec::with_capacity(entries.len());
        for entry in entries {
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
                    eprintln!("[ui-privacy-redact] Model download error ({}): {err}", entry.id);
                    state.set_download_progress(None);
                    state.set_status_error(Some(format!("{}: {err}", tr().err_download_failed)));
                    notifier.request_tray_refresh();
                    return;
                }
            };
            verified.push((entry.id.clone(), path));
        }

        let cfg = state.config();
        let preload = cfg.idle_unload_secs == 0;
        let load_state = state.clone();
        let ids: Vec<String> = verified.iter().map(|(id, _)| id.clone()).collect();
        let load_res = tokio::task::spawn_blocking(move || {
            load_state.register_verified_models(verified, cfg.use_directml, preload)
        })
        .await;

        match load_res {
            Ok(Ok(provider)) => {
                println!(
                    "[ui-privacy-redact] Ensemble {} ready ({provider}).",
                    ids.join(" + ")
                );
            }
            Ok(Err(err)) => {
                eprintln!("[ui-privacy-redact] ONNX load error: {err}");
                state.set_status_error(Some(format!("{}: {err}", tr().err_model_load_failed)));
            }
            Err(err) => {
                state.set_status_error(Some(format!("{}: {err}", tr().err_task_interrupted)));
            }
        }
        notifier.request_tray_refresh();
    });
}

fn acquire_single_instance(wait_for_takeover: bool) -> Option<SingleInstanceGuard> {
    let attempts = if wait_for_takeover { 60 } else { 1 };
    for i in 0..attempts {
        match SingleInstanceGuard::acquire("Local\\UIPrivacyRedactDesktopSingleInstance") {
            Ok(Some(guard)) => return Some(guard),
            Ok(None) => {
                if i + 1 < attempts {
                    thread::sleep(Duration::from_millis(50));
                }
            }
            Err(err) => {
                eprintln!("[ui-privacy-redact] Single instance check error: {err}");
                return None;
            }
        }
    }
    None
}

fn main() {
    let cli_args: Vec<String> = std::env::args().collect();
    let mut takeover_toast = false;

    if let Some(cmd) = cli_args.get(1).map(|s| s.as_str()) {
        if cmd == ARG_DISABLE_ADMIN_AUTOSTART {
            if !is_process_elevated() {
                std::process::exit(1);
            }
            match uninstall_admin_task() {
                Ok(()) => std::process::exit(0),
                Err(err) => {
                    eprintln!("[ui-privacy-redact] {err}");
                    std::process::exit(2);
                }
            }
        } else if cmd == ARG_ENABLE_ADMIN_AUTOSTART {
            if !is_process_elevated() {
                std::process::exit(1);
            }
            let target_sid = cli_args
                .get(2)
                .cloned()
                .or_else(|| current_user_sid().ok())
                .unwrap_or_default();
            let exe = match std::env::current_exe() {
                Ok(p) => p,
                Err(_) => std::process::exit(2),
            };
            if target_sid.is_empty() || install_admin_task(&exe, &target_sid).is_err() {
                std::process::exit(2);
            }
            let same_user = current_user_sid()
                .map(|s| s.eq_ignore_ascii_case(&target_sid))
                .unwrap_or(false);
            if !same_user {
                // Separate admin account elevated for another user: parent instance updates its config
                std::process::exit(0);
            }
            let _ = set_registry_autostart(false);
            let mut cfg = load_config();
            cfg.autostart = true;
            cfg.elevated_autostart = true;
            let _ = save_config(&cfg);
            close_existing_tray_window();
            takeover_toast = true;
        }
    }

    let Some(_single_instance) = acquire_single_instance(takeover_toast) else {
        return;
    };

    let manifest = load_manifest().expect("embedded models-manifest.json must be valid");
    let mut cfg = load_config();
    let _lang = init_lang(&cfg.language);
    let elevated = is_process_elevated();
    if cfg.elevated_autostart {
        if elevated {
            if let (Ok(exe), Ok(sid)) = (std::env::current_exe(), current_user_sid()) {
                let _ = install_admin_task(&exe, &sid);
            }
            let _ = set_registry_autostart(false);
        }
    } else if cfg.autostart {
        // Default-on standard autostart: register (or refresh exe path if moved) in HKCU\...\Run
        if set_registry_autostart(true).is_err() {
            cfg.autostart = is_registry_autostart_enabled();
        }
        if elevated && is_admin_task_installed() {
            let _ = uninstall_admin_task();
        }
    } else if elevated && is_admin_task_installed() {
        let _ = uninstall_admin_task();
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

    spawn_models_loader(&rt_handle, state.clone(), notifier);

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
                        let s = tr();
                        notifier.request_toast(if paused {
                            s.toast_paused
                        } else {
                            s.toast_resumed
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
                        if worker_state.config().show_toast {
                            let s = tr();
                            notifier.request_toast(if showing_original {
                                s.toast_restored
                            } else {
                                s.toast_reapplied
                            });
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
                        if worker_state.config().show_toast {
                            notifier.request_toast(fmt_toast_redacted(count));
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
                                let s = tr();
                                notifier.request_toast(if showing_original {
                                    s.toast_restored
                                } else {
                                    s.toast_reapplied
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
                    "conf_30" | "conf_45" | "conf_60" => {
                        let conf = match id.as_str() {
                            "conf_30" => 0.30,
                            "conf_60" => 0.60,
                            _ => 0.45,
                        };
                        let _ = worker_state.mutate_config(|c| c.conf_thresh = conf);
                        notifier.request_tray_refresh();
                    }
                    "toggle_idle_unload" => {
                        let _ = worker_state.mutate_config(|c| {
                            c.idle_unload_secs = if c.idle_unload_secs > 0 { 0 } else { 180 };
                        });
                        notifier.request_tray_refresh();
                        spawn_models_loader(&worker_rt, worker_state.clone(), notifier);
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
                        let cur = worker_state.config();
                        if cur.autostart {
                            if cur.elevated_autostart {
                                if is_process_elevated() {
                                    if uninstall_admin_task().is_ok() {
                                        let _ = set_registry_autostart(false);
                                        let _ = worker_state.mutate_config(|c| {
                                            c.autostart = false;
                                            c.elevated_autostart = false;
                                        });
                                    }
                                    notifier.request_tray_refresh();
                                } else {
                                    let st = worker_state.clone();
                                    thread::spawn(move || {
                                        if matches!(
                                            run_elevated_self(
                                                ARG_DISABLE_ADMIN_AUTOSTART,
                                                Some(20_000),
                                            ),
                                            Ok(Some(0))
                                        ) {
                                            let _ = set_registry_autostart(false);
                                            let _ = st.mutate_config(|c| {
                                                c.autostart = false;
                                                c.elevated_autostart = false;
                                            });
                                            notifier.request_tray_refresh();
                                        }
                                    });
                                }
                            } else {
                                if set_registry_autostart(false).is_ok() {
                                    let _ = worker_state.mutate_config(|c| c.autostart = false);
                                }
                                notifier.request_tray_refresh();
                            }
                        } else {
                            if set_registry_autostart(true).is_ok() {
                                let _ = worker_state.mutate_config(|c| {
                                    c.autostart = true;
                                    c.elevated_autostart = false;
                                });
                            }
                            notifier.request_tray_refresh();
                        }
                    }
                    "toggle_elevated_autostart" => {
                        let cur = worker_state.config();
                        if !cur.elevated_autostart {
                            if is_process_elevated() {
                                if let (Ok(exe), Ok(sid)) =
                                    (std::env::current_exe(), current_user_sid())
                                {
                                    if install_admin_task(&exe, &sid).is_ok() {
                                        let _ = set_registry_autostart(false);
                                        let _ = worker_state.mutate_config(|c| {
                                            c.autostart = true;
                                            c.elevated_autostart = true;
                                        });
                                        if worker_state.config().show_toast {
                                            notifier.request_toast(tr().toast_admin_autostart_on);
                                        }
                                    }
                                }
                                notifier.request_tray_refresh();
                            } else if let Ok(sid) = current_user_sid() {
                                let st = worker_state.clone();
                                thread::spawn(move || {
                                    let args = format!("{ARG_ENABLE_ADMIN_AUTOSTART} {sid}");
                                    // On same-user split-token UAC, the elevated child closes this
                                    // process via WM_CLOSE and takes over the tray immediately.
                                    // On separate-admin UAC, the helper exits 0 and we update here.
                                    if matches!(run_elevated_self(&args, Some(20_000)), Ok(Some(0)))
                                    {
                                        let _ = set_registry_autostart(false);
                                        let _ = st.mutate_config(|c| {
                                            c.autostart = true;
                                            c.elevated_autostart = true;
                                        });
                                        if st.config().show_toast {
                                            notifier.request_toast(tr().toast_admin_autostart_on);
                                        }
                                        notifier.request_tray_refresh();
                                    }
                                });
                            }
                        } else if is_process_elevated() {
                            if uninstall_admin_task().is_ok() {
                                let _ = set_registry_autostart(true);
                                let _ = worker_state.mutate_config(|c| {
                                    c.autostart = true;
                                    c.elevated_autostart = false;
                                });
                                if worker_state.config().show_toast {
                                    notifier.request_toast(tr().toast_admin_autostart_off);
                                }
                            }
                            notifier.request_tray_refresh();
                        } else {
                            let st = worker_state.clone();
                            thread::spawn(move || {
                                if matches!(
                                    run_elevated_self(ARG_DISABLE_ADMIN_AUTOSTART, Some(20_000)),
                                    Ok(Some(0))
                                ) {
                                    let _ = set_registry_autostart(true);
                                    let _ = st.mutate_config(|c| {
                                        c.autostart = true;
                                        c.elevated_autostart = false;
                                    });
                                    if st.config().show_toast {
                                        notifier.request_toast(tr().toast_admin_autostart_off);
                                    }
                                    notifier.request_tray_refresh();
                                }
                            });
                        }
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
                            match rx.recv_timeout(Duration::from_millis(15)) {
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
    if takeover_toast && state.config().show_toast {
        notifier.request_toast(tr().toast_admin_autostart_on);
    }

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
                    let s = tr();
                    let mut conflicts = Vec::new();
                    if new_undo.is_some() && !st.restore {
                        conflicts.push(format!(
                            "{} ({})",
                            s.hk_name_undo,
                            new_undo.unwrap().to_canonical_string()
                        ));
                    }
                    if new_pause.is_some() && !st.pause {
                        conflicts.push(format!(
                            "{} ({})",
                            s.hk_name_pause,
                            new_pause.unwrap().to_canonical_string()
                        ));
                    }
                    if !conflicts.is_empty() {
                        win.suspend_hotkeys();
                        return Err(fmt_hotkey_conflict(&conflicts));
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
