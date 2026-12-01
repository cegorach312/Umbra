use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

pub const CHANNEL_COUNT: usize = 12;
pub const WAVEFORM_BINS: usize = 36;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum ChannelCategory {
    Noises = 0,
    Nature = 1,
    Rhythms = 2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(usize)]
pub enum ChannelId {
    BrownNoise = 0,
    PinkNoise = 1,
    WhiteNoise = 2,
    GreenNoise = 3,
    GreyNoise = 4,
    BlueNoise = 5,
    VioletNoise = 6,
    Rain = 7,
    Wind = 8,
    OceanWaves = 9,
    BinauralBeats = 10,
    AmbientDrone = 11,
}

#[derive(Debug, Clone, Copy)]
pub struct ChannelMeta {
    pub id: ChannelId,
    pub key: &'static str,
    pub name: &'static str,
    pub subtitle: &'static str,
    pub category: ChannelCategory,
    pub character_label: &'static str,
    pub default_tone: f32,
    pub default_stereo: f32,
    pub default_lfo_depth: f32,
    pub default_lfo_rate: f32,
    pub default_character: f32,
    pub default_secondary: f32,
}

pub const CHANNEL_METAS: [ChannelMeta; CHANNEL_COUNT] = [
    ChannelMeta {
        id: ChannelId::BrownNoise,
        key: "brown_noise",
        name: "Brown Noise",
        subtitle: "Deep warm rumble",
        category: ChannelCategory::Noises,
        character_label: "Sub-Bass Body",
        default_tone: 0.45,
        default_stereo: 0.75,
        default_lfo_depth: 0.0,
        default_lfo_rate: 0.25,
        default_character: 0.50,
        default_secondary: 0.50,
    },
    ChannelMeta {
        id: ChannelId::PinkNoise,
        key: "pink_noise",
        name: "Pink Noise",
        subtitle: "Balanced natural warmth",
        category: ChannelCategory::Noises,
        character_label: "Low Warmth",
        default_tone: 0.55,
        default_stereo: 0.75,
        default_lfo_depth: 0.0,
        default_lfo_rate: 0.25,
        default_character: 0.45,
        default_secondary: 0.50,
    },
    ChannelMeta {
        id: ChannelId::WhiteNoise,
        key: "white_noise",
        name: "White Noise",
        subtitle: "Uniform full-spectrum air",
        category: ChannelCategory::Noises,
        character_label: "Air Softness",
        default_tone: 0.50,
        default_stereo: 0.75,
        default_lfo_depth: 0.0,
        default_lfo_rate: 0.25,
        default_character: 0.40,
        default_secondary: 0.50,
    },
    ChannelMeta {
        id: ChannelId::GreenNoise,
        key: "green_noise",
        name: "Green Noise",
        subtitle: "Organic midrange canopy",
        category: ChannelCategory::Noises,
        character_label: "Mid Focus",
        default_tone: 0.50,
        default_stereo: 0.75,
        default_lfo_depth: 0.0,
        default_lfo_rate: 0.25,
        default_character: 0.50,
        default_secondary: 0.50,
    },
    ChannelMeta {
        id: ChannelId::GreyNoise,
        key: "grey_noise",
        name: "Grey Noise",
        subtitle: "Equal-loudness balance",
        category: ChannelCategory::Noises,
        character_label: "Contour Depth",
        default_tone: 0.50,
        default_stereo: 0.75,
        default_lfo_depth: 0.0,
        default_lfo_rate: 0.25,
        default_character: 0.50,
        default_secondary: 0.50,
    },
    ChannelMeta {
        id: ChannelId::BlueNoise,
        key: "blue_noise",
        name: "Blue Noise",
        subtitle: "Crisp high-frequency mist",
        category: ChannelCategory::Noises,
        character_label: "Mist Sheen",
        default_tone: 0.55,
        default_stereo: 0.75,
        default_lfo_depth: 0.0,
        default_lfo_rate: 0.25,
        default_character: 0.45,
        default_secondary: 0.50,
    },
    ChannelMeta {
        id: ChannelId::VioletNoise,
        key: "violet_noise",
        name: "Violet Noise",
        subtitle: "Delicate acoustic veil",
        category: ChannelCategory::Noises,
        character_label: "Air Sparkle",
        default_tone: 0.50,
        default_stereo: 0.75,
        default_lfo_depth: 0.0,
        default_lfo_rate: 0.25,
        default_character: 0.40,
        default_secondary: 0.50,
    },
    ChannelMeta {
        id: ChannelId::Rain,
        key: "rain",
        name: "Rain",
        subtitle: "Soft patter & droplets",
        category: ChannelCategory::Nature,
        character_label: "Droplet Density",
        default_tone: 0.52,
        default_stereo: 0.85,
        default_lfo_depth: 0.15,
        default_lfo_rate: 0.22,
        default_character: 0.50,
        default_secondary: 0.50,
    },
    ChannelMeta {
        id: ChannelId::Wind,
        key: "wind",
        name: "Wind",
        subtitle: "Sweeping nocturnal gusts",
        category: ChannelCategory::Nature,
        character_label: "Gust Intensity",
        default_tone: 0.50,
        default_stereo: 0.85,
        default_lfo_depth: 0.30,
        default_lfo_rate: 0.28,
        default_character: 0.50,
        default_secondary: 0.50,
    },
    ChannelMeta {
        id: ChannelId::OceanWaves,
        key: "ocean_waves",
        name: "Ocean Waves",
        subtitle: "Rolling shoreline swell",
        category: ChannelCategory::Nature,
        character_label: "Wave Speed",
        default_tone: 0.48,
        default_stereo: 0.85,
        default_lfo_depth: 0.15,
        default_lfo_rate: 0.20,
        default_character: 0.45,
        default_secondary: 0.50,
    },
    ChannelMeta {
        id: ChannelId::BinauralBeats,
        key: "binaural_beats",
        name: "Binaural Beats",
        subtitle: "Pure neural frequency drift",
        category: ChannelCategory::Rhythms,
        character_label: "Beat Frequency",
        default_tone: 0.50,
        default_stereo: 1.0,
        default_lfo_depth: 0.0,
        default_lfo_rate: 0.20,
        // 10 Hz Alpha: (10 - 1) / 39 = 0.23077
        default_character: 9.0 / 39.0,
        // 200 Hz carrier: (200 - 100) / 300 = 0.33333
        default_secondary: 1.0 / 3.0,
    },
    ChannelMeta {
        id: ChannelId::AmbientDrone,
        key: "ambient_drone",
        name: "Ambient Drone",
        subtitle: "Warm harmonic resonance",
        category: ChannelCategory::Rhythms,
        character_label: "Root Pitch",
        default_tone: 0.45,
        default_stereo: 0.80,
        default_lfo_depth: 0.22,
        default_lfo_rate: 0.20,
        default_character: 0.35,
        default_secondary: 0.50,
    },
];

impl ChannelId {
    pub fn from_index(index: usize) -> Option<Self> {
        CHANNEL_METAS.get(index).map(|m| m.id)
    }

    pub fn meta(self) -> &'static ChannelMeta {
        &CHANNEL_METAS[self as usize]
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct ChannelParams {
    pub volume: f32,
    pub muted: bool,
    pub tone: f32,
    pub stereo_width: f32,
    pub lfo_depth: f32,
    pub lfo_rate: f32,
    pub character: f32,
    pub secondary: f32,
}

impl ChannelParams {
    pub fn default_for(id: ChannelId) -> Self {
        let m = id.meta();
        Self {
            volume: 0.0,
            muted: false,
            tone: m.default_tone,
            stereo_width: m.default_stereo,
            lfo_depth: m.default_lfo_depth,
            lfo_rate: m.default_lfo_rate,
            character: m.default_character,
            secondary: m.default_secondary,
        }
    }

    pub fn clamped(self) -> Self {
        let clamp01 = |v: f32| {
            if v.is_finite() {
                v.clamp(0.0, 1.0)
            } else {
                0.5
            }
        };
        Self {
            volume: clamp01(self.volume),
            muted: self.muted,
            tone: clamp01(self.tone),
            stereo_width: clamp01(self.stereo_width),
            lfo_depth: clamp01(self.lfo_depth),
            lfo_rate: clamp01(self.lfo_rate),
            character: clamp01(self.character),
            secondary: clamp01(self.secondary),
        }
    }

    pub fn has_custom_tuning(&self, id: ChannelId) -> bool {
        let d = Self::default_for(id);
        let eps = 0.015;
        (self.tone - d.tone).abs() > eps
            || (self.stereo_width - d.stereo_width).abs() > eps
            || (self.lfo_depth - d.lfo_depth).abs() > eps
            || (self.lfo_rate - d.lfo_rate).abs() > eps
            || (self.character - d.character).abs() > eps
            || (id == ChannelId::BinauralBeats && (self.secondary - d.secondary).abs() > eps)
    }
}

pub struct AtomicF32(AtomicU32);

impl AtomicF32 {
    pub fn new(value: f32) -> Self {
        Self(AtomicU32::new(value.to_bits()))
    }

    #[inline]
    pub fn load(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }

    #[inline]
    pub fn store(&self, value: f32) {
        self.0.store(value.to_bits(), Ordering::Relaxed);
    }
}

pub struct SharedChannelState {
    pub volume: AtomicF32,
    pub muted: AtomicBool,
    pub tone: AtomicF32,
    pub stereo_width: AtomicF32,
    pub lfo_depth: AtomicF32,
    pub lfo_rate: AtomicF32,
    pub character: AtomicF32,
    pub secondary: AtomicF32,
}

impl SharedChannelState {
    pub fn new(params: ChannelParams) -> Self {
        Self {
            volume: AtomicF32::new(params.volume),
            muted: AtomicBool::new(params.muted),
            tone: AtomicF32::new(params.tone),
            stereo_width: AtomicF32::new(params.stereo_width),
            lfo_depth: AtomicF32::new(params.lfo_depth),
            lfo_rate: AtomicF32::new(params.lfo_rate),
            character: AtomicF32::new(params.character),
            secondary: AtomicF32::new(params.secondary),
        }
    }

    pub fn apply(&self, p: ChannelParams) {
        let p = p.clamped();
        self.volume.store(p.volume);
        self.muted.store(p.muted, Ordering::Relaxed);
        self.tone.store(p.tone);
        self.stereo_width.store(p.stereo_width);
        self.lfo_depth.store(p.lfo_depth);
        self.lfo_rate.store(p.lfo_rate);
        self.character.store(p.character);
        self.secondary.store(p.secondary);
    }
}

pub struct SharedAudioState {
    pub playing: AtomicBool,
    pub master_volume: AtomicF32,
    pub sleep_fade_gain: AtomicF32,
    pub focus_duck_gain: AtomicF32,
    pub chime_counter: AtomicU32,
    pub waveform_enabled: AtomicBool,
    pub waveform_bars: [AtomicF32; WAVEFORM_BINS],
    pub channels: [SharedChannelState; CHANNEL_COUNT],
}

impl SharedAudioState {
    pub fn new() -> Self {
        let channels = std::array::from_fn(|i| {
            let id = ChannelId::from_index(i).expect("valid channel index");
            let mut defaults = ChannelParams::default_for(id);
            if id == ChannelId::BrownNoise {
                defaults.volume = 0.75;
            }
            SharedChannelState::new(defaults)
        });
        let waveform_bars = std::array::from_fn(|_| AtomicF32::new(0.0));
        Self {
            playing: AtomicBool::new(false),
            master_volume: AtomicF32::new(0.75),
            sleep_fade_gain: AtomicF32::new(1.0),
            focus_duck_gain: AtomicF32::new(1.0),
            chime_counter: AtomicU32::new(0),
            waveform_enabled: AtomicBool::new(true),
            waveform_bars,
            channels,
        }
    }

    pub fn trigger_chime(&self) {
        self.chime_counter.fetch_add(1, Ordering::Relaxed);
    }

    pub fn binaural_beat_hz(character: f32) -> f32 {
        1.0 + character.clamp(0.0, 1.0) * 39.0
    }

    pub fn binaural_carrier_hz(secondary: f32) -> f32 {
        100.0 + secondary.clamp(0.0, 1.0) * 300.0
    }
}
