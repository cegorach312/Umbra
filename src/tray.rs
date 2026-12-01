use std::sync::{Arc, Mutex};
use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::config::Preset;
use crate::icon::generate_tray_rgba;

#[derive(Debug, Clone)]
pub enum TrayAction {
    TogglePlay,
    ToggleWindow,
    SelectPreset(String),
    SetSleepMinutes(u32),
    Quit,
}

pub struct TrayController {
    tray: TrayIcon,
    play_item: MenuItem,
    presets_submenu: Submenu,
    preset_items: Vec<MenuItem>,
    preset_map: Arc<Mutex<Vec<(MenuId, String)>>>,
    playing_icon: Icon,
    paused_icon: Icon,
}

impl TrayController {
    pub fn create<F>(presets: &[Preset], is_playing: bool, mut on_action: F) -> Result<Self, String>
    where
        F: FnMut(TrayAction) + Send + 'static,
    {
        let menu = Menu::new();
        let play_item = MenuItem::new(
            if is_playing {
                "Pause Playback"
            } else {
                "Resume Playback"
            },
            true,
            None,
        );
        let play_id = play_item.id().clone();

        let presets_submenu = Submenu::new("Presets", true);
        let mut preset_items = Vec::with_capacity(presets.len());
        let mut preset_ids = Vec::with_capacity(presets.len());
        for p in presets {
            let item = MenuItem::new(&p.name, true, None);
            preset_ids.push((item.id().clone(), p.name.clone()));
            let _ = presets_submenu.append(&item);
            preset_items.push(item);
        }

        let sleep_submenu = Submenu::new("Sleep Timer", true);
        let sleep_options: [(&str, u32); 6] = [
            ("Off", 0),
            ("15 Minutes", 15),
            ("30 Minutes", 30),
            ("45 Minutes", 45),
            ("60 Minutes", 60),
            ("90 Minutes", 90),
        ];
        let mut sleep_ids: Vec<(MenuId, u32)> = Vec::new();
        for (label, mins) in sleep_options {
            let item = MenuItem::new(label, true, None);
            sleep_ids.push((item.id().clone(), mins));
            let _ = sleep_submenu.append(&item);
        }

        let open_item = MenuItem::new("Open Umbra", true, None);
        let open_id = open_item.id().clone();
        let quit_item = MenuItem::new("Quit Umbra", true, None);
        let quit_id = quit_item.id().clone();

        let _ = menu.append(&play_item);
        let _ = menu.append(&presets_submenu);
        let _ = menu.append(&sleep_submenu);
        let _ = menu.append(&PredefinedMenuItem::separator());
        let _ = menu.append(&open_item);
        let _ = menu.append(&quit_item);

        let playing_icon = Icon::from_rgba(generate_tray_rgba(32, true), 32, 32)
            .map_err(|e| format!("Failed to build playing tray icon: {e}"))?;
        let paused_icon = Icon::from_rgba(generate_tray_rgba(32, false), 32, 32)
            .map_err(|e| format!("Failed to build paused tray icon: {e}"))?;

        let initial_icon = if is_playing {
            playing_icon.clone()
        } else {
            paused_icon.clone()
        };

        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("Umbra — Ambient Noise Mixer")
            .with_icon(initial_icon)
            .build()
            .map_err(|e| format!("Failed to create tray icon: {e}"))?;

        let preset_map = Arc::new(Mutex::new(preset_ids));
        let preset_map_handler = Arc::clone(&preset_map);

        let handler = Arc::new(Mutex::new(move |act: TrayAction| {
            on_action(act);
        }));

        let handler_click = Arc::clone(&handler);
        TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                if let Ok(mut cb) = handler_click.lock() {
                    cb(TrayAction::ToggleWindow);
                }
            }
        }));

        let handler_menu = Arc::clone(&handler);
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            let id = event.id;
            if id == play_id {
                if let Ok(mut cb) = handler_menu.lock() {
                    cb(TrayAction::TogglePlay);
                }
                return;
            }
            if id == open_id {
                if let Ok(mut cb) = handler_menu.lock() {
                    cb(TrayAction::ToggleWindow);
                }
                return;
            }
            if id == quit_id {
                if let Ok(mut cb) = handler_menu.lock() {
                    cb(TrayAction::Quit);
                }
                return;
            }
            for (sid, mins) in &sleep_ids {
                if &id == sid {
                    if let Ok(mut cb) = handler_menu.lock() {
                        cb(TrayAction::SetSleepMinutes(*mins));
                    }
                    return;
                }
            }
            if let Ok(map) = preset_map_handler.lock() {
                for (pid, name) in map.iter() {
                    if &id == pid {
                        if let Ok(mut cb) = handler_menu.lock() {
                            cb(TrayAction::SelectPreset(name.clone()));
                        }
                        return;
                    }
                }
            }
        }));

        Ok(Self {
            tray,
            play_item,
            presets_submenu,
            preset_items,
            preset_map,
            playing_icon,
            paused_icon,
        })
    }

    pub fn refresh_presets(&mut self, presets: &[Preset]) {
        for old in self.preset_items.drain(..) {
            let _ = self.presets_submenu.remove(&old);
        }
        let mut ids = Vec::with_capacity(presets.len());
        for p in presets {
            let item = MenuItem::new(&p.name, true, None);
            ids.push((item.id().clone(), p.name.clone()));
            let _ = self.presets_submenu.append(&item);
            self.preset_items.push(item);
        }
        if let Ok(mut map) = self.preset_map.lock() {
            *map = ids;
        }
    }

    pub fn update_playback_state(&self, is_playing: bool, active_preset: &str, timer_badge: &str) {
        self.play_item.set_text(if is_playing {
            "Pause Playback"
        } else {
            "Resume Playback"
        });
        let icon = if is_playing {
            self.playing_icon.clone()
        } else {
            self.paused_icon.clone()
        };
        let _ = self.tray.set_icon(Some(icon));

        let status = if is_playing { "Playing" } else { "Paused" };
        let tooltip = if timer_badge.is_empty() {
            format!("Umbra — {status} ({active_preset})")
        } else {
            format!("Umbra — {status} • {timer_badge}")
        };
        let _ = self.tray.set_tooltip(Some(tooltip));
    }
}
