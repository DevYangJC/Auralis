use crate::listener;
use crate::settings;
use crate::{AppState, request_quit, show_window};
use std::sync::atomic::Ordering;
use tauri::Manager;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

pub fn build(app: &tauri::AppHandle) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show", "显示主窗口", true, None::<&str>)?;
    let start = MenuItem::with_id(app, "start", "开始监听", true, None::<&str>)?;
    let stop = MenuItem::with_id(app, "stop", "停止监听", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "退出 Auralis", true, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[
            &show,
            &start,
            &stop,
            &PredefinedMenuItem::separator(app)?,
            &quit,
        ],
    )?;
    let icon = app
        .default_window_icon()
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("the Auralis window icon is missing"))?;
    TrayIconBuilder::with_id("main")
        .icon(icon)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .tooltip("Auralis")
        .on_menu_event(move |app, event| match event.id().as_ref() {
            "show" => show_window(app),
            "start" => background_action(app, true),
            "stop" => background_action(app, false),
            "quit" => request_quit(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_window(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}

fn background_action(app: &tauri::AppHandle, start: bool) {
    let app = app.clone();
    std::thread::spawn(move || {
        let state = app.state::<AppState>();
        let _guard = state
            .settings_lock
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if state.exit_phase.load(Ordering::Acquire) != 0 {
            return;
        }
        let result = if start {
            listener::start(
                &app,
                &state.paths,
                &state.child,
                &settings::load(&state.paths),
            )
        } else {
            listener::stop(&app, &state.paths, &state.child)
        };
        if result.is_err() {
            show_window(&app);
        }
    });
}
