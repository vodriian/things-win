#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! Things for Windows: a Things 3 client that syncs with Things Cloud. It reads
//! everything and can complete and add to-dos once editing is turned on.

mod app_state;
mod assets;
mod autostart;
mod demo;
mod notify;
mod runtime;
mod settings;
mod tray;
mod ui;
mod winutil;

use gpui_kit::{
    component::{Theme, TitleBar},
    *,
};
use things_core::{paths, sync::Cadence};

use crate::{
    app_state::{AppState, GlobalAppState},
    settings::Settings,
    tray::{Tray, TrayAction},
    ui::MainView,
};

fn init_logging() -> Option<tracing_appender::non_blocking::WorkerGuard> {
    let dir = paths::logs_dir().ok()?;
    std::fs::create_dir_all(&dir).ok()?;
    let appender = tracing_appender::rolling::daily(dir, "things-win.log");
    let (writer, guard) = tracing_appender::non_blocking(appender);
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,things_core=info,things_cloud=info".into()),
        )
        .with_ansi(false)
        .with_writer(writer)
        .init();
    Some(guard)
}

fn main() {
    if std::env::args().any(|a| a == "--quit") {
        winutil::request_quit();
        return;
    }
    if !winutil::acquire_single_instance() {
        return;
    }
    let _log_guard = init_logging();
    let start_minimized = std::env::args().any(|a| a == "--minimized");
    let demo = std::env::args().any(|a| a == "--demo");
    tracing::info!(version = env!("CARGO_PKG_VERSION"), start_minimized, "starting");

    application()
        .with_assets(crate::assets::AppAssets)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            init(cx);
            cx.set_app_identity("ThingsWin.Things", winutil::WINDOW_TITLE);
            runtime::init(cx);
            ui::bind_keys(cx);

            let settings = Settings::load();
            let autostart = settings.start_with_windows;
            if let Err(e) = autostart::set_enabled(autostart) {
                tracing::warn!("autostart: {e:#}");
            }

            let state = cx.new(|cx| if demo { AppState::new_demo(settings, cx) } else { AppState::new(settings, cx) });
            cx.set_global(GlobalAppState(state.clone()));

            match tray::install(autostart) {
                Ok((tray, actions)) => {
                    cx.set_global(tray);
                    listen_tray(actions, state.clone(), cx);
                }
                Err(e) => tracing::error!("tray icon unavailable: {e:#}"),
            }
            let quit_requests = winutil::quit_requests();
            cx.spawn(async move |cx| {
                if quit_requests.recv().await.is_ok() {
                    tracing::info!("quit requested by another process");
                    cx.update(quit);
                }
            })
            .detach();

            update_tray_tooltip(&state, cx);
            cx.observe(&state, |state, cx| update_tray_tooltip(&state, cx)).detach();

            notify::start(state.clone(), cx);
            let toast_state = state.clone();
            cx.on_system_notification_response(move |response, cx| {
                if let Some(task) = notify::task_for_tag(&response.tag) {
                    toast_state.update(cx, |s, cx| {
                        s.focus_request = Some(task.into());
                        cx.notify();
                    });
                }
                show_main_window(cx);
            });

            open_main_window(state, start_minimized, cx);
        });
}

fn open_main_window(state: Entity<AppState>, start_minimized: bool, cx: &mut App) {
    let bounds = Bounds::centered(None, size(px(1100.), px(760.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_background: WindowBackgroundAppearance::MicaBackdrop,
        window_min_size: Some(size(px(720.), px(480.))),
        titlebar: Some(TitlebarOptions {
            title: Some(winutil::WINDOW_TITLE.into()),
            ..TitleBar::title_bar_options()
        }),
        show: !start_minimized,
        focus: !start_minimized,
        ..TitleBar::window_options()
    };
    let result = open_window(options, cx, |window, cx| {
        Theme::sync_system_appearance(Some(window), cx);
        window
            .observe_window_appearance(|window, cx| Theme::sync_system_appearance(Some(window), cx))
            .detach();

        let hwnd = winutil::hwnd_of(window);
        state.update(cx, |s, _| s.hwnd = hwnd);

        // Closing the window hides it to the tray unless that's turned off.
        let close_state = state.clone();
        window.on_window_should_close(cx, move |_window, cx| {
            let (close_to_tray, hwnd) = close_state.read_with(cx, |s, _| (s.settings.close_to_tray, s.hwnd));
            if close_to_tray && cx.has_global::<Tray>() {
                if let Some(hwnd) = hwnd {
                    winutil::hide(hwnd);
                }
                close_state.read(cx).set_cadence(Cadence::Background);
                false
            } else {
                quit(cx);
                true
            }
        });

        cx.new(|cx| MainView::new(state.clone(), window, cx))
    });
    if let Err(e) = result {
        tracing::error!("opening main window: {e:#}");
        cx.quit();
    } else if start_minimized {
        let s = cx.global::<GlobalAppState>().0.clone();
        s.read(cx).set_cadence(Cadence::Background);
    }
}

fn show_main_window(cx: &mut App) {
    let state = cx.global::<GlobalAppState>().0.clone();
    let hwnd = state.read(cx).hwnd;
    if let Some(hwnd) = hwnd {
        winutil::show(hwnd);
    }
    let s = state.read(cx);
    s.set_cadence(Cadence::Foreground);
    s.sync_now();
}

fn quit(cx: &mut App) {
    if cx.has_global::<GlobalAppState>() {
        cx.global::<GlobalAppState>().0.read(cx).shutdown();
    }
    cx.quit();
}

fn listen_tray(actions: async_channel::Receiver<TrayAction>, state: Entity<AppState>, cx: &mut App) {
    cx.spawn(async move |cx| {
        while let Ok(action) = actions.recv().await {
            cx.update(|cx| match action {
                TrayAction::Open => show_main_window(cx),
                TrayAction::SyncNow => state.read(cx).sync_now(),
                TrayAction::ToggleAutostart => {
                    let enabled = state.update(cx, |s, _| {
                        s.settings.start_with_windows = !s.settings.start_with_windows;
                        if let Err(e) = s.settings.save() {
                            tracing::warn!("saving settings: {e:#}");
                        }
                        s.settings.start_with_windows
                    });
                    if let Err(e) = autostart::set_enabled(enabled) {
                        tracing::warn!("autostart: {e:#}");
                    }
                    cx.global::<Tray>().set_autostart_checked(enabled);
                }
                TrayAction::Quit => quit(cx),
            });
        }
    })
    .detach();
}

fn update_tray_tooltip(state: &Entity<AppState>, cx: &mut App) {
    if !cx.has_global::<Tray>() {
        return;
    }
    let s = state.read(cx);
    let text = if s.is_signed_in() {
        let counts = things_core::views::counts(&s.snapshot, s.today);
        format!("Things: Today {}, Inbox {}", counts.today, counts.inbox)
    } else {
        "Things: not signed in".to_string()
    };
    cx.global::<Tray>().set_tooltip(&text);
}
