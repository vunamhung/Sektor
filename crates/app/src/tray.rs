use std::sync::Arc;

use sektor_core::{SizeUnit, format_bytes};
use sektor_platform::list_volumes;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

/// User actions triggered from the OS system tray menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    ShowWindow,
    Rescan,
    ToggleTheme,
    Quit,
}

/// Owns the OS system tray icon handle for the lifetime of the application.
pub struct SystemTray {
    _icon: TrayIcon,
}

impl SystemTray {
    /// Creates the Sektor system tray icon with a live disk free-space tooltip.
    pub fn new(unit: SizeUnit) -> anyhow::Result<(Self, async_channel::Receiver<TrayAction>)> {
        let show_item = MenuItem::new("Show Sektor", true, None);
        let rescan_item = MenuItem::new("Rescan Current Folder", true, None);
        let theme_item = MenuItem::new("Toggle Theme", true, None);
        let quit_item = MenuItem::new("Quit Sektor", true, None);

        let show_id = show_item.id().clone();
        let rescan_id = rescan_item.id().clone();
        let theme_id = theme_item.id().clone();
        let quit_id = quit_item.id().clone();

        let menu = Menu::new();
        menu.append(&show_item)?;
        menu.append(&rescan_item)?;
        menu.append(&theme_item)?;
        menu.append(&PredefinedMenuItem::separator())?;
        menu.append(&quit_item)?;

        let (tx, rx) = async_channel::unbounded();
        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            let action = if event.id == show_id {
                Some(TrayAction::ShowWindow)
            } else if event.id == rescan_id {
                Some(TrayAction::Rescan)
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

        let tooltip = build_tooltip(unit);
        let icon = build_sektor_icon()?;
        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip(tooltip)
            .with_icon(icon)
            .build()?;

        Ok((Self { _icon: tray }, rx))
    }
}

fn build_tooltip(unit: SizeUnit) -> String {
    list_volumes().into_iter().next().map_or_else(
        || "Sektor — Disk Analyzer".to_owned(),
        |vol| {
            format!(
                "Sektor — {} ({} free)",
                vol.name,
                format_bytes(vol.available_bytes, unit)
            )
        },
    )
}

fn build_sektor_icon() -> anyhow::Result<Icon> {
    const SIZE: usize = 16;
    let center = 7.5_f32;
    let mut rgba = Vec::with_capacity(SIZE * SIZE * 4);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let dx = x as f32 - center;
            let dy = y as f32 - center;
            let dist = dx.hypot(dy);
            let px_rgba = if (3.2..=7.0).contains(&dist) {
                if dx >= 0.0 && dy < 0.0 {
                    [59, 130, 246, 255] // Sector accent blue
                } else if dx < 0.0 && dy >= 0.0 {
                    [16, 185, 129, 255] // Emerald sector
                } else {
                    [139, 92, 246, 255] // Violet sector
                }
            } else {
                [0, 0, 0, 0]
            };
            rgba.extend_from_slice(&px_rgba);
        }
    }
    let size_u32 = u32::try_from(SIZE).unwrap_or(16);
    Ok(Icon::from_rgba(rgba, size_u32, size_u32)?)
}
