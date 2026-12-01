use std::sync::atomic::Ordering;

use crate::audio::shared::SharedAudioState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusPhase {
    Idle,
    Focus,
    Break,
}

#[derive(Debug, Clone)]
pub struct TimerManager {
    pub sleep_remaining_secs: Option<u32>,
    pub focus_phase: FocusPhase,
    pub focus_remaining_secs: u32,
    pub focus_session_count: u32,
    pub focus_duration_mins: u32,
    pub break_duration_mins: u32,
}

#[derive(Debug, Default, Clone)]
pub struct TimerTickOutcome {
    pub sleep_completed: bool,
    pub focus_phase_changed: Option<FocusPhase>,
}

impl TimerManager {
    pub fn new(focus_mins: u32, break_mins: u32) -> Self {
        Self {
            sleep_remaining_secs: None,
            focus_phase: FocusPhase::Idle,
            focus_remaining_secs: 0,
            focus_session_count: 1,
            focus_duration_mins: focus_mins.clamp(1, 180),
            break_duration_mins: break_mins.clamp(1, 60),
        }
    }

    pub fn start_sleep(&mut self, minutes: u32, audio: &SharedAudioState) {
        if minutes == 0 {
            self.cancel_sleep(audio);
            return;
        }
        self.sleep_remaining_secs = Some(minutes * 60);
        audio.sleep_fade_gain.store(1.0);
        if !audio.playing.load(Ordering::Relaxed) {
            audio.playing.store(true, Ordering::Relaxed);
        }
    }

    pub fn cancel_sleep(&mut self, audio: &SharedAudioState) {
        self.sleep_remaining_secs = None;
        audio.sleep_fade_gain.store(1.0);
    }

    pub fn start_focus(&mut self, audio: &SharedAudioState) {
        self.focus_phase = FocusPhase::Focus;
        self.focus_remaining_secs = self.focus_duration_mins * 60;
        self.focus_session_count = 1;
        audio.focus_duck_gain.store(1.0);
        audio.playing.store(true, Ordering::Relaxed);
        audio.trigger_chime();
    }

    pub fn skip_focus_phase(&mut self, audio: &SharedAudioState) {
        match self.focus_phase {
            FocusPhase::Idle => self.start_focus(audio),
            FocusPhase::Focus => {
                self.focus_phase = FocusPhase::Break;
                self.focus_remaining_secs = self.break_duration_mins * 60;
                audio.focus_duck_gain.store(0.0);
                audio.trigger_chime();
            }
            FocusPhase::Break => {
                self.focus_phase = FocusPhase::Focus;
                self.focus_session_count += 1;
                self.focus_remaining_secs = self.focus_duration_mins * 60;
                audio.focus_duck_gain.store(1.0);
                audio.playing.store(true, Ordering::Relaxed);
                audio.trigger_chime();
            }
        }
    }

    pub fn stop_focus(&mut self, audio: &SharedAudioState) {
        self.focus_phase = FocusPhase::Idle;
        self.focus_remaining_secs = 0;
        audio.focus_duck_gain.store(1.0);
    }

    pub fn tick_one_second(&mut self, audio: &SharedAudioState) -> TimerTickOutcome {
        let mut outcome = TimerTickOutcome::default();

        // Sleep timer tick (smooth 60s fade-out)
        if let Some(rem) = self.sleep_remaining_secs {
            if rem <= 1 {
                self.sleep_remaining_secs = None;
                audio.playing.store(false, Ordering::Relaxed);
                audio.sleep_fade_gain.store(1.0);
                outcome.sleep_completed = true;
            } else {
                let next = rem - 1;
                self.sleep_remaining_secs = Some(next);
                let fade = if next <= 60 {
                    (next as f32 / 60.0).clamp(0.02, 1.0)
                } else {
                    1.0
                };
                audio.sleep_fade_gain.store(fade);
            }
        }

        // Focus (Pomodoro) timer tick
        if self.focus_phase != FocusPhase::Idle {
            if self.focus_remaining_secs <= 1 {
                match self.focus_phase {
                    FocusPhase::Focus => {
                        self.focus_phase = FocusPhase::Break;
                        self.focus_remaining_secs = self.break_duration_mins * 60;
                        audio.focus_duck_gain.store(0.0);
                        audio.trigger_chime();
                        outcome.focus_phase_changed = Some(FocusPhase::Break);
                    }
                    FocusPhase::Break => {
                        self.focus_phase = FocusPhase::Focus;
                        self.focus_session_count += 1;
                        self.focus_remaining_secs = self.focus_duration_mins * 60;
                        audio.focus_duck_gain.store(1.0);
                        audio.playing.store(true, Ordering::Relaxed);
                        audio.trigger_chime();
                        outcome.focus_phase_changed = Some(FocusPhase::Focus);
                    }
                    FocusPhase::Idle => {}
                }
            } else {
                self.focus_remaining_secs -= 1;
            }
        }

        outcome
    }

    pub fn status_badge(&self) -> String {
        if self.focus_phase != FocusPhase::Idle {
            let mins = self.focus_remaining_secs / 60;
            let secs = self.focus_remaining_secs % 60;
            let label = match self.focus_phase {
                FocusPhase::Focus => "Focus",
                FocusPhase::Break => "Break",
                FocusPhase::Idle => "",
            };
            return format!("{label} {mins:02}:{secs:02}");
        }
        if let Some(rem) = self.sleep_remaining_secs {
            let mins = rem / 60;
            let secs = rem % 60;
            return format!("Sleep {mins:02}:{secs:02}");
        }
        String::new()
    }

    pub fn format_sleep_countdown(&self) -> String {
        match self.sleep_remaining_secs {
            Some(rem) => format!("{:02}:{:02}", rem / 60, rem % 60),
            None => "Off".to_string(),
        }
    }

    pub fn format_focus_countdown(&self) -> String {
        if self.focus_phase == FocusPhase::Idle {
            format!("{:02}:00", self.focus_duration_mins)
        } else {
            format!(
                "{:02}:{:02}",
                self.focus_remaining_secs / 60,
                self.focus_remaining_secs % 60
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sleep_timer_fades_during_final_minute_and_pauses() {
        let audio = SharedAudioState::new();
        audio.playing.store(true, Ordering::Relaxed);
        let mut mgr = TimerManager::new(25, 5);
        mgr.start_sleep(2, &audio); // 120s

        for _ in 0..89 {
            let out = mgr.tick_one_second(&audio);
            assert!(!out.sleep_completed);
        }
        // Remaining 31s -> sleep_fade_gain should be ~31/60
        let gain = audio.sleep_fade_gain.load();
        assert!(gain < 0.6 && gain > 0.4, "Unexpected fade gain: {gain}");

        for _ in 0..30 {
            mgr.tick_one_second(&audio);
        }
        let final_out = mgr.tick_one_second(&audio);
        assert!(final_out.sleep_completed);
        assert!(!audio.playing.load(Ordering::Relaxed));
        assert_eq!(audio.sleep_fade_gain.load(), 1.0);
    }
}
