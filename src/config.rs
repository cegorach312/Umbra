use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::audio::shared::{ChannelId, ChannelParams, CHANNEL_COUNT, CHANNEL_METAS};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Preset {
    pub name: String,
    pub builtin: bool,
    pub master_volume: f32,
    pub channels: BTreeMap<String, ChannelParams>,
}

impl Preset {
    pub fn apply_to_array(&self) -> [ChannelParams; CHANNEL_COUNT] {
        std::array::from_fn(|i| {
            let id = ChannelId::from_index(i).expect("valid index");
            let meta = id.meta();
            self.channels
                .get(meta.key)
                .copied()
                .map(ChannelParams::clamped)
                .unwrap_or_else(|| ChannelParams::default_for(id))
        })
    }

    pub fn from_array(name: String, builtin: bool, master_volume: f32, arr: &[ChannelParams; CHANNEL_COUNT]) -> Self {
        let mut channels = BTreeMap::new();
        for (i, p) in arr.iter().enumerate() {
            if p.volume > 0.001 || p.has_custom_tuning(ChannelId::from_index(i).unwrap()) {
                channels.insert(CHANNEL_METAS[i].key.to_string(), p.clamped());
            }
        }
        Self {
            name,
            builtin,
            master_volume: master_volume.clamp(0.0, 1.0),
            channels,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub master_volume: f32,
    pub selected_device: Option<String>,
    pub auto_pause_on_disconnect: bool,
    pub launch_at_startup: bool,
    pub was_playing: bool,
    pub active_preset_name: String,
    pub focus_mins: u32,
    pub break_mins: u32,
    pub channels: BTreeMap<String, ChannelParams>,
    pub custom_presets: Vec<Preset>,
}

impl Default for AppConfig {
    fn default() -> Self {
        let presets = builtin_presets();
        let starter = &presets[0];
        Self {
            master_volume: starter.master_volume,
            selected_device: None,
            auto_pause_on_disconnect: true,
            launch_at_startup: false,
            was_playing: false,
            active_preset_name: starter.name.clone(),
            focus_mins: 25,
            break_mins: 5,
            channels: starter.channels.clone(),
            custom_presets: Vec::new(),
        }
    }
}

impl AppConfig {
    pub fn config_path() -> PathBuf {
        let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
        base.join("Umbra").join("config.json")
    }

    pub fn load() -> Self {
        let path = Self::config_path();
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Ok(mut parsed) = serde_json::from_str::<AppConfig>(&raw) {
                parsed.sanitize();
                return parsed;
            }
        }
        let cfg = Self::default();
        let _ = cfg.save();
        cfg
    }

    pub fn save(&self) -> Result<(), String> {
        let path = Self::config_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("Cannot create config dir: {e}"))?;
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| format!("Failed to serialize config: {e}"))?;
        fs::write(&path, json).map_err(|e| format!("Failed to write config: {e}"))
    }

    pub fn sanitize(&mut self) {
        if !self.master_volume.is_finite() {
            self.master_volume = 0.75;
        }
        self.master_volume = self.master_volume.clamp(0.0, 1.0);
        self.focus_mins = self.focus_mins.clamp(1, 180);
        self.break_mins = self.break_mins.clamp(1, 60);
        for p in self.channels.values_mut() {
            *p = p.clamped();
        }
        for preset in &mut self.custom_presets {
            preset.builtin = false;
            preset.master_volume = if preset.master_volume.is_finite() {
                preset.master_volume.clamp(0.0, 1.0)
            } else {
                0.75
            };
            for p in preset.channels.values_mut() {
                *p = p.clamped();
            }
        }
    }

    pub fn channel_array(&self) -> [ChannelParams; CHANNEL_COUNT] {
        std::array::from_fn(|i| {
            let id = ChannelId::from_index(i).expect("valid index");
            let meta = id.meta();
            self.channels
                .get(meta.key)
                .copied()
                .map(ChannelParams::clamped)
                .unwrap_or_else(|| ChannelParams::default_for(id))
        })
    }

    pub fn set_channel_array(&mut self, arr: &[ChannelParams; CHANNEL_COUNT]) {
        self.channels.clear();
        for (i, p) in arr.iter().enumerate() {
            self.channels
                .insert(CHANNEL_METAS[i].key.to_string(), p.clamped());
        }
    }

    pub fn all_presets(&self) -> Vec<Preset> {
        let mut all = builtin_presets();
        all.extend(self.custom_presets.clone());
        all
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct PresetBundle {
    version: u32,
    presets: Vec<Preset>,
}

pub fn export_presets_to_file(path: &Path, presets: &[Preset]) -> Result<usize, String> {
    let exportable: Vec<Preset> = presets
        .iter()
        .cloned()
        .map(|mut p| {
            p.builtin = false;
            p
        })
        .collect();
    let count = exportable.len();
    let bundle = PresetBundle {
        version: 1,
        presets: exportable,
    };
    let json = serde_json::to_string_pretty(&bundle)
        .map_err(|e| format!("Failed to serialize presets: {e}"))?;
    fs::write(path, json).map_err(|e| format!("Failed to write file: {e}"))?;
    Ok(count)
}

pub fn import_presets_from_file(path: &Path) -> Result<Vec<Preset>, String> {
    let raw = fs::read_to_string(path).map_err(|e| format!("Failed to read file: {e}"))?;

    let mut imported = if let Ok(bundle) = serde_json::from_str::<PresetBundle>(&raw) {
        bundle.presets
    } else if let Ok(list) = serde_json::from_str::<Vec<Preset>>(&raw) {
        list
    } else if let Ok(single) = serde_json::from_str::<Preset>(&raw) {
        vec![single]
    } else {
        return Err("Unrecognized Umbra preset JSON format".to_string());
    };

    for preset in &mut imported {
        preset.builtin = false;
        preset.name = preset.name.trim().to_string();
        if preset.name.is_empty() {
            preset.name = "Imported Mix".to_string();
        }
        preset.master_volume = if preset.master_volume.is_finite() {
            preset.master_volume.clamp(0.0, 1.0)
        } else {
            0.75
        };
        for p in preset.channels.values_mut() {
            *p = p.clamped();
        }
    }
    Ok(imported)
}

pub fn builtin_presets() -> Vec<Preset> {
    let make = |name: &str, master: f32, entries: &[(ChannelId, f32, Option<fn(&mut ChannelParams)>)]| -> Preset {
        let mut channels = BTreeMap::new();
        for (id, vol, tweak) in entries {
            let mut p = ChannelParams::default_for(*id);
            p.volume = *vol;
            if let Some(f) = tweak {
                f(&mut p);
            }
            channels.insert(id.meta().key.to_string(), p);
        }
        Preset {
            name: name.to_string(),
            builtin: true,
            master_volume: master,
            channels,
        }
    };

    vec![
        make(
            "Deep Brown",
            0.78,
            &[(ChannelId::BrownNoise, 0.78, Some(|p| {
                p.tone = 0.42;
                p.character = 0.60;
            }))],
        ),
        make(
            "Velvet Rain",
            0.76,
            &[
                (ChannelId::BrownNoise, 0.56, Some(|p| p.tone = 0.40)),
                (ChannelId::Rain, 0.48, Some(|p| {
                    p.tone = 0.50;
                    p.character = 0.45;
                })),
            ],
        ),
        make(
            "Midnight Ocean",
            0.78,
            &[
                (ChannelId::BrownNoise, 0.36, Some(|p| p.tone = 0.36)),
                (ChannelId::OceanWaves, 0.68, Some(|p| p.character = 0.40)),
                (ChannelId::Wind, 0.22, Some(|p| p.tone = 0.42)),
            ],
        ),
        make(
            "Alpha Focus",
            0.74,
            &[
                (ChannelId::PinkNoise, 0.36, None),
                (ChannelId::GreenNoise, 0.28, None),
                (ChannelId::BinauralBeats, 0.22, Some(|p| {
                    p.character = 9.0 / 39.0; // 10 Hz Alpha
                    p.secondary = 1.0 / 3.0;  // 200 Hz carrier
                })),
            ],
        ),
        make(
            "Library Hush",
            0.75,
            &[
                (ChannelId::GreyNoise, 0.42, Some(|p| p.tone = 0.45)),
                (ChannelId::AmbientDrone, 0.26, Some(|p| p.tone = 0.40)),
                (ChannelId::Rain, 0.20, Some(|p| p.tone = 0.42)),
            ],
        ),
        make(
            "Nordic Wind",
            0.76,
            &[
                (ChannelId::BrownNoise, 0.44, Some(|p| p.tone = 0.42)),
                (ChannelId::Wind, 0.56, Some(|p| p.character = 0.55)),
                (ChannelId::AmbientDrone, 0.20, Some(|p| p.character = 0.28)),
            ],
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_export_and_import_roundtrip() {
        let presets = builtin_presets();
        let tmp = std::env::temp_dir().join("umbra_preset_roundtrip_test.json");
        let count = export_presets_to_file(&tmp, &presets).expect("export");
        assert_eq!(count, presets.len());

        let loaded = import_presets_from_file(&tmp).expect("import");
        assert_eq!(loaded.len(), presets.len());
        assert_eq!(loaded[0].name, "Deep Brown");
        assert!(!loaded[0].builtin);

        let _ = fs::remove_file(&tmp);
    }

    #[test]
    fn import_clamps_out_of_range_values() {
        let tmp = std::env::temp_dir().join("umbra_preset_clamp_test.json");
        let bad_json = r#"{
            "name": "  Extreme  ",
            "builtin": true,
            "master_volume": 4.5,
            "channels": {
                "brown_noise": {
                    "volume": 2.0,
                    "muted": false,
                    "tone": -1.0,
                    "stereo_width": 0.5,
                    "lfo_depth": 0.0,
                    "lfo_rate": 0.2,
                    "character": 1.2,
                    "secondary": 0.5
                }
            }
        }"#;
        fs::write(&tmp, bad_json).unwrap();
        let loaded = import_presets_from_file(&tmp).unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].name, "Extreme");
        assert!(!loaded[0].builtin);
        assert_eq!(loaded[0].master_volume, 1.0);
        let br = loaded[0].channels.get("brown_noise").unwrap();
        assert_eq!(br.volume, 1.0);
        assert_eq!(br.tone, 0.0);
        assert_eq!(br.character, 1.0);
        let _ = fs::remove_file(&tmp);
    }
}
