use std::sync::Arc;

use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

/// User actions triggered from the OS system tray menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    ShowWindow,
    ToggleTheme,
    Quit,
}

/// Owns the OS system tray icon handle for the lifetime of the application.
pub struct SystemTray {
    _icon: TrayIcon,
}

impl SystemTray {
    /// Creates the system tray icon and returns a receiver for menu actions.
    pub fn new() -> anyhow::Result<(Self, async_channel::Receiver<TrayAction>)> {
        let show_item = MenuItem::new("Show Window", true, None);
        let theme_item = MenuItem::new("Toggle Theme", true, None);
        let quit_item = MenuItem::new("Quit", true, None);

        let show_id = show_item.id().clone();
        let theme_id = theme_item.id().clone();
        let quit_id = quit_item.id().clone();

        let menu = Menu::new();
        menu.append(&show_item)?;
        menu.append(&theme_item)?;
        menu.append(&PredefinedMenuItem::separator())?;
        menu.append(&quit_item)?;

        let (tx, rx) = async_channel::unbounded();
        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            let action = if event.id == show_id {
                Some(TrayAction::ShowWindow)
            } else if event.id == theme_id {
                Some(TrayAction::ToggleTheme)
            } else if event.id == quit_id {
                Some(TrayAction::Quit)
            } else {
                None
            };
            if let Some(action) = action {
                let _ = tx.try_send(action);
            }
        })));

        let icon = build_default_icon()?;
        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("Rust GPUI Boilerplate")
            .with_icon(icon)
            .build()?;

        Ok((Self { _icon: tray }, rx))
    }
}

fn build_default_icon() -> anyhow::Result<Icon> {
    const SIZE: u32 = 16;
    let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let border = x == 0 || y == 0 || x == SIZE - 1 || y == SIZE - 1;
            let inner = (5..11).contains(&x) && (5..11).contains(&y);
            if border {
                rgba.extend_from_slice(&[0, 0, 0, 0]);
            } else if inner {
                rgba.extend_from_slice(&[255, 255, 255, 255]);
            } else {
                rgba.extend_from_slice(&[59, 130, 246, 255]);
            }
        }
    }
    Ok(Icon::from_rgba(rgba, SIZE, SIZE)?)
}
