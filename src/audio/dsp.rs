use std::f32::consts::TAU;
use std::sync::atomic::Ordering;

use crate::audio::shared::{ChannelId, SharedAudioState, CHANNEL_COUNT, WAVEFORM_BINS};

#[inline]
fn fast_tanh(x: f32) -> f32 {
    // Smooth rational approximation accurate for |x| < 3
    if x > 3.5 {
        1.0
    } else if x < -3.5 {
        -1.0
    } else {
        let x2 = x * x;
        x * (27.0 + x2) / (27.0 + 9.0 * x2)
    }
}

#[derive(Clone)]
struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    fn new(seed: u64) -> Self {
        Self {
            state: seed.wrapping_add(0x9E37_79B9_7F4A_7C15),
        }
    }

    #[inline]
    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    #[inline]
    fn next_bipolar(&mut self) -> f32 {
        // Uniform [-1.0, 1.0]
        let bits = (self.next_u64() >> 40) as u32;
        (bits as f32) * (2.0 / 16_777_215.0) - 1.0
    }

    #[inline]
    fn next_unit(&mut self) -> f32 {
        let bits = (self.next_u64() >> 40) as u32;
        (bits as f32) * (1.0 / 16_777_215.0)
    }
}

#[derive(Clone)]
struct OnePoleSmoother {
    current: f32,
    coeff: f32,
}

impl OnePoleSmoother {
    fn new(initial: f32, time_ms: f32, sample_rate: f32) -> Self {
        let tau = (time_ms * 0.001).max(0.0005);
        let coeff = 1.0 - (-1.0 / (tau * sample_rate.max(8000.0))).exp();
        Self {
            current: initial,
            coeff: coeff.clamp(0.00001, 1.0),
        }
    }

    #[inline]
    fn process(&mut self, target: f32) -> f32 {
        self.current += (target - self.current) * self.coeff;
        self.current
    }
}

/// 2-pole State Variable Filter (Chamberlin / Hal-style SVF with stabilized resonance)
#[derive(Clone, Default)]
struct SvfFilter {
    ic1eq: f32,
    ic2eq: f32,
}

impl SvfFilter {
    #[inline]
    fn process(&mut self, input: f32, cutoff_hz: f32, q: f32, sample_rate: f32) -> (f32, f32, f32) {
        let fc = cutoff_hz.clamp(16.0, sample_rate * 0.44);
        let g = (std::f32::consts::PI * fc / sample_rate).tan();
        let k = 1.0 / q.max(0.35);
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;

        let v3 = input - self.ic2eq;
        let v1 = a1 * self.ic1eq + a2 * v3;
        let v2 = self.ic2eq + a2 * self.ic1eq + a3 * v3;
        self.ic1eq = 2.0 * v1 - self.ic1eq;
        self.ic2eq = 2.0 * v2 - self.ic2eq;

        let low = v2;
        let band = v1;
        let high = input - k * v1 - v2;
        (low, band, high)
    }
}

#[derive(Clone, Default)]
struct OnePoleFilter {
    y: f32,
}

impl OnePoleFilter {
    #[inline]
    fn lowpass(&mut self, x: f32, cutoff_hz: f32, sample_rate: f32) -> f32 {
        let a = 1.0 - (-TAU * cutoff_hz.clamp(10.0, sample_rate * 0.45) / sample_rate).exp();
        self.y += a * (x - self.y);
        self.y
    }
}

#[derive(Clone, Default)]
struct DcBlocker {
    x_prev: f32,
    y_prev: f32,
}

impl DcBlocker {
    #[inline]
    fn process(&mut self, x: f32, sample_rate: f32) -> f32 {
        let r = (1.0 - (TAU * 18.0 / sample_rate)).clamp(0.985, 0.9995);
        let y = x - self.x_prev + r * self.y_prev;
        self.x_prev = x;
        self.y_prev = y;
        y
    }
}

#[derive(Clone, Default)]
struct PinkFilter {
    b0: f32,
    b1: f32,
    b2: f32,
    b3: f32,
    b4: f32,
    b5: f32,
    b6: f32,
}

impl PinkFilter {
    #[inline]
    fn process(&mut self, white: f32) -> f32 {
        self.b0 = 0.99886 * self.b0 + white * 0.0555179;
        self.b1 = 0.99332 * self.b1 + white * 0.0750759;
        self.b2 = 0.96900 * self.b2 + white * 0.1538520;
        self.b3 = 0.86650 * self.b3 + white * 0.3104856;
        self.b4 = 0.55000 * self.b4 + white * 0.5329522;
        self.b5 = -0.7616 * self.b5 - white * 0.0168980;
        let out = self.b0 + self.b1 + self.b2 + self.b3 + self.b4 + self.b5 + self.b6 + white * 0.5362;
        self.b6 = white * 0.115926;
        out * 0.11
    }
}

struct BrownState {
    int_l: f32,
    int_r: f32,
    dc_l: DcBlocker,
    dc_r: DcBlocker,
    svf_l: SvfFilter,
    svf_r: SvfFilter,
    sub_l: OnePoleFilter,
    sub_r: OnePoleFilter,
}

impl BrownState {
    fn new() -> Self {
        Self {
            int_l: 0.0,
            int_r: 0.0,
            dc_l: DcBlocker::default(),
            dc_r: DcBlocker::default(),
            svf_l: SvfFilter::default(),
            svf_r: SvfFilter::default(),
            sub_l: OnePoleFilter::default(),
            sub_r: OnePoleFilter::default(),
        }
    }
}

struct RainDroplet {
    active: bool,
    phase: f32,
    freq: f32,
    env: f32,
    decay: f32,
    pan_l: f32,
    pan_r: f32,
}

impl Default for RainDroplet {
    fn default() -> Self {
        Self {
            active: false,
            phase: 0.0,
            freq: 1200.0,
            env: 0.0,
            decay: 0.995,
            pan_l: 0.7,
            pan_r: 0.7,
        }
    }
}

struct RainState {
    pink_l: PinkFilter,
    pink_r: PinkFilter,
    bed_svf_l: SvfFilter,
    bed_svf_r: SvfFilter,
    hiss_svf_l: SvfFilter,
    hiss_svf_r: SvfFilter,
    droplets: [RainDroplet; 8],
    next_drop_slot: usize,
}

impl RainState {
    fn new() -> Self {
        Self {
            pink_l: PinkFilter::default(),
            pink_r: PinkFilter::default(),
            bed_svf_l: SvfFilter::default(),
            bed_svf_r: SvfFilter::default(),
            hiss_svf_l: SvfFilter::default(),
            hiss_svf_r: SvfFilter::default(),
            droplets: std::array::from_fn(|_| RainDroplet::default()),
            next_drop_slot: 0,
        }
    }
}

struct WindState {
    pink_l: PinkFilter,
    pink_r: PinkFilter,
    svf_l1: SvfFilter,
    svf_r1: SvfFilter,
    svf_l2: SvfFilter,
    svf_r2: SvfFilter,
    gust_phase1: f32,
    gust_phase2: f32,
    pan_phase: f32,
}

impl WindState {
    fn new() -> Self {
        Self {
            pink_l: PinkFilter::default(),
            pink_r: PinkFilter::default(),
            svf_l1: SvfFilter::default(),
            svf_r1: SvfFilter::default(),
            svf_l2: SvfFilter::default(),
            svf_r2: SvfFilter::default(),
            gust_phase1: 0.0,
            gust_phase2: 1.7,
            pan_phase: 0.4,
        }
    }
}

struct OceanState {
    brown_l: f32,
    brown_r: f32,
    pink_l: PinkFilter,
    pink_r: PinkFilter,
    wash_svf_l: SvfFilter,
    wash_svf_r: SvfFilter,
    foam_svf_l: SvfFilter,
    foam_svf_r: SvfFilter,
    wave_phase: f32,
    swell_phase: f32,
}

impl OceanState {
    fn new() -> Self {
        Self {
            brown_l: 0.0,
            brown_r: 0.0,
            pink_l: PinkFilter::default(),
            pink_r: PinkFilter::default(),
            wash_svf_l: SvfFilter::default(),
            wash_svf_r: SvfFilter::default(),
            foam_svf_l: SvfFilter::default(),
            foam_svf_r: SvfFilter::default(),
            wave_phase: 0.0,
            swell_phase: 0.35,
        }
    }
}

struct BinauralState {
    phase_l: f64,
    phase_r: f64,
}

impl BinauralState {
    fn new() -> Self {
        Self {
            phase_l: 0.0,
            phase_r: 0.0,
        }
    }
}

struct DroneState {
    phases: [f64; 4],
    svf_l: SvfFilter,
    svf_r: SvfFilter,
}

impl DroneState {
    fn new() -> Self {
        Self {
            phases: [0.0, 0.25, 0.5, 0.75],
            svf_l: SvfFilter::default(),
            svf_r: SvfFilter::default(),
        }
    }
}

struct ChimeSynth {
    last_counter: u32,
    active: bool,
    elapsed_samples: u32,
    phases: [f64; 3],
}

impl ChimeSynth {
    fn new(initial_counter: u32) -> Self {
        Self {
            last_counter: initial_counter,
            active: false,
            elapsed_samples: 0,
            phases: [0.0; 3],
        }
    }

    fn process(&mut self, counter_now: u32, sample_rate: f32) -> f32 {
        if counter_now != self.last_counter {
            self.last_counter = counter_now;
            self.active = true;
            self.elapsed_samples = 0;
            self.phases = [0.0; 3];
        }
        if !self.active {
            return 0.0;
        }

        let t = self.elapsed_samples as f32 / sample_rate;
        let duration = 2.4;
        if t >= duration {
            self.active = false;
            return 0.0;
        }

        // Smooth 18ms cosine attack + exponential decay
        let attack = if t < 0.018 {
            0.5 - 0.5 * (std::f32::consts::PI * t / 0.018).cos()
        } else {
            1.0
        };
        let decay = (-t * 2.1).exp();
        let env = attack * decay * 0.22;

        let freqs = [440.0_f64, 659.25_f64, 880.0_f64];
        let amps = [0.65_f32, 0.25_f32, 0.15_f32];
        let mut sum = 0.0_f32;
        for i in 0..3 {
            self.phases[i] = (self.phases[i] + freqs[i] / sample_rate as f64) % 1.0;
            sum += (self.phases[i] * std::f64::consts::TAU).sin() as f32 * amps[i];
        }
        self.elapsed_samples = self.elapsed_samples.saturating_add(1);
        sum * env
    }
}

struct ChannelRuntime {
    rng_l: SplitMix64,
    rng_r: SplitMix64,
    vol_smoother: OnePoleSmoother,
    tone_smoother: OnePoleSmoother,
    lfo_phase: f32,
    pink_l: PinkFilter,
    pink_r: PinkFilter,
    svf_l: SvfFilter,
    svf_r: SvfFilter,
    svf_l2: SvfFilter,
    svf_r2: SvfFilter,
    prev_l: f32,
    prev_r: f32,
    prev2_l: f32,
    prev2_r: f32,
}

impl ChannelRuntime {
    fn new(index: usize, sample_rate: f32) -> Self {
        let base_seed = 0x1A2B_3C4D_5E6F_7788u64.wrapping_add((index as u64 + 1) * 0x9E37_79B9);
        Self {
            rng_l: SplitMix64::new(base_seed),
            rng_r: SplitMix64::new(base_seed ^ 0xA5A5_5A5A_F0F0_0F0F),
            vol_smoother: OnePoleSmoother::new(0.0, 28.0, sample_rate),
            tone_smoother: OnePoleSmoother::new(0.5, 30.0, sample_rate),
            lfo_phase: (index as f32) * 0.43,
            pink_l: PinkFilter::default(),
            pink_r: PinkFilter::default(),
            svf_l: SvfFilter::default(),
            svf_r: SvfFilter::default(),
            svf_l2: SvfFilter::default(),
            svf_r2: SvfFilter::default(),
            prev_l: 0.0,
            prev_r: 0.0,
            prev2_l: 0.0,
            prev2_r: 0.0,
        }
    }
}

pub struct AudioDspEngine {
    sample_rate: f32,
    master_env: OnePoleSmoother,
    master_vol: OnePoleSmoother,
    sleep_fade: OnePoleSmoother,
    focus_duck: OnePoleSmoother,
    channels: [ChannelRuntime; CHANNEL_COUNT],
    brown: BrownState,
    rain: RainState,
    wind: WindState,
    ocean: OceanState,
    binaural: BinauralState,
    drone: DroneState,
    chime: ChimeSynth,
    wave_accum: [f32; WAVEFORM_BINS],
    wave_sample_count: usize,
    wave_samples_per_frame: usize,
    wave_cursor: usize,
}

impl AudioDspEngine {
    pub fn new(sample_rate: f32, initial_chime_counter: u32) -> Self {
        let sr = sample_rate.max(8000.0);
        let channels = std::array::from_fn(|i| ChannelRuntime::new(i, sr));
        let wave_samples_per_frame = (sr / 30.0).max(256.0) as usize;
        Self {
            sample_rate: sr,
            master_env: OnePoleSmoother::new(0.0, 120.0, sr),
            master_vol: OnePoleSmoother::new(0.75, 25.0, sr),
            sleep_fade: OnePoleSmoother::new(1.0, 60.0, sr),
            focus_duck: OnePoleSmoother::new(1.0, 150.0, sr),
            channels,
            brown: BrownState::new(),
            rain: RainState::new(),
            wind: WindState::new(),
            ocean: OceanState::new(),
            binaural: BinauralState::new(),
            drone: DroneState::new(),
            chime: ChimeSynth::new(initial_chime_counter),
            wave_accum: [0.0; WAVEFORM_BINS],
            wave_sample_count: 0,
            wave_samples_per_frame,
            wave_cursor: 0,
        }
    }

    pub fn render_stereo(&mut self, state: &SharedAudioState, out_lr: &mut [(f32, f32)]) {
        let playing = state.playing.load(Ordering::Relaxed);
        let target_env = if playing { 1.0 } else { 0.0 };
        let target_master_vol = state.master_volume.load().clamp(0.0, 1.0);
        let target_sleep = state.sleep_fade_gain.load().clamp(0.0, 1.0);
        let target_duck = state.focus_duck_gain.load().clamp(0.0, 1.0);
        let chime_counter = state.chime_counter.load(Ordering::Relaxed);
        let wave_enabled = state.waveform_enabled.load(Ordering::Relaxed);

        // Fast idle path: zero CPU when completely paused & silent
        if !playing && self.master_env.current < 1e-5 && !self.chime.active && chime_counter == self.chime.last_counter {
            for sample in out_lr.iter_mut() {
                *sample = (0.0, 0.0);
            }
            if wave_enabled {
                for bar in &state.waveform_bars {
                    bar.store(0.0);
                }
            }
            return;
        }

        // Snapshot per-block parameters once per callback
        let mut target_vols = [0.0_f32; CHANNEL_COUNT];
        let mut target_tones = [0.5_f32; CHANNEL_COUNT];
        let mut widths = [0.75_f32; CHANNEL_COUNT];
        let mut lfo_depths = [0.0_f32; CHANNEL_COUNT];
        let mut lfo_rates = [0.1_f32; CHANNEL_COUNT];
        let mut chars = [0.5_f32; CHANNEL_COUNT];
        let mut secs = [0.5_f32; CHANNEL_COUNT];

        for i in 0..CHANNEL_COUNT {
            let ch = &state.channels[i];
            let muted = ch.muted.load(Ordering::Relaxed);
            let raw_v = if muted { 0.0 } else { ch.volume.load().clamp(0.0, 1.0) };
            // Perceptual loudness curve: v^1.6 feels natural on sliders
            target_vols[i] = raw_v * raw_v.sqrt();
            target_tones[i] = ch.tone.load().clamp(0.0, 1.0);
            widths[i] = ch.stereo_width.load().clamp(0.0, 1.0);
            lfo_depths[i] = ch.lfo_depth.load().clamp(0.0, 1.0);
            lfo_rates[i] = ch.lfo_rate.load().clamp(0.0, 1.0);
            chars[i] = ch.character.load().clamp(0.0, 1.0);
            secs[i] = ch.secondary.load().clamp(0.0, 1.0);
        }

        let sr = self.sample_rate;

        for frame in out_lr.iter_mut() {
            let env = self.master_env.process(target_env);
            let m_vol = self.master_vol.process(target_master_vol);
            let s_fade = self.sleep_fade.process(target_sleep);
            let f_duck = self.focus_duck.process(target_duck);
            let master_gain = env * (m_vol * m_vol.sqrt()) * s_fade * f_duck;

            let mut mix_l = 0.0_f32;
            let mut mix_r = 0.0_f32;

            if master_gain > 1e-5 {
                for i in 0..CHANNEL_COUNT {
                    let c_vol = self.channels[i].vol_smoother.process(target_vols[i]);
                    let c_tone = self.channels[i].tone_smoother.process(target_tones[i]);
                    if c_vol < 1e-5 {
                        continue;
                    }

                    // Smooth LFO drift (0.03 Hz to 0.25 Hz)
                    let lfo_hz = 0.03 + lfo_rates[i] * 0.22;
                    self.channels[i].lfo_phase = (self.channels[i].lfo_phase + lfo_hz / sr) % 1.0;
                    let lfo_sine = 0.5 + 0.5 * (self.channels[i].lfo_phase * TAU).sin();
                    let lfo_gain = 1.0 - lfo_depths[i] * 0.45 * (1.0 - lfo_sine);

                    let (raw_l, raw_r) = self.synth_channel(i, c_tone, chars[i], secs[i]);

                    // Stereo width blending (except pure binaural where L/R phase offset must stay intact)
                    let (st_l, st_r) = if i == ChannelId::BinauralBeats as usize {
                        (raw_l, raw_r)
                    } else {
                        let w = widths[i];
                        let mid = 0.5 * (raw_l + raw_r);
                        let side = 0.5 * (raw_l - raw_r) * w;
                        (mid + side, mid - side)
                    };

                    let gain = c_vol * lfo_gain;
                    mix_l += st_l * gain;
                    mix_r += st_r * gain;
                }
            }

            let chime_s = self.chime.process(chime_counter, sr);
            let out_l = fast_tanh((mix_l * master_gain + chime_s) * 0.85);
            let out_r = fast_tanh((mix_r * master_gain + chime_s) * 0.85);

            *frame = (out_l, out_r);

            if wave_enabled {
                let mag = 0.5 * (out_l.abs() + out_r.abs());
                let bin = self.wave_cursor % WAVEFORM_BINS;
                self.wave_accum[bin] = self.wave_accum[bin].max(mag);
                self.wave_sample_count += 1;
                if self.wave_sample_count >= self.wave_samples_per_frame {
                    self.wave_sample_count = 0;
                    let level = (self.wave_accum[bin] * 2.4).clamp(0.04, 1.0);
                    self.wave_accum[bin] = 0.0;
                    // Shift visual window and store
                    for b in 0..(WAVEFORM_BINS - 1) {
                        let next_v = state.waveform_bars[b + 1].load();
                        state.waveform_bars[b].store(next_v);
                    }
                    state.waveform_bars[WAVEFORM_BINS - 1].store(level);
                    self.wave_cursor = (self.wave_cursor + 1) % WAVEFORM_BINS;
                }
            }
        }
    }

    #[inline]
    fn synth_channel(&mut self, index: usize, tone: f32, character: f32, secondary: f32) -> (f32, f32) {
        let sr = self.sample_rate;
        let ch = &mut self.channels[index];
        let wl = ch.rng_l.next_bipolar();
        let wr = ch.rng_r.next_bipolar();

        match index {
            // 0: Brown Noise (hero channel — leaky integrator + DC block + SVF warmth + sub-bass body)
            0 => {
                let b = &mut self.brown;
                // Sample-rate compensated integration step
                let rate_scale = (48000.0 / sr).sqrt();
                let leak = 1.0 - (0.0022 * rate_scale).clamp(0.0005, 0.01);
                let step = 0.032 * rate_scale;
                b.int_l = (b.int_l * leak + wl * step).clamp(-1.8, 1.8);
                b.int_r = (b.int_r * leak + wr * step).clamp(-1.8, 1.8);

                let dl = b.dc_l.process(b.int_l, sr);
                let dr = b.dc_r.process(b.int_r, sr);

                // Tone maps exponentially: 95 Hz (deep velvet) -> ~320 Hz (default) -> 1500 Hz (bright brown)
                let cutoff = 95.0 * (16.0_f32).powf(tone);
                let (lp_l, _, _) = b.svf_l.process(dl, cutoff, 0.65, sr);
                let (lp_r, _, _) = b.svf_r.process(dr, cutoff, 0.65, sr);

                // Sub-bass body emphasis
                let sub_l = b.sub_l.lowpass(dl, 110.0, sr);
                let sub_r = b.sub_r.lowpass(dr, 110.0, sr);
                let body = character * 0.55;

                ((lp_l + sub_l * body) * 0.68, (lp_r + sub_r * body) * 0.68)
            }
            // 1: Pink Noise
            1 => {
                let pl = ch.pink_l.process(wl);
                let pr = ch.pink_r.process(wr);
                let cutoff = 900.0 * (16.0_f32).powf(tone);
                let (lp_l, _, _) = ch.svf_l.process(pl, cutoff, 0.62, sr);
                let (lp_r, _, _) = ch.svf_r.process(pr, cutoff, 0.62, sr);
                let (sub_l, _, _) = ch.svf_l2.process(pl, 180.0, 0.7, sr);
                let (sub_r, _, _) = ch.svf_r2.process(pr, 180.0, 0.7, sr);
                let warmth = character * 0.35;
                ((lp_l + sub_l * warmth) * 0.48, (lp_r + sub_r * warmth) * 0.48)
            }
            // 2: White Noise (perceptually trimmed & gently silk-filtered)
            2 => {
                let cutoff = 1800.0 + tone * 12000.0;
                let (lp_l, _, _) = ch.svf_l.process(wl, cutoff, 0.58, sr);
                let (lp_r, _, _) = ch.svf_r.process(wr, cutoff, 0.58, sr);
                let softness = 1.0 - character * 0.35;
                (lp_l * 0.24 * softness, lp_r * 0.24 * softness)
            }
            // 3: Green Noise (~500 Hz organic mid-band noise)
            3 => {
                let pl = ch.pink_l.process(wl);
                let pr = ch.pink_r.process(wr);
                let center = 280.0 + tone * 650.0;
                let q = 0.65 + character * 1.15;
                let (_, bp_l, _) = ch.svf_l.process(pl, center, q, sr);
                let (_, bp_r, _) = ch.svf_r.process(pr, center, q, sr);
                (bp_l * 0.78, bp_r * 0.78)
            }
            // 4: Grey Noise (psychoacoustic inverse A-weight contour: warm lows + gentle presence)
            4 => {
                let pl = ch.pink_l.process(wl);
                let pr = ch.pink_r.process(wr);
                let (low_l, _, _) = ch.svf_l.process(pl, 240.0, 0.6, sr);
                let (low_r, _, _) = ch.svf_r.process(pr, 240.0, 0.6, sr);
                let (_, _, hi_l) = ch.svf_l2.process(wl * 0.45, 3800.0 - tone * 1400.0, 0.6, sr);
                let (_, _, hi_r) = ch.svf_r2.process(wr * 0.45, 3800.0 - tone * 1400.0, 0.6, sr);
                let depth = 0.6 + character * 0.7;
                ((low_l * depth + hi_l * 0.28 + pl * 0.22) * 0.42, (low_r * depth + hi_r * 0.28 + pr * 0.22) * 0.42)
            }
            // 5: Blue Noise (+3 dB/oct high-frequency mist)
            5 => {
                let diff_l = wl - ch.prev_l;
                let diff_r = wr - ch.prev_r;
                ch.prev_l = wl;
                ch.prev_r = wr;
                let cutoff = 3500.0 + tone * 11500.0;
                let (lp_l, _, _) = ch.svf_l.process(diff_l, cutoff, 0.6, sr);
                let (lp_r, _, _) = ch.svf_r.process(diff_r, cutoff, 0.6, sr);
                let sheen = 0.7 + character * 0.5;
                (lp_l * 0.14 * sheen, lp_r * 0.14 * sheen)
            }
            // 6: Violet Noise (+6 dB/oct high-pass acoustic veil, safely trimmed)
            6 => {
                let d1_l = wl - ch.prev_l;
                let d1_r = wr - ch.prev_r;
                let d2_l = d1_l - ch.prev2_l;
                let d2_r = d1_r - ch.prev2_r;
                ch.prev_l = wl;
                ch.prev_r = wr;
                ch.prev2_l = d1_l;
                ch.prev2_r = d1_r;
                let cutoff = 4500.0 + tone * 10500.0;
                let (lp_l, _, _) = ch.svf_l.process(d2_l, cutoff, 0.55, sr);
                let (lp_r, _, _) = ch.svf_r.process(d2_r, cutoff, 0.55, sr);
                let sparkle = 0.65 + character * 0.55;
                (lp_l * 0.075 * sparkle, lp_r * 0.075 * sparkle)
            }
            // 7: Rain (steady filtered patter + stochastic stereo droplet pings)
            7 => {
                let r = &mut self.rain;
                let pl = r.pink_l.process(wl);
                let pr = r.pink_r.process(wr);

                let bed_cut = 1400.0 + tone * 4200.0;
                let (bed_l, _, _) = r.bed_svf_l.process(pl, bed_cut, 0.65, sr);
                let (bed_r, _, _) = r.bed_svf_r.process(pr, bed_cut, 0.65, sr);

                let (_, hiss_l, _) = r.hiss_svf_l.process(wl * 0.35, 3600.0 + tone * 3000.0, 0.85, sr);
                let (_, hiss_r, _) = r.hiss_svf_r.process(wr * 0.35, 3600.0 + tone * 3000.0, 0.85, sr);

                // Probabilistic droplet spawn scaled by density (character) and sample rate
                let drop_prob = (6.0 + character * 28.0) / sr;
                if ch.rng_l.next_unit() < drop_prob {
                    let slot = r.next_drop_slot;
                    r.next_drop_slot = (slot + 1) % r.droplets.len();
                    let u1 = ch.rng_l.next_unit();
                    let u2 = ch.rng_r.next_unit();
                    let pan = u2;
                    r.droplets[slot] = RainDroplet {
                        active: true,
                        phase: 0.0,
                        freq: 750.0 + u1 * 1850.0,
                        env: 0.12 + u2 * 0.16,
                        decay: (1.0 - 22.0 / sr).clamp(0.99, 0.9996),
                        pan_l: (1.0 - pan * 0.7).sqrt(),
                        pan_r: (0.3 + pan * 0.7).sqrt(),
                    };
                }

                let mut drop_l = 0.0_f32;
                let mut drop_r = 0.0_f32;
                for d in &mut r.droplets {
                    if !d.active {
                        continue;
                    }
                    d.phase = (d.phase + d.freq / sr) % 1.0;
                    let s = (d.phase * TAU).sin() * d.env;
                    drop_l += s * d.pan_l;
                    drop_r += s * d.pan_r;
                    d.env *= d.decay;
                    if d.env < 0.0005 {
                        d.active = false;
                    }
                }

                ((bed_l * 0.55 + hiss_l * 0.25 + drop_l) * 0.72, (bed_r * 0.55 + hiss_r * 0.25 + drop_r) * 0.72)
            }
            // 8: Wind (dual sweeping resonant bandpass gusts + slow stereo pan)
            8 => {
                let w = &mut self.wind;
                let gust_speed = 0.06 + character * 0.22;
                w.gust_phase1 = (w.gust_phase1 + gust_speed / sr) % 1.0;
                w.gust_phase2 = (w.gust_phase2 + (gust_speed * 1.618) / sr) % 1.0;
                w.pan_phase = (w.pan_phase + 0.05 / sr) % 1.0;

                let g1 = 0.5 + 0.5 * (w.gust_phase1 * TAU).sin();
                let g2 = 0.5 + 0.5 * (w.gust_phase2 * TAU).sin();
                let gust = 0.28 + 0.72 * (g1 * 0.65 + g2 * 0.35);

                let f1 = 160.0 + tone * 260.0 + gust * (180.0 + character * 320.0);
                let f2 = f1 * 1.9;

                let pl = w.pink_l.process(wl);
                let pr = w.pink_r.process(wr);

                let (_, bp_l1, _) = w.svf_l1.process(pl, f1, 2.2 + character * 2.0, sr);
                let (_, bp_r1, _) = w.svf_r1.process(pr, f1 * 1.03, 2.2 + character * 2.0, sr);
                let (_, bp_l2, _) = w.svf_l2.process(pl, f2, 1.5, sr);
                let (_, bp_r2, _) = w.svf_r2.process(pr, f2 * 0.97, 1.5, sr);

                let pan = 0.5 + 0.3 * (w.pan_phase * TAU).sin();
                let wl_out = (bp_l1 * 0.72 + bp_l2 * 0.28) * gust * (1.2 - pan * 0.4);
                let wr_out = (bp_r1 * 0.72 + bp_r2 * 0.28) * gust * (0.8 + pan * 0.4);
                (wl_out * 0.85, wr_out * 0.85)
            }
            // 9: Ocean Waves (asymmetric surge envelope + low wash + cresting foam)
            9 => {
                let o = &mut self.ocean;
                let wave_hz = 0.07 + character * 0.14;
                o.wave_phase = (o.wave_phase + wave_hz / sr) % 1.0;
                o.swell_phase = (o.swell_phase + (wave_hz * 0.37) / sr) % 1.0;

                // Asymmetric wave curve (shorter crest, longer retreat)
                let p = o.wave_phase;
                let surge = if p < 0.38 {
                    let x = p / 0.38;
                    0.5 - 0.5 * (std::f32::consts::PI * x).cos()
                } else {
                    let x = (p - 0.38) / 0.62;
                    0.5 + 0.5 * (std::f32::consts::PI * x).cos()
                };
                let swell = 0.75 + 0.25 * (o.swell_phase * TAU).sin();
                let env = (0.14 + 0.86 * surge) * swell;

                let rate_scale = (48000.0 / sr).sqrt();
                let step = 0.028 * rate_scale;
                let leak = 1.0 - (0.0025 * rate_scale).clamp(0.0005, 0.01);
                o.brown_l = (o.brown_l * leak + wl * step).clamp(-1.5, 1.5);
                o.brown_r = (o.brown_r * leak + wr * step).clamp(-1.5, 1.5);

                let pl = o.pink_l.process(wl);
                let pr = o.pink_r.process(wr);

                let wash_cut = 160.0 + tone * 260.0 + env * 520.0;
                let (wash_l, _, _) = o.wash_svf_l.process(o.brown_l + pl * 0.25, wash_cut, 0.65, sr);
                let (wash_r, _, _) = o.wash_svf_r.process(o.brown_r + pr * 0.25, wash_cut, 0.65, sr);

                let foam_env = surge.powi(3);
                let (_, foam_l, _) = o.foam_svf_l.process(pl, 1100.0 + tone * 1400.0, 0.8, sr);
                let (_, foam_r, _) = o.foam_svf_r.process(pr, 1100.0 + tone * 1400.0, 0.8, sr);

                ((wash_l * env + foam_l * foam_env * 0.42) * 0.62, (wash_r * env + foam_r * foam_env * 0.42) * 0.62)
            }
            // 10: Binaural Beats (phase-pure stereo sine offset)
            10 => {
                let b = &mut self.binaural;
                let beat_hz = SharedAudioState::binaural_beat_hz(character) as f64;
                let carrier_hz = SharedAudioState::binaural_carrier_hz(secondary) as f64;
                let freq_l = (carrier_hz - beat_hz * 0.5).max(40.0);
                let freq_r = (carrier_hz + beat_hz * 0.5).max(40.0);

                b.phase_l = (b.phase_l + freq_l / sr as f64) % 1.0;
                b.phase_r = (b.phase_r + freq_r / sr as f64) % 1.0;

                let s_l = (b.phase_l * std::f64::consts::TAU).sin() as f32;
                let s_r = (b.phase_r * std::f64::consts::TAU).sin() as f32;
                // Tone controls subtle warmth amplitude trim
                let amp = 0.16 + tone * 0.10;
                (s_l * amp, s_r * amp)
            }
            // 11: Ambient Drone (warm detuned root + fifth + octave harmonic pad)
            _ => {
                let d = &mut self.drone;
                // Root from 55 Hz (A1) to 130.81 Hz (C3)
                let root = 55.0_f64 * (2.378_f64).powf(character as f64);
                let ratios = [1.0, 1.0032, 1.498, 2.002];
                let mut left = 0.0_f32;
                let mut right = 0.0_f32;

                for (idx, ratio) in ratios.iter().enumerate() {
                    let freq = root * ratio;
                    d.phases[idx] = (d.phases[idx] + freq / sr as f64) % 1.0;
                    // Soft warm waveform (fundamental + subtle 2nd & 3rd harmonics)
                    let p = d.phases[idx] * std::f64::consts::TAU;
                    let osc = (p.sin() * 0.72 + (2.0 * p).sin() * 0.20 + (3.0 * p).sin() * 0.08) as f32;
                    let w_l = if idx % 2 == 0 { 0.7 } else { 0.45 };
                    let w_r = if idx % 2 == 0 { 0.45 } else { 0.7 };
                    left += osc * w_l;
                    right += osc * w_r;
                }

                let cutoff = 240.0 + tone * 1400.0;
                let (fl, _, _) = d.svf_l.process(left, cutoff, 0.7, sr);
                let (fr, _, _) = d.svf_r.process(right, cutoff, 0.7, sr);
                (fl * 0.19, fr * 0.19)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::shared::ChannelParams;

    fn render_channel_rms(id: ChannelId, tone: f32, frames: usize) -> (Vec<f32>, f32) {
        let state = SharedAudioState::new();
        state.playing.store(true, Ordering::Relaxed);
        state.master_volume.store(1.0);
        for i in 0..CHANNEL_COUNT {
            let mut p = ChannelParams::default_for(ChannelId::from_index(i).unwrap());
            p.volume = if i == id as usize { 0.8 } else { 0.0 };
            p.tone = tone;
            state.channels[i].apply(p);
        }

        let mut engine = AudioDspEngine::new(48000.0, 0);
        let mut buf = vec![(0.0_f32, 0.0_f32); frames];
        engine.render_stereo(&state, &mut buf);

        let mono: Vec<f32> = buf.iter().map(|(l, r)| 0.5 * (l + r)).collect();
        let rms = (mono.iter().map(|s| s * s).sum::<f32>() / mono.len() as f32).sqrt();
        (mono, rms)
    }

    #[test]
    fn all_channels_produce_finite_bounded_audio() {
        for i in 0..CHANNEL_COUNT {
            let id = ChannelId::from_index(i).unwrap();
            let (mono, rms) = render_channel_rms(id, 0.5, 24000);
            assert!(
                mono.iter().all(|s| s.is_finite() && s.abs() <= 1.0),
                "Channel {:?} produced out-of-bounds or NaN sample",
                id
            );
            assert!(rms > 0.005, "Channel {:?} produced near-zero RMS: {}", id, rms);
        }
    }

    #[test]
    fn brown_noise_is_warmer_than_white_and_violet() {
        let measure_hf_ratio = |id: ChannelId| -> f32 {
            let (samples, _) = render_channel_rms(id, 0.5, 48000);
            let skip = &samples[12000..];
            let total_e: f32 = skip.iter().map(|x| x * x).sum();
            let diff_e: f32 = skip.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum();
            diff_e / total_e.max(1e-9)
        };

        let brown_hf = measure_hf_ratio(ChannelId::BrownNoise);
        let pink_hf = measure_hf_ratio(ChannelId::PinkNoise);
        let white_hf = measure_hf_ratio(ChannelId::WhiteNoise);
        let violet_hf = measure_hf_ratio(ChannelId::VioletNoise);

        assert!(
            brown_hf < pink_hf && pink_hf < white_hf && white_hf < violet_hf,
            "Expected spectral slope ordering brown < pink < white < violet, got: brown={}, pink={}, white={}, violet={}",
            brown_hf, pink_hf, white_hf, violet_hf
        );
    }

    #[test]
    fn brown_noise_has_negligible_dc_offset() {
        let (samples, _) = render_channel_rms(ChannelId::BrownNoise, 0.45, 96000);
        let tail = &samples[24000..];
        let mean = tail.iter().sum::<f32>() / tail.len() as f32;
        assert!(mean.abs() < 0.02, "Brown noise DC offset too high: {}", mean);
    }

    #[test]
    fn pause_fades_smoothly_to_silence() {
        let state = SharedAudioState::new();
        state.playing.store(true, Ordering::Relaxed);
        let mut engine = AudioDspEngine::new(48000.0, 0);
        let mut buf = vec![(0.0_f32, 0.0_f32); 24000];
        engine.render_stereo(&state, &mut buf);

        state.playing.store(false, Ordering::Relaxed);
        let mut fade_buf = vec![(0.0_f32, 0.0_f32); 72000];
        engine.render_stereo(&state, &mut fade_buf);
        let tail = &fade_buf[65000..];
        let max_tail = tail.iter().map(|(l, r)| l.abs().max(r.abs())).fold(0.0_f32, f32::max);
        assert!(max_tail < 1e-4, "Expected fade to silence after pause, got {}", max_tail);
    }

    #[test]
    fn chime_triggers_and_decays() {
        let state = SharedAudioState::new();
        state.playing.store(false, Ordering::Relaxed);
        let mut engine = AudioDspEngine::new(48000.0, 0);

        state.trigger_chime();
        let mut buf = vec![(0.0_f32, 0.0_f32); 48000 * 3];
        engine.render_stereo(&state, &mut buf);

        let early_peak = buf[..24000].iter().map(|(l, _)| l.abs()).fold(0.0_f32, f32::max);
        let end_peak = buf[48000 * 2 + 24000..].iter().map(|(l, _)| l.abs()).fold(0.0_f32, f32::max);
        assert!(early_peak > 0.05, "Chime should ring audibly: {}", early_peak);
        assert!(end_peak < 1e-4, "Chime should decay completely by 2.5s: {}", end_peak);
    }
}
