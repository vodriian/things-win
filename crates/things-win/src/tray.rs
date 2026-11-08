//! Notification-area icon. GPUI has no tray support; tray-icon works because
//! GPUI's Win32 message loop pumps every window on the main thread,
//! including tray-icon's hidden one. Must be created on the main thread.

use anyhow::{Context, Result};
use gpui_kit::Global;
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    Open,
    SyncNow,
    ToggleAutostart,
    Quit,
}

pub struct Tray {
    icon: TrayIcon,
    autostart: CheckMenuItem,
}

impl Global for Tray {}

impl Tray {
    pub fn set_tooltip(&self, text: &str) {
        let _ = self.icon.set_tooltip(Some(text));
    }

    pub fn set_autostart_checked(&self, checked: bool) {
        self.autostart.set_checked(checked);
    }
}

#[path = "icon_pixels.rs"]
mod pixels;

pub fn install(autostart: bool) -> Result<(Tray, async_channel::Receiver<TrayAction>)> {
    let open = MenuItem::new("Open Things", true, None);
    let sync = MenuItem::new("Sync now", true, None);
    let auto = CheckMenuItem::new("Start with Windows", true, autostart, None);
    let quit = MenuItem::new("Quit", true, None);
    let menu = Menu::new();
    menu.append(&open)?;
    menu.append(&sync)?;
    menu.append(&PredefinedMenuItem::separator())?;
    menu.append(&auto)?;
    menu.append(&PredefinedMenuItem::separator())?;
    menu.append(&quit)?;

    let size = 32;
    let icon = Icon::from_rgba(pixels::icon_rgba(size), size, size).context("building tray icon")?;
    let tray = TrayIconBuilder::new()
        .with_icon(icon)
        .with_tooltip("Things for Windows")
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()
        .context("creating tray icon")?;

    let (tx, rx) = async_channel::unbounded();
    let ids: [(MenuId, TrayAction); 4] = [
        (open.id().clone(), TrayAction::Open),
        (sync.id().clone(), TrayAction::SyncNow),
        (auto.id().clone(), TrayAction::ToggleAutostart),
        (quit.id().clone(), TrayAction::Quit),
    ];
    let menu_tx = tx.clone();
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        if let Some((_, action)) = ids.iter().find(|(id, _)| *id == event.id) {
            let _ = menu_tx.try_send(*action);
        }
    }));
    TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| match event {
        TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. }
        | TrayIconEvent::DoubleClick { button: MouseButton::Left, .. } => {
            let _ = tx.try_send(TrayAction::Open);
        }
        _ => {}
    }));

    Ok((Tray { icon: tray, autostart: auto }, rx))
}
