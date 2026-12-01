pub mod dsp;
pub mod shared;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, SampleFormat, Stream, StreamConfig};

use crate::audio::dsp::AudioDspEngine;
use crate::audio::shared::SharedAudioState;

#[derive(Debug, Clone)]
pub enum AudioCommand {
    SelectDevice(Option<String>),
    SetAutoPause(bool),
    RefreshDevices,
    Shutdown,
}

#[derive(Debug, Clone)]
pub enum AudioEvent {
    DevicesUpdated {
        devices: Vec<String>,
        active_device_name: String,
    },
    AutoPausedDisconnect {
        lost_device: String,
    },
    StreamError(String),
}

pub struct AudioEngineHandle {
    pub state: Arc<SharedAudioState>,
    cmd_tx: mpsc::Sender<AudioCommand>,
    join_handle: Option<thread::JoinHandle<()>>,
}

impl AudioEngineHandle {
    pub fn start<F>(
        initial_device: Option<String>,
        auto_pause_on_disconnect: bool,
        on_event: F,
    ) -> Self
    where
        F: FnMut(AudioEvent) + Send + 'static,
    {
        let state = Arc::new(SharedAudioState::new());
        let state_thread = Arc::clone(&state);
        let (cmd_tx, cmd_rx) = mpsc::channel();

        let join_handle = thread::Builder::new()
            .name("umbra-audio-mgr".to_string())
            .spawn(move || {
                audio_manager_loop(
                    state_thread,
                    cmd_rx,
                    initial_device,
                    auto_pause_on_disconnect,
                    on_event,
                );
            })
            .expect("Failed to spawn audio manager thread");

        Self {
            state,
            cmd_tx,
            join_handle: Some(join_handle),
        }
    }

    pub fn select_device(&self, name: Option<String>) {
        let _ = self.cmd_tx.send(AudioCommand::SelectDevice(name));
    }

    pub fn set_auto_pause(&self, enabled: bool) {
        let _ = self.cmd_tx.send(AudioCommand::SetAutoPause(enabled));
    }

    pub fn refresh_devices(&self) {
        let _ = self.cmd_tx.send(AudioCommand::RefreshDevices);
    }

    pub fn shutdown(&mut self) {
        let _ = self.cmd_tx.send(AudioCommand::Shutdown);
        if let Some(handle) = self.join_handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for AudioEngineHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn list_output_device_names(host: &cpal::Host) -> Vec<String> {
    let mut names = Vec::new();
    if let Ok(devices) = host.output_devices() {
        for dev in devices {
            if let Ok(name) = dev.name() {
                if !names.contains(&name) {
                    names.push(name);
                }
            }
        }
    }
    names
}

fn find_target_device(host: &cpal::Host, preferred: Option<&str>) -> Option<(Device, String, bool)> {
    if let Some(wanted) = preferred {
        if let Ok(devices) = host.output_devices() {
            for dev in devices {
                if let Ok(name) = dev.name() {
                    if name == wanted {
                        return Some((dev, name, false));
                    }
                }
            }
        }
    }
    let default_dev = host.default_output_device()?;
    let default_name = default_dev
        .name()
        .unwrap_or_else(|_| "System Default".to_string());
    Some((default_dev, default_name, true))
}

fn open_stream_on_device(
    device: &Device,
    state: &Arc<SharedAudioState>,
    error_flag: &Arc<AtomicBool>,
) -> Result<Stream, String> {
    let supported = device
        .default_output_config()
        .map_err(|e| format!("No default output config: {e}"))?;

    let sample_format = supported.sample_format();
    let mut config: StreamConfig = supported.into();
    let sample_rate = config.sample_rate.0 as f32;
    let channels = (config.channels as usize).max(1);
    config.buffer_size = cpal::BufferSize::Default;

    let dsp = AudioDspEngine::new(sample_rate, state.chime_counter.load(Ordering::Relaxed));
    let state_cb = Arc::clone(state);
    let err_flag_cb = Arc::clone(error_flag);
    let err_callback = move |_err: cpal::StreamError| {
        err_flag_cb.store(true, Ordering::Relaxed);
    };

    let stream = match sample_format {
        SampleFormat::F32 => build_typed_stream::<f32>(
            device,
            &config,
            channels,
            dsp,
            state_cb,
            err_callback,
            |s| s,
        )?,
        SampleFormat::I16 => build_typed_stream::<i16>(
            device,
            &config,
            channels,
            dsp,
            state_cb,
            err_callback,
            |s| (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16,
        )?,
        SampleFormat::U16 => build_typed_stream::<u16>(
            device,
            &config,
            channels,
            dsp,
            state_cb,
            err_callback,
            |s| ((s.clamp(-1.0, 1.0) * 0.5 + 0.5) * u16::MAX as f32) as u16,
        )?,
        other => return Err(format!("Unsupported sample format: {other:?}")),
    };

    stream
        .play()
        .map_err(|e| format!("Failed to start audio stream: {e}"))?;
    Ok(stream)
}

fn build_typed_stream<T: cpal::Sample + cpal::SizedSample + 'static>(
    device: &Device,
    config: &StreamConfig,
    channels: usize,
    mut dsp: AudioDspEngine,
    state: Arc<SharedAudioState>,
    err_cb: impl FnMut(cpal::StreamError) + Send + 'static,
    convert: fn(f32) -> T,
) -> Result<Stream, String> {
    let mut stereo_scratch: Vec<(f32, f32)> = Vec::with_capacity(2048);

    device
        .build_output_stream(
            config,
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                let frame_count = data.len() / channels;
                if stereo_scratch.len() != frame_count {
                    stereo_scratch.resize(frame_count, (0.0, 0.0));
                }
                dsp.render_stereo(&state, &mut stereo_scratch);

                if channels == 2 {
                    for (frame_idx, (l, r)) in stereo_scratch.iter().enumerate() {
                        let base = frame_idx * 2;
                        data[base] = convert(*l);
                        data[base + 1] = convert(*r);
                    }
                } else if channels == 1 {
                    for (frame_idx, (l, r)) in stereo_scratch.iter().enumerate() {
                        data[frame_idx] = convert(0.5 * (*l + *r));
                    }
                } else {
                    for (frame_idx, (l, r)) in stereo_scratch.iter().enumerate() {
                        let base = frame_idx * channels;
                        data[base] = convert(*l);
                        data[base + 1] = convert(*r);
                        let zero = convert(0.0);
                        for extra in 2..channels {
                            data[base + extra] = zero;
                        }
                    }
                }
            },
            err_cb,
            None,
        )
        .map_err(|e| format!("Failed to build output stream: {e}"))
}

fn audio_manager_loop<F>(
    state: Arc<SharedAudioState>,
    cmd_rx: mpsc::Receiver<AudioCommand>,
    mut preferred_device: Option<String>,
    mut auto_pause_on_disconnect: bool,
    mut on_event: F,
) where
    F: FnMut(AudioEvent) + Send + 'static,
{
    let host = cpal::default_host();
    let stream_error_flag = Arc::new(AtomicBool::new(false));

    let mut active_stream: Option<Stream> = None;
    let mut active_device_name = String::new();
    let mut using_default_fallback = true;
    let mut last_device_list: Vec<String>;

    let rebuild_stream = |pref: Option<&str>,
                          active_stream: &mut Option<Stream>,
                          active_name: &mut String,
                          using_default: &mut bool,
                          on_event: &mut F| {
        *active_stream = None;
        stream_error_flag.store(false, Ordering::Relaxed);
        if let Some((dev, name, is_default)) = find_target_device(&host, pref) {
            match open_stream_on_device(&dev, &state, &stream_error_flag) {
                Ok(stream) => {
                    *active_stream = Some(stream);
                    *active_name = name;
                    *using_default = is_default;
                }
                Err(err) => {
                    *active_name = name;
                    *using_default = is_default;
                    on_event(AudioEvent::StreamError(err));
                }
            }
        } else {
            *active_name = "No audio output found".to_string();
            *using_default = true;
        }
    };

    last_device_list = list_output_device_names(&host);
    rebuild_stream(
        preferred_device.as_deref(),
        &mut active_stream,
        &mut active_device_name,
        &mut using_default_fallback,
        &mut on_event,
    );
    on_event(AudioEvent::DevicesUpdated {
        devices: last_device_list.clone(),
        active_device_name: active_device_name.clone(),
    });

    let mut poll_ticks = 0u32;

    loop {
        match cmd_rx.recv_timeout(Duration::from_millis(200)) {
            Ok(AudioCommand::SelectDevice(dev_opt)) => {
                preferred_device = dev_opt;
                rebuild_stream(
                    preferred_device.as_deref(),
                    &mut active_stream,
                    &mut active_device_name,
                    &mut using_default_fallback,
                    &mut on_event,
                );
                last_device_list = list_output_device_names(&host);
                on_event(AudioEvent::DevicesUpdated {
                    devices: last_device_list.clone(),
                    active_device_name: active_device_name.clone(),
                });
            }
            Ok(AudioCommand::SetAutoPause(enabled)) => {
                auto_pause_on_disconnect = enabled;
            }
            Ok(AudioCommand::RefreshDevices) => {
                last_device_list = list_output_device_names(&host);
                if active_stream.is_none() {
                    rebuild_stream(
                        preferred_device.as_deref(),
                        &mut active_stream,
                        &mut active_device_name,
                        &mut using_default_fallback,
                        &mut on_event,
                    );
                }
                on_event(AudioEvent::DevicesUpdated {
                    devices: last_device_list.clone(),
                    active_device_name: active_device_name.clone(),
                });
            }
            Ok(AudioCommand::Shutdown) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                drop(active_stream);
                break;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }

        poll_ticks = poll_ticks.wrapping_add(1);
        let stream_errored = stream_error_flag.swap(false, Ordering::Relaxed);

        // Poll device list & endpoint changes every ~800ms (4 x 200ms) or immediately on stream error
        if stream_errored || poll_ticks % 4 == 0 {
            let current_list = list_output_device_names(&host);
            let current_default_name = host
                .default_output_device()
                .and_then(|d| d.name().ok())
                .unwrap_or_default();

            let active_missing = !active_device_name.is_empty()
                && active_device_name != "No audio output found"
                && !current_list.iter().any(|n| n == &active_device_name);

            let default_endpoint_changed = preferred_device.is_none()
                && using_default_fallback
                && !current_default_name.is_empty()
                && current_default_name != active_device_name;

            let list_changed = current_list != last_device_list;
            last_device_list = current_list;

            if stream_errored || active_missing || default_endpoint_changed {
                let was_playing = state.playing.load(Ordering::Relaxed);
                let lost_name = active_device_name.clone();

                // Pause playback before switching if disconnect / endpoint loss occurred while playing
                if was_playing && auto_pause_on_disconnect && (stream_errored || active_missing || default_endpoint_changed) {
                    state.playing.store(false, Ordering::Relaxed);
                    on_event(AudioEvent::AutoPausedDisconnect {
                        lost_device: lost_name,
                    });
                }

                rebuild_stream(
                    preferred_device.as_deref(),
                    &mut active_stream,
                    &mut active_device_name,
                    &mut using_default_fallback,
                    &mut on_event,
                );

                on_event(AudioEvent::DevicesUpdated {
                    devices: last_device_list.clone(),
                    active_device_name: active_device_name.clone(),
                });
            } else if list_changed {
                // Check if user's preferred device just came back online
                if let Some(pref) = preferred_device.as_deref() {
                    if using_default_fallback && last_device_list.iter().any(|n| n == pref) {
                        rebuild_stream(
                            Some(pref),
                            &mut active_stream,
                            &mut active_device_name,
                            &mut using_default_fallback,
                            &mut on_event,
                        );
                    }
                }
                on_event(AudioEvent::DevicesUpdated {
                    devices: last_device_list.clone(),
                    active_device_name: active_device_name.clone(),
                });
            }
        }
    }
}
