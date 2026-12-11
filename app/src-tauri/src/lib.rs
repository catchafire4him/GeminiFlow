mod audio;
mod commands;
mod engine;
mod gemini;
mod hotkey;
mod inject;
mod logging;
mod mic;
mod overlay;
mod control;
mod secrets;
mod sound;
mod settings;
mod single_instance;
mod startup;
mod touch;
mod store;

use std::sync::mpsc::channel;
use std::sync::Arc;

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Manager, WindowEvent};

use engine::AppState;
use settings::Settings;
use store::Store;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let Some(_instance_guard) = single_instance::acquire() else {
        return;
    };

    logging::start_session();

    let store = Arc::new(Store::open().expect("could not open the GeminiFlow database"));

    let (settings, startup_warning) = Settings::load_checked(&store);
    logging::set_debug(settings.debug_logging);
    sound::set_enabled(settings.sounds_enabled);
    sound::set_volume(settings.sound_volume);

    // One-time seed of owner domain terms into existing and fresh installs
    // without overwriting user edits (or re-adding terms the user later deletes).
    if store.get_setting("owner_vocab_seeded_v1").is_none() {
        let seeded = if store.vocabulary().is_empty() {
            store.set_vocabulary(&gemini::starter_vocabulary())
        } else {
            store.merge_vocabulary(gemini::OWNER_VOCABULARY)
        };
        if seeded.is_ok() {
            let _ = store.set_setting("owner_vocab_seeded_v1", "1");
        }
    }

    // The configuration every later line has to be read against. Without
    // it a log full of batch dictations is ambiguous: it could mean live
    // failed every time, or that live was simply switched off.
    crate::logln!(
        "[config] batch {}, live {} ({}), language {}, paste {}, speakerphone {}, \
         keep dictation audio {}, external control {}, verbose {}",
        settings.batch_model,
        if settings.use_live { "on" } else { "off" },
        settings.live_model,
        settings.language,
        settings.paste_mode,
        if settings.speakerphone { "on" } else { "off" },
        if settings.keep_dictation_audio { "on" } else { "off" },
        if settings.control_enabled { "on" } else { "off" },
        if settings.debug_logging { "on" } else { "off" },
    );

    // Aged-out dictation audio goes at launch rather than on a timer: the
    // app runs for days at a stretch, but it is also started often enough
    // that nothing lingers far past its window.
    let pruned = store.prune_dictation_audio(settings.dictation_audio_days);
    if pruned > 0 {
        crate::logln!("[store] pruned {pruned} expired dictation recordings");
    }

    // Keeps the Run entry pointing at wherever the app now lives; a moved or
    // reinstalled executable would otherwise silently stop starting.
    startup::refresh_if_enabled();
    hotkey::set_binding(&settings.hotkey);
    hotkey::set_notes_binding(&settings.notes_hotkey);
    hotkey::set_call_binding(&settings.call_hotkey);

    match store.prune(settings.retention_days) {
        Ok(n) if n > 0 => logln!("pruned {n} dictations past the retention window"),
        Err(e) => logln!("retention sweep failed: {e}"),
        _ => {}
    }

    let state = Arc::new(AppState::new(Arc::clone(&store), settings, startup_warning));

    tauri::Builder::default()
        .manage(Arc::clone(&state))
        .invoke_handler(tauri::generate_handler![
            commands::get_state,
            commands::get_startup_warning,
            commands::dismiss_startup_warning,
            commands::get_settings,
            commands::save_settings,
            commands::list_input_devices,
            commands::get_vocabulary,
            commands::save_vocabulary,
            commands::list_dictations,
            commands::delete_dictation,
            commands::has_api_key,
            commands::set_api_key,
            commands::clear_api_key,
            commands::list_notes,
            commands::get_note,
            commands::set_action_done,
            commands::list_open_action_items,
            commands::delete_note,
            commands::send_to_vscode,
            commands::ui_hotkey,
            commands::retry_note_summary,
            commands::data_stats,
            commands::open_data_folder,
            commands::recover_recordings,
            commands::orphaned_audio,
            commands::note_audio,
            commands::read_log,
            commands::test_sound,
            commands::touch_press,
            commands::touch_release,
            commands::touch_cancel,
            commands::touch_move,
            commands::touch_dragging,
            commands::touch_settle,
            commands::touch_dismiss,
            commands::mic_level,
            commands::set_mic_level,
            commands::set_mic_muted,
            commands::delete_orphaned_audio,
            commands::clear_dictations,
            commands::delete_all_notes,
        ])
        .setup(move |app| {
            build_tray(app.handle())?;

            // A login launch goes straight to the tray rather than throwing a
            // window up on every boot.
            let hidden = startup::launched_hidden()
                || state.settings.lock().map(|s| s.start_hidden).unwrap_or(false);
            if hidden {
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.hide();
                }
                logln!("started hidden to the tray");
            }

            overlay::setup(app.handle());

            // After the overlay, since it borrows that module's window
            // styling. The saved position is only a hint -- it is clamped
            // to whatever screen actually exists now.
            {
                let s = state.settings.lock();
                let (on, size, saved) = match s {
                    Ok(s) => (
                        s.touch_button,
                        s.touch_size,
                        if s.touch_placed { Some((s.touch_x, s.touch_y)) } else { None },
                    ),
                    Err(_) => (false, 88.0, None),
                };
                touch::setup(app.handle(), on, size, saved);
            }

            // The keyboard hook needs its own thread with a message pump, and
            // the engine needs a thread that is free to block on the network.
            let (tx, rx) = channel::<hotkey::Event>();
            engine::spawn(app.handle().clone(), Arc::clone(&state), rx);

            // After the engine, so a client connecting immediately finds a
            // state to read rather than a half-built one.
            if state.settings.lock().map(|s| s.control_enabled).unwrap_or(false) {
                let port = state
                    .settings
                    .lock()
                    .map(|s| s.control_port)
                    .unwrap_or(8787) as u16;
                if let Err(e) = control::start(Arc::clone(&state), port) {
                    crate::logln!("[control] could not start: {e:#}");
                }
            }

            let hook_app = app.handle().clone();
            let hook_state = Arc::clone(&state);
            std::thread::spawn(move || {
                match hotkey::install_and_pump(tx) {
                    Err(e) => {
                        // Goes to the log file, not just the console: a hook that
                        // fails to install kills every shortcut in the app, and
                        // the symptom is silence.
                        crate::logln!("[hotkey] FAILED to install: {e:#}");
                        engine::mark_hook_dead(
                            &hook_app,
                            &hook_state,
                            format!("Global keyboard hook failed to install ({e}) -- restart GeminiFlow"),
                        );
                    }
                    Ok(()) => {
                        engine::mark_hook_dead(
                            &hook_app,
                            &hook_state,
                            "Global keyboard hook stopped -- restart GeminiFlow to restore shortcuts",
                        );
                    }
                }
            });

            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing hides to the tray. This is a background tool; quitting
            // it by accident silently kills the hotkey.
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .run(tauri::generate_context!())
        .expect("error while running GeminiFlow");
}

struct TrayHandles {
    mute_mic: MenuItem<tauri::Wry>,
    toggle_note: MenuItem<tauri::Wry>,
    toggle_call: MenuItem<tauri::Wry>,
}

fn build_tray(app: &tauri::AppHandle) -> tauri::Result<()> {
    let device = app
        .try_state::<Arc<AppState>>()
        .and_then(|s| s.settings.lock().ok().and_then(|cfg| cfg.input_device.clone()));
    let initial_muted = mic::is_muted(device.as_deref()).unwrap_or(false);

    let copy_last = MenuItem::with_id(app, "copy_last", "Copy last dictation", true, None::<&str>)?;
    let mute_mic = MenuItem::with_id(
        app,
        "mute_mic",
        if initial_muted { "Unmute mic" } else { "Mute mic" },
        true,
        None::<&str>,
    )?;
    let toggle_note = MenuItem::with_id(app, "toggle_note", "Start Note", true, None::<&str>)?;
    let toggle_call = MenuItem::with_id(app, "toggle_call", "Start Call", true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let show = MenuItem::with_id(app, "show", "Open", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;

    let menu = Menu::with_items(
        app,
        &[&copy_last, &mute_mic, &toggle_note, &toggle_call, &sep, &show, &quit],
    )?;

    app.manage(TrayHandles {
        mute_mic,
        toggle_note,
        toggle_call,
    });

    TrayIconBuilder::with_id("main")
        .icon(app.default_window_icon().unwrap().clone())
        .tooltip("GeminiFlow")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        })
        .on_menu_event(|app, event| match event.id.as_ref() {
            "copy_last" => copy_last_dictation(app),
            "mute_mic" => toggle_mic_mute(app),
            "toggle_note" => hotkey::request_notes_toggle(),
            "toggle_call" => hotkey::request_call_toggle(),
            "show" => show_main_window(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .build(app)?;

    Ok(())
}

/// Keeps the tray's Start/Stop Note & Call labels in sync with engine state.
pub fn refresh_tray_state(app: &tauri::AppHandle, state: engine::State) {
    let Some(handles) = app.try_state::<TrayHandles>() else { return };
    let note_label = if state == engine::State::NoteRecording {
        "Stop Note"
    } else {
        "Start Note"
    };
    let call_label = if state == engine::State::CallRecording {
        "Stop Call"
    } else {
        "Start Call"
    };
    let _ = handles.toggle_note.set_text(note_label);
    let _ = handles.toggle_call.set_text(call_label);
}

/// Keeps the tray's Mute/Unmute mic label in sync with the Windows mic state.
pub fn refresh_tray_mic(app: &tauri::AppHandle) {
    let Some(handles) = app.try_state::<TrayHandles>() else { return };
    let device = app
        .try_state::<Arc<AppState>>()
        .and_then(|s| s.settings.lock().ok().and_then(|cfg| cfg.input_device.clone()));
    if let Ok(muted) = mic::is_muted(device.as_deref()) {
        let _ = handles
            .mute_mic
            .set_text(if muted { "Unmute mic" } else { "Mute mic" });
    }
}

fn copy_last_dictation(app: &tauri::AppHandle) {
    let Some(state) = app.try_state::<Arc<AppState>>() else { return };
    let latest = state.store.list_dictations(1);
    let Some(dictation) = latest.first() else {
        engine::set_notice(app, &state, "No dictations to copy");
        return;
    };
    match inject::copy_to_clipboard(&dictation.text) {
        Ok(()) => engine::set_notice(app, &state, "Copied last dictation"),
        Err(e) => {
            crate::logln!("[tray] copy last dictation failed: {e}");
            engine::set_notice(app, &state, format!("Could not copy: {e}"));
        }
    }
}

fn toggle_mic_mute(app: &tauri::AppHandle) {
    let Some(state) = app.try_state::<Arc<AppState>>() else { return };
    let device = state.settings.lock().ok().and_then(|s| s.input_device.clone());
    let next_muted = !mic::is_muted(device.as_deref()).unwrap_or(false);
    match mic::set_muted(device.as_deref(), next_muted) {
        Ok(()) => {
            refresh_tray_mic(app);
            engine::set_notice(
                app,
                &state,
                if next_muted {
                    "Microphone muted"
                } else {
                    "Microphone unmuted"
                },
            );
        }
        Err(e) => {
            crate::logln!("[tray] toggle mic mute failed: {e}");
            engine::set_notice(app, &state, format!("Mic mute failed: {e}"));
        }
    }
}

fn show_main_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}
