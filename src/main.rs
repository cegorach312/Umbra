#![cfg_attr(not(test), windows_subsystem = "windows")]

mod audio;
mod config;
mod icon;
mod single_instance;
mod startup;
mod timers;
mod tray;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use slint::{CloseRequestResponse, ComponentHandle, Model, ModelRc, SharedString, Timer, TimerMode, VecModel};

use audio::shared::{ChannelId, ChannelParams, SharedAudioState, CHANNEL_COUNT, WAVEFORM_BINS};
use audio::{AudioEngineHandle, AudioEvent};
use config::{export_presets_to_file, import_presets_from_file, AppConfig, Preset};
use single_instance::SingleInstanceGuard;
use timers::{FocusPhase, TimerManager};
use tray::{TrayAction, TrayController};

slint::include_modules!();

thread_local! {
    static MAIN_RUNTIME: RefCell<Option<Rc<RefCell<AppRuntime>>>> = const { RefCell::new(None) };
}

struct AppRuntime {
    config: AppConfig,
    channels: [ChannelParams; CHANNEL_COUNT],
    timers: TimerManager,
    tray: Option<TrayController>,
    audio: AudioEngineHandle,
    window_visible: bool,
    config_dirty: bool,
    toast_ticks: u8,
    devices: Vec<String>,
    active_device_name: String,
    channels_model: Rc<VecModel<ChannelItem>>,
    presets_model: Rc<VecModel<PresetItem>>,
    devices_model: Rc<VecModel<DeviceItem>>,
    waveform_model: Rc<VecModel<f32>>,
}

impl AppRuntime {
    fn sync_channel_to_ui(&self, index: usize) {
        let id = ChannelId::from_index(index).expect("valid channel index");
        let meta = id.meta();
        let p = self.channels[index];
        self.channels_model.set_row_data(
            index,
            ChannelItem {
                id: index as i32,
                name: meta.name.into(),
                subtitle: meta.subtitle.into(),
                category: meta.category as i32,
                volume: p.volume,
                muted: p.muted,
                has_custom_tuning: p.has_custom_tuning(id),
                character_label: meta.character_label.into(),
            },
        );
    }

    fn sync_all_channels_to_ui_and_audio(&self, app: &UmbraApp) {
        let mut active_count = 0;
        for i in 0..CHANNEL_COUNT {
            self.audio.state.channels[i].apply(self.channels[i]);
            self.sync_channel_to_ui(i);
            if self.channels[i].volume > 0.005 {
                active_count += 1;
            }
        }
        app.set_active_channel_count(active_count);
    }

    fn refresh_presets_ui(&mut self, app: &UmbraApp) {
        let all = self.config.all_presets();
        let items: Vec<PresetItem> = all
            .iter()
            .map(|p| PresetItem {
                name: p.name.clone().into(),
                builtin: p.builtin,
                active: p.name == self.config.active_preset_name,
            })
            .collect();
        self.presets_model.set_vec(items);
        app.set_active_preset_name(self.config.active_preset_name.clone().into());
        if let Some(tray) = &mut self.tray {
            tray.refresh_presets(&all);
        }
    }

    fn refresh_devices_ui(&self, app: &UmbraApp) {
        let mut items = Vec::with_capacity(self.devices.len() + 1);
        items.push(DeviceItem {
            name: "System Default".into(),
            selected: self.config.selected_device.is_none(),
            is_default_entry: true,
        });
        for name in &self.devices {
            let selected = self
                .config
                .selected_device
                .as_deref()
                .map(|s| s == name)
                .unwrap_or(false);
            items.push(DeviceItem {
                name: name.clone().into(),
                selected,
                is_default_entry: false,
            });
        }
        self.devices_model.set_vec(items);
        let label = if self.active_device_name.is_empty() {
            "System Default".to_string()
        } else {
            self.active_device_name.clone()
        };
        app.set_active_device_label(label.into());
    }

    fn sync_timers_ui(&self, app: &UmbraApp) {
        app.set_timer_badge(self.timers.status_badge().into());
        app.set_sleep_countdown(self.timers.format_sleep_countdown().into());
        app.set_sleep_active(self.timers.sleep_remaining_secs.is_some());
        app.set_focus_phase(match self.timers.focus_phase {
            FocusPhase::Idle => 0,
            FocusPhase::Focus => 1,
            FocusPhase::Break => 2,
        });
        app.set_focus_countdown(self.timers.format_focus_countdown().into());
        app.set_focus_mins(self.timers.focus_duration_mins as i32);
        app.set_break_mins(self.timers.break_duration_mins as i32);
        app.set_focus_session(self.timers.focus_session_count as i32);
    }

    fn sync_tray_and_play_state(&self, app: &UmbraApp) {
        let playing = self.audio.state.playing.load(Ordering::Relaxed);
        app.set_is_playing(playing);
        self.audio
            .state
            .waveform_enabled
            .store(self.window_visible && playing, Ordering::Relaxed);
        if let Some(tray) = &self.tray {
            tray.update_playback_state(
                playing,
                &self.config.active_preset_name,
                &self.timers.status_badge(),
            );
        }
    }

    fn show_toast(&mut self, app: &UmbraApp, msg: impl Into<String>) {
        self.toast_ticks = 4;
        app.set_toast_message(msg.into().into());
    }

    fn persist_config_now(&mut self) {
        self.config.set_channel_array(&self.channels);
        self.config.was_playing = self.audio.state.playing.load(Ordering::Relaxed);
        self.config.focus_mins = self.timers.focus_duration_mins;
        self.config.break_mins = self.timers.break_duration_mins;
        let _ = self.config.save();
        self.config_dirty = false;
    }

    fn apply_preset_by_name(&mut self, app: &UmbraApp, name: &str) -> bool {
        let found = self
            .config
            .all_presets()
            .into_iter()
            .find(|p| p.name == name);
        let Some(preset) = found else {
            return false;
        };
        self.channels = preset.apply_to_array();
        self.config.master_volume = preset.master_volume;
        self.config.active_preset_name = preset.name.clone();
        self.audio.state.master_volume.store(preset.master_volume);
        app.set_master_volume(preset.master_volume);
        self.sync_all_channels_to_ui_and_audio(app);
        self.refresh_presets_ui(app);
        self.sync_tray_and_play_state(app);
        self.config_dirty = true;
        true
    }

    fn open_tune_sheet(&self, app: &UmbraApp, index: usize) {
        let Some(id) = ChannelId::from_index(index) else {
            return;
        };
        let meta = id.meta();
        let p = self.channels[index];
        app.set_tune_id(index as i32);
        app.set_tune_name(meta.name.into());
        app.set_tune_subtitle(meta.subtitle.into());
        app.set_tune_tone(p.tone);
        app.set_tune_stereo(p.stereo_width);
        app.set_tune_lfo_depth(p.lfo_depth);
        app.set_tune_lfo_rate(p.lfo_rate);
        app.set_tune_character(p.character);
        app.set_tune_secondary(p.secondary);
        app.set_tune_character_label(meta.character_label.into());
        app.set_tune_binaural_label(format_binaural_label(p.character, p.secondary).into());
        app.set_active_sheet(1);
    }
}

fn format_binaural_label(character: f32, secondary: f32) -> String {
    let beat = SharedAudioState::binaural_beat_hz(character);
    let carrier = SharedAudioState::binaural_carrier_hz(secondary);
    let band = if beat < 4.0 {
        "Delta"
    } else if beat < 8.0 {
        "Theta"
    } else if beat < 14.0 {
        "Alpha"
    } else if beat < 30.0 {
        "Beta"
    } else {
        "Gamma"
    };
    format!("{beat:.1} Hz {band} • {carrier:.0} Hz")
}

fn show_main_window(app: &UmbraApp, rt: &mut AppRuntime) {
    let _ = app.show();
    rt.window_visible = true;
    rt.sync_tray_and_play_state(app);
}

fn hide_main_window(app: &UmbraApp, rt: &mut AppRuntime) {
    let _ = app.hide();
    rt.window_visible = false;
    rt.sync_tray_and_play_state(app);
    rt.persist_config_now();
}

fn main() {
    let _instance_guard = match SingleInstanceGuard::acquire_or_signal_existing() {
        Some(guard) => guard,
        None => return,
    };

    let start_minimized = std::env::args().any(|a| a == "--minimized");

    let mut config = AppConfig::load();
    let os_autostart = startup::is_autostart_enabled();
    if config.launch_at_startup != os_autostart {
        config.launch_at_startup = os_autostart;
        let _ = config.save();
    }

    let app = UmbraApp::new().expect("Failed to initialize Umbra UI");
    let app_weak_wake = app.as_weak();
    let app_weak_audio = app.as_weak();
    let app_weak_tray = app.as_weak();

    let channels = config.channel_array();
    let timers = TimerManager::new(config.focus_mins, config.break_mins);

    // Prepare models
    let initial_channels: Vec<ChannelItem> = (0..CHANNEL_COUNT)
        .map(|i| {
            let id = ChannelId::from_index(i).unwrap();
            let meta = id.meta();
            let p = channels[i];
            ChannelItem {
                id: i as i32,
                name: meta.name.into(),
                subtitle: meta.subtitle.into(),
                category: meta.category as i32,
                volume: p.volume,
                muted: p.muted,
                has_custom_tuning: p.has_custom_tuning(id),
                character_label: meta.character_label.into(),
            }
        })
        .collect();
    let channels_model = Rc::new(VecModel::from(initial_channels));
    app.set_channels(ModelRc::from(channels_model.clone()));

    let presets_model = Rc::new(VecModel::default());
    app.set_presets(ModelRc::from(presets_model.clone()));

    let devices_model = Rc::new(VecModel::default());
    app.set_devices(ModelRc::from(devices_model.clone()));

    let waveform_model = Rc::new(VecModel::from(vec![0.05_f32; WAVEFORM_BINS]));
    app.set_waveform_bars(ModelRc::from(waveform_model.clone()));

    // Start Audio Engine
    let audio = AudioEngineHandle::start(
        config.selected_device.clone(),
        config.auto_pause_on_disconnect,
        move |event| {
            let weak = app_weak_audio.clone();
            let _ = slint::invoke_from_event_loop(move || {
                let Some(app) = weak.upgrade() else { return };
                MAIN_RUNTIME.with(|cell| {
                    let Some(rt_rc) = cell.borrow().clone() else { return };
                    let mut rt = rt_rc.borrow_mut();
                    match event {
                        AudioEvent::DevicesUpdated {
                            devices,
                            active_device_name,
                        } => {
                            rt.devices = devices;
                            rt.active_device_name = active_device_name;
                            rt.refresh_devices_ui(&app);
                        }
                        AudioEvent::AutoPausedDisconnect { lost_device } => {
                            rt.sync_tray_and_play_state(&app);
                            rt.show_toast(&app, format!("Paused: {lost_device} disconnected"));
                            rt.persist_config_now();
                        }
                        AudioEvent::StreamError(msg) => {
                            rt.show_toast(&app, format!("Audio warning: {msg}"));
                        }
                    }
                });
            });
        },
    );

    // Apply initial audio parameters
    audio.state.master_volume.store(config.master_volume);
    for (i, p) in channels.iter().enumerate() {
        audio.state.channels[i].apply(*p);
    }
    if start_minimized && config.was_playing {
        audio.state.playing.store(true, Ordering::Relaxed);
    }

    let initial_playing = audio.state.playing.load(Ordering::Relaxed);
    let all_presets_init = config.all_presets();

    let tray = TrayController::create(&all_presets_init, initial_playing, move |action| {
        let weak = app_weak_tray.clone();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(app) = weak.upgrade() else { return };
            MAIN_RUNTIME.with(|cell| {
                let Some(rt_rc) = cell.borrow().clone() else { return };
                let mut rt = rt_rc.borrow_mut();
                match action {
                    TrayAction::TogglePlay => {
                        let cur = rt.audio.state.playing.load(Ordering::Relaxed);
                        rt.audio.state.playing.store(!cur, Ordering::Relaxed);
                        rt.sync_tray_and_play_state(&app);
                        rt.config_dirty = true;
                    }
                    TrayAction::ToggleWindow => {
                        if rt.window_visible {
                            hide_main_window(&app, &mut rt);
                        } else {
                            show_main_window(&app, &mut rt);
                        }
                    }
                    TrayAction::SelectPreset(name) => {
                        if rt.apply_preset_by_name(&app, &name) {
                            rt.audio.state.playing.store(true, Ordering::Relaxed);
                            rt.sync_tray_and_play_state(&app);
                            rt.show_toast(&app, format!("Preset loaded: {name}"));
                        }
                    }
                    TrayAction::SetSleepMinutes(mins) => {
                        let audio_state = std::sync::Arc::clone(&rt.audio.state);
                        if mins == 0 {
                            rt.timers.cancel_sleep(&audio_state);
                            rt.show_toast(&app, "Sleep timer cancelled");
                        } else {
                            rt.timers.start_sleep(mins, &audio_state);
                            rt.show_toast(&app, format!("Sleep timer set for {mins}m"));
                        }
                        rt.sync_timers_ui(&app);
                        rt.sync_tray_and_play_state(&app);
                    }
                    TrayAction::Quit => {
                        rt.audio.state.playing.store(false, Ordering::Relaxed);
                        rt.persist_config_now();
                        let _ = slint::quit_event_loop();
                    }
                }
            });
        });
    })
    .ok();

    let rt = Rc::new(RefCell::new(AppRuntime {
        config,
        channels,
        timers,
        tray,
        audio,
        window_visible: !start_minimized,
        config_dirty: false,
        toast_ticks: 0,
        devices: Vec::new(),
        active_device_name: "System Default".to_string(),
        channels_model,
        presets_model,
        devices_model,
        waveform_model,
    }));

    MAIN_RUNTIME.with(|cell| {
        *cell.borrow_mut() = Some(Rc::clone(&rt));
    });

    // Initial UI population
    {
        let mut r = rt.borrow_mut();
        app.set_master_volume(r.config.master_volume);
        app.set_auto_pause_disconnect(r.config.auto_pause_on_disconnect);
        app.set_launch_at_startup(r.config.launch_at_startup);
        r.sync_all_channels_to_ui_and_audio(&app);
        r.refresh_presets_ui(&app);
        r.refresh_devices_ui(&app);
        r.sync_timers_ui(&app);
        r.sync_tray_and_play_state(&app);
    }

    // Wake listener when user runs second umbra.exe
    _instance_guard.spawn_wake_listener(move || {
        let weak = app_weak_wake.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(app) = weak.upgrade() {
                MAIN_RUNTIME.with(|cell| {
                    if let Some(rt_rc) = cell.borrow().clone() {
                        let mut r = rt_rc.borrow_mut();
                        show_main_window(&app, &mut r);
                    }
                });
            }
        });
    });

    // Window close -> hide to tray
    {
        let rt_c = Rc::clone(&rt);
        let weak = app.as_weak();
        app.window().on_close_requested(move || {
            if let Some(app) = weak.upgrade() {
                let mut r = rt_c.borrow_mut();
                hide_main_window(&app, &mut r);
            }
            CloseRequestResponse::HideWindow
        });
    }

    // Callbacks wiring
    {
        let rt_c = Rc::clone(&rt);
        let weak = app.as_weak();
        app.on_toggle_play(move || {
            let Some(app) = weak.upgrade() else { return };
            let mut r = rt_c.borrow_mut();
            let cur = r.audio.state.playing.load(Ordering::Relaxed);
            r.audio.state.playing.store(!cur, Ordering::Relaxed);
            r.sync_tray_and_play_state(&app);
            r.config_dirty = true;
        });
    }

    {
        let rt_c = Rc::clone(&rt);
        app.on_master_volume_changed(move |vol| {
            let mut r = rt_c.borrow_mut();
            let v = vol.clamp(0.0, 1.0);
            r.config.master_volume = v;
            r.audio.state.master_volume.store(v);
            r.config_dirty = true;
        });
    }

    {
        let rt_c = Rc::clone(&rt);
        let weak = app.as_weak();
        app.on_reset_mix(move || {
            let Some(app) = weak.upgrade() else { return };
            let mut r = rt_c.borrow_mut();
            for i in 0..CHANNEL_COUNT {
                let id = ChannelId::from_index(i).unwrap();
                r.channels[i] = ChannelParams::default_for(id);
            }
            r.config.active_preset_name = "Custom Mix".to_string();
            r.sync_all_channels_to_ui_and_audio(&app);
            r.refresh_presets_ui(&app);
            r.sync_tray_and_play_state(&app);
            r.show_toast(&app, "Mix cleared");
            r.config_dirty = true;
        });
    }

    {
        let rt_c = Rc::clone(&rt);
        let weak = app.as_weak();
        app.on_channel_volume_changed(move |id, vol| {
            let Some(app) = weak.upgrade() else { return };
            let idx = id as usize;
            if idx >= CHANNEL_COUNT {
                return;
            }
            let mut r = rt_c.borrow_mut();
            let v = vol.clamp(0.0, 1.0);
            r.channels[idx].volume = v;
            if v > 0.005 && r.channels[idx].muted {
                r.channels[idx].muted = false;
            }
            r.audio.state.channels[idx].apply(r.channels[idx]);
            r.sync_channel_to_ui(idx);
            let active_count = r.channels.iter().filter(|c| c.volume > 0.005).count() as i32;
            app.set_active_channel_count(active_count);
            if r.config.active_preset_name != "Custom Mix" {
                r.config.active_preset_name = "Custom Mix".to_string();
                r.refresh_presets_ui(&app);
            }
            r.config_dirty = true;
        });
    }

    {
        let rt_c = Rc::clone(&rt);
        let weak = app.as_weak();
        app.on_toggle_channel_mute(move |id| {
            let Some(app) = weak.upgrade() else { return };
            let idx = id as usize;
            if idx >= CHANNEL_COUNT {
                return;
            }
            let mut r = rt_c.borrow_mut();
            if r.channels[idx].volume <= 0.005 {
                r.channels[idx].volume = 0.50;
                r.channels[idx].muted = false;
            } else {
                r.channels[idx].muted = !r.channels[idx].muted;
            }
            r.audio.state.channels[idx].apply(r.channels[idx]);
            r.sync_channel_to_ui(idx);
            let active_count = r.channels.iter().filter(|c| c.volume > 0.005).count() as i32;
            app.set_active_channel_count(active_count);
            r.config_dirty = true;
        });
    }

    {
        let rt_c = Rc::clone(&rt);
        let weak = app.as_weak();
        app.on_open_channel_tune(move |id| {
            let Some(app) = weak.upgrade() else { return };
            let r = rt_c.borrow();
            r.open_tune_sheet(&app, id as usize);
        });
    }

    {
        let rt_c = Rc::clone(&rt);
        let weak = app.as_weak();
        app.on_update_tune_params(move |id, tone, stereo, lfo_depth, lfo_rate, character, secondary| {
            let Some(app) = weak.upgrade() else { return };
            let idx = id as usize;
            if idx >= CHANNEL_COUNT {
                return;
            }
            let mut r = rt_c.borrow_mut();
            r.channels[idx].tone = tone.clamp(0.0, 1.0);
            r.channels[idx].stereo_width = stereo.clamp(0.0, 1.0);
            r.channels[idx].lfo_depth = lfo_depth.clamp(0.0, 1.0);
            r.channels[idx].lfo_rate = lfo_rate.clamp(0.0, 1.0);
            r.channels[idx].character = character.clamp(0.0, 1.0);
            r.channels[idx].secondary = secondary.clamp(0.0, 1.0);
            r.audio.state.channels[idx].apply(r.channels[idx]);
            r.sync_channel_to_ui(idx);
            if idx == ChannelId::BinauralBeats as usize {
                app.set_tune_binaural_label(
                    format_binaural_label(r.channels[idx].character, r.channels[idx].secondary).into(),
                );
            }
            r.config_dirty = true;
        });
    }

    {
        let rt_c = Rc::clone(&rt);
        let weak = app.as_weak();
        app.on_set_binaural_band(move |beat_hz| {
            let Some(app) = weak.upgrade() else { return };
            let idx = ChannelId::BinauralBeats as usize;
            let mut r = rt_c.borrow_mut();
            let normalized = ((beat_hz - 1.0) / 39.0).clamp(0.0, 1.0);
            r.channels[idx].character = normalized;
            r.audio.state.channels[idx].apply(r.channels[idx]);
            r.sync_channel_to_ui(idx);
            app.set_tune_character(normalized);
            app.set_tune_binaural_label(
                format_binaural_label(normalized, r.channels[idx].secondary).into(),
            );
            r.config_dirty = true;
        });
    }

    {
        let rt_c = Rc::clone(&rt);
        let weak = app.as_weak();
        app.on_reset_channel_tune(move |id| {
            let Some(app) = weak.upgrade() else { return };
            let idx = id as usize;
            let Some(cid) = ChannelId::from_index(idx) else { return };
            let mut r = rt_c.borrow_mut();
            let vol = r.channels[idx].volume;
            let muted = r.channels[idx].muted;
            let mut defaults = ChannelParams::default_for(cid);
            defaults.volume = vol;
            defaults.muted = muted;
            r.channels[idx] = defaults;
            r.audio.state.channels[idx].apply(defaults);
            r.sync_channel_to_ui(idx);
            r.open_tune_sheet(&app, idx);
            r.config_dirty = true;
        });
    }

    {
        let rt_c = Rc::clone(&rt);
        let weak = app.as_weak();
        app.on_apply_preset(move |name: SharedString| {
            let Some(app) = weak.upgrade() else { return };
            let mut r = rt_c.borrow_mut();
            if r.apply_preset_by_name(&app, name.as_str()) {
                app.set_active_sheet(0);
                r.show_toast(&app, format!("Loaded preset: {name}"));
                r.persist_config_now();
            }
        });
    }

    {
        let rt_c = Rc::clone(&rt);
        let weak = app.as_weak();
        app.on_save_preset(move |name: SharedString| {
            let Some(app) = weak.upgrade() else { return };
            let trimmed = name.trim().to_string();
            if trimmed.is_empty() {
                return;
            }
            let mut r = rt_c.borrow_mut();
            let new_preset = Preset::from_array(
                trimmed.clone(),
                false,
                r.config.master_volume,
                &r.channels,
            );
            if let Some(existing) = r.config.custom_presets.iter_mut().find(|p| p.name == trimmed) {
                *existing = new_preset;
            } else {
                r.config.custom_presets.push(new_preset);
            }
            r.config.active_preset_name = trimmed.clone();
            r.refresh_presets_ui(&app);
            r.sync_tray_and_play_state(&app);
            r.show_toast(&app, format!("Saved preset: {trimmed}"));
            r.persist_config_now();
        });
    }

    {
        let rt_c = Rc::clone(&rt);
        let weak = app.as_weak();
        app.on_delete_preset(move |name: SharedString| {
            let Some(app) = weak.upgrade() else { return };
            let mut r = rt_c.borrow_mut();
            r.config.custom_presets.retain(|p| p.name != name.as_str());
            if r.config.active_preset_name == name.as_str() {
                r.config.active_preset_name = "Custom Mix".to_string();
            }
            r.refresh_presets_ui(&app);
            r.sync_tray_and_play_state(&app);
            r.persist_config_now();
        });
    }

    {
        let rt_c = Rc::clone(&rt);
        let weak = app.as_weak();
        app.on_export_presets(move || {
            let Some(app) = weak.upgrade() else { return };
            let mut r = rt_c.borrow_mut();
            let to_export = if r.config.custom_presets.is_empty() {
                r.config.all_presets()
            } else {
                r.config.custom_presets.clone()
            };
            if let Some(path) = rfd::FileDialog::new()
                .add_filter("Umbra Presets JSON", &["json"])
                .set_file_name("umbra-presets.json")
                .save_file()
            {
                match export_presets_to_file(&path, &to_export) {
                    Ok(count) => r.show_toast(&app, format!("Exported {count} presets")),
                    Err(e) => r.show_toast(&app, e),
                }
            }
        });
    }

    {
        let rt_c = Rc::clone(&rt);
        let weak = app.as_weak();
        app.on_import_presets(move || {
            let Some(app) = weak.upgrade() else { return };
            let mut r = rt_c.borrow_mut();
            if let Some(path) = rfd::FileDialog::new()
                .add_filter("Umbra Presets JSON", &["json"])
                .pick_file()
            {
                match import_presets_from_file(&path) {
                    Ok(imported) => {
                        let count = imported.len();
                        for p in imported {
                            if let Some(existing) = r.config.custom_presets.iter_mut().find(|x| x.name == p.name) {
                                *existing = p;
                            } else {
                                r.config.custom_presets.push(p);
                            }
                        }
                        r.refresh_presets_ui(&app);
                        r.persist_config_now();
                        r.show_toast(&app, format!("Imported {count} presets"));
                    }
                    Err(e) => r.show_toast(&app, e),
                }
            }
        });
    }

    // Timers callbacks
    {
        let rt_c = Rc::clone(&rt);
        let weak = app.as_weak();
        app.on_start_sleep_timer(move |mins| {
            let Some(app) = weak.upgrade() else { return };
            let mut r = rt_c.borrow_mut();
            let audio_state = std::sync::Arc::clone(&r.audio.state);
            r.timers.start_sleep(mins.max(0) as u32, &audio_state);
            r.sync_timers_ui(&app);
            r.sync_tray_and_play_state(&app);
            r.show_toast(&app, format!("Sleep timer: {mins}m"));
        });
    }

    {
        let rt_c = Rc::clone(&rt);
        let weak = app.as_weak();
        app.on_cancel_sleep_timer(move || {
            let Some(app) = weak.upgrade() else { return };
            let mut r = rt_c.borrow_mut();
            let audio_state = std::sync::Arc::clone(&r.audio.state);
            r.timers.cancel_sleep(&audio_state);
            r.sync_timers_ui(&app);
            r.sync_tray_and_play_state(&app);
        });
    }

    {
        let rt_c = Rc::clone(&rt);
        let weak = app.as_weak();
        app.on_adjust_focus_durations(move |df, db| {
            let Some(app) = weak.upgrade() else { return };
            let mut r = rt_c.borrow_mut();
            r.timers.focus_duration_mins = (r.timers.focus_duration_mins as i32 + df).clamp(5, 120) as u32;
            r.timers.break_duration_mins = (r.timers.break_duration_mins as i32 + db).clamp(1, 30) as u32;
            r.sync_timers_ui(&app);
            r.config_dirty = true;
        });
    }

    {
        let rt_c = Rc::clone(&rt);
        let weak = app.as_weak();
        app.on_start_focus_timer(move || {
            let Some(app) = weak.upgrade() else { return };
            let mut r = rt_c.borrow_mut();
            let audio_state = std::sync::Arc::clone(&r.audio.state);
            r.timers.start_focus(&audio_state);
            r.sync_timers_ui(&app);
            r.sync_tray_and_play_state(&app);
        });
    }

    {
        let rt_c = Rc::clone(&rt);
        let weak = app.as_weak();
        app.on_skip_focus_phase(move || {
            let Some(app) = weak.upgrade() else { return };
            let mut r = rt_c.borrow_mut();
            let audio_state = std::sync::Arc::clone(&r.audio.state);
            r.timers.skip_focus_phase(&audio_state);
            r.sync_timers_ui(&app);
            r.sync_tray_and_play_state(&app);
        });
    }

    {
        let rt_c = Rc::clone(&rt);
        let weak = app.as_weak();
        app.on_stop_focus_timer(move || {
            let Some(app) = weak.upgrade() else { return };
            let mut r = rt_c.borrow_mut();
            let audio_state = std::sync::Arc::clone(&r.audio.state);
            r.timers.stop_focus(&audio_state);
            r.sync_timers_ui(&app);
            r.sync_tray_and_play_state(&app);
        });
    }

    // Settings callbacks
    {
        let rt_c = Rc::clone(&rt);
        let weak = app.as_weak();
        app.on_select_device(move |name: SharedString, is_default| {
            let Some(app) = weak.upgrade() else { return };
            let mut r = rt_c.borrow_mut();
            r.config.selected_device = if is_default {
                None
            } else {
                Some(name.to_string())
            };
            r.audio.select_device(r.config.selected_device.clone());
            r.refresh_devices_ui(&app);
            r.persist_config_now();
        });
    }

    {
        let rt_c = Rc::clone(&rt);
        app.on_refresh_devices(move || {
            rt_c.borrow().audio.refresh_devices();
        });
    }

    {
        let rt_c = Rc::clone(&rt);
        app.on_toggle_auto_pause(move |enabled| {
            let mut r = rt_c.borrow_mut();
            r.config.auto_pause_on_disconnect = enabled;
            r.audio.set_auto_pause(enabled);
            r.persist_config_now();
        });
    }

    {
        let rt_c = Rc::clone(&rt);
        let weak = app.as_weak();
        app.on_toggle_autostart(move |enabled| {
            let Some(app) = weak.upgrade() else { return };
            let mut r = rt_c.borrow_mut();
            match startup::set_autostart_enabled(enabled) {
                Ok(()) => {
                    r.config.launch_at_startup = enabled;
                    r.persist_config_now();
                }
                Err(err) => {
                    app.set_launch_at_startup(!enabled);
                    r.show_toast(&app, err);
                }
            }
        });
    }

    {
        let rt_c = Rc::clone(&rt);
        app.on_quit_app(move || {
            let mut r = rt_c.borrow_mut();
            r.audio.state.playing.store(false, Ordering::Relaxed);
            r.persist_config_now();
            let _ = slint::quit_event_loop();
        });
    }

    // 30 Hz Waveform UI Timer (no-op when minimized to tray or paused!)
    let wave_timer = Timer::default();
    {
        let rt_c = Rc::clone(&rt);
        wave_timer.start(TimerMode::Repeated, Duration::from_millis(33), move || {
            let r = rt_c.borrow();
            if !r.window_visible || !r.audio.state.playing.load(Ordering::Relaxed) {
                return;
            }
            for i in 0..WAVEFORM_BINS {
                let val = r.audio.state.waveform_bars[i].load();
                r.waveform_model.set_row_data(i, val);
            }
        });
    }

    // 1 Hz Timer for Sleep/Pomodoro, toast expiration, and debounced config save
    let sec_timer = Timer::default();
    {
        let rt_c = Rc::clone(&rt);
        let weak = app.as_weak();
        sec_timer.start(TimerMode::Repeated, Duration::from_secs(1), move || {
            let Some(app) = weak.upgrade() else { return };
            let mut r = rt_c.borrow_mut();
            let audio_state = std::sync::Arc::clone(&r.audio.state);
            let outcome = r.timers.tick_one_second(&audio_state);

            if outcome.sleep_completed {
                r.sync_tray_and_play_state(&app);
                r.show_toast(&app, "Sleep timer finished — faded out");
                r.persist_config_now();
            }
            if let Some(phase) = outcome.focus_phase_changed {
                r.sync_tray_and_play_state(&app);
                match phase {
                    FocusPhase::Break => r.show_toast(&app, "Focus complete — enjoy your break"),
                    FocusPhase::Focus => r.show_toast(&app, "Break over — back to focus"),
                    FocusPhase::Idle => {}
                }
            }

            if r.window_visible || outcome.sleep_completed || outcome.focus_phase_changed.is_some() {
                r.sync_timers_ui(&app);
            } else if r.timers.sleep_remaining_secs.is_some() || r.timers.focus_phase != FocusPhase::Idle {
                // Keep tray tooltip timer accurate even when hidden
                r.sync_tray_and_play_state(&app);
            }

            if r.toast_ticks > 0 {
                r.toast_ticks -= 1;
                if r.toast_ticks == 0 {
                    app.set_toast_message("".into());
                }
            }

            if r.config_dirty {
                r.persist_config_now();
            }
        });
    }

    if !start_minimized {
        let _ = app.show();
    }

    slint::run_event_loop_until_quit().expect("Event loop failed");
}
