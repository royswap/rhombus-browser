//! Tab model and aggressive RAM-saving lifecycle state machine.

use crate::animation::{SmoothValue, Spring};
use std::time::{Duration, Instant};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    ICoreWebView2, ICoreWebView2Controller, ICoreWebView2_19, ICoreWebView2_3,
    ICoreWebView2_8,
};
use windows_core::Interface;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabMemoryState {
    /// Restored from session but controller not yet created (0 renderer RAM).
    Unloaded,
    /// Active foreground tab (Normal memory target).
    Active,
    /// Hidden briefly (>30s): MemoryUsageTargetLevel::Low.
    LowMemory,
    /// Hidden longer (>5m, no audio): suspended via TrySuspend.
    Suspended,
    /// Deeply discarded (>20m or manual): controller closed, metadata preserved.
    Discarded,
}

pub struct Tab {
    pub id: u64,
    pub url: String,
    pub title: String,
    pub is_loading: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub is_playing_audio: bool,
    pub blocked_count: u64,
    pub memory_state: TabMemoryState,
    pub last_active: Instant,
    pub controller: Option<ICoreWebView2Controller>,
    pub webview: Option<ICoreWebView2>,

    // Smooth GPU animation states
    pub hover_anim: SmoothValue,
    pub close_hover_anim: SmoothValue,
    pub x_offset: SmoothValue,
    pub width_spring: Spring,
}

impl Tab {
    pub fn new(id: u64, url: String, title: String) -> Self {
        Self {
            id,
            url,
            title,
            is_loading: false,
            can_go_back: false,
            can_go_forward: false,
            is_playing_audio: false,
            blocked_count: 0,
            memory_state: TabMemoryState::Unloaded,
            last_active: Instant::now(),
            controller: None,
            webview: None,
            hover_anim: SmoothValue::new(0.0, 16.0),
            close_hover_anim: SmoothValue::new(0.0, 18.0),
            x_offset: SmoothValue::new(0.0, 22.0),
            width_spring: Spring::new(24.0, 320.0, 34.0),
        }
    }

    pub fn display_title(&self) -> &str {
        if !self.title.is_empty() {
            &self.title
        } else if self.url == "rhombus://newtab" || self.url.is_empty() {
            "New Tab"
        } else {
            &self.url
        }
    }

    pub fn set_memory_target_low(&self, low: bool) {
        if let Some(wv) = &self.webview {
            if let Ok(wv19) = wv.cast::<ICoreWebView2_19>() {
                let level = if low {
                    COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
                } else {
                    COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
                };
                unsafe {
                    let _ = wv19.SetMemoryUsageTargetLevel(level);
                }
            }
        }
    }

    pub fn refresh_audio_state(&mut self) {
        if let Some(wv) = &self.webview {
            if let Ok(wv8) = wv.cast::<ICoreWebView2_8>() {
                let mut playing = windows::core::BOOL::default();
                if unsafe { wv8.IsDocumentPlayingAudio(&mut playing) }.is_ok() {
                    self.is_playing_audio = playing.as_bool();
                }
            }
        }
    }

    pub fn try_suspend(&mut self) {
        if let Some(wv) = &self.webview {
            if let Ok(wv3) = wv.cast::<ICoreWebView2_3>() {
                unsafe {
                    let _ = wv3.TrySuspend(None);
                }
            }
        }
        self.memory_state = TabMemoryState::Suspended;
    }

    pub fn resume_from_background(&mut self) {
        self.last_active = Instant::now();
        if let Some(wv) = &self.webview {
            if self.memory_state == TabMemoryState::Suspended {
                if let Ok(wv3) = wv.cast::<ICoreWebView2_3>() {
                    unsafe {
                        let _ = wv3.Resume();
                    }
                }
            }
            self.set_memory_target_low(false);
            self.memory_state = TabMemoryState::Active;
        }
    }

    pub fn discard(&mut self) {
        if let Some(ctrl) = self.controller.take() {
            unsafe {
                let _ = ctrl.Close();
            }
        }
        self.webview = None;
        self.is_loading = false;
        self.memory_state = TabMemoryState::Discarded;
    }

    /// Evaluates idle time and returns the recommended next memory state.
    pub fn evaluate_memory_policy(
        &self,
        is_active_tab: bool,
        now: Instant,
        low_after: Duration,
        suspend_after: Duration,
        discard_after: Duration,
    ) -> TabMemoryState {
        if is_active_tab {
            return TabMemoryState::Active;
        }
        if matches!(self.memory_state, TabMemoryState::Unloaded | TabMemoryState::Discarded) {
            return self.memory_state;
        }
        if self.is_playing_audio {
            return TabMemoryState::Active;
        }
        let idle = now.saturating_duration_since(self.last_active);
        if idle >= discard_after {
            TabMemoryState::Discarded
        } else if idle >= suspend_after {
            TabMemoryState::Suspended
        } else if idle >= low_after {
            TabMemoryState::LowMemory
        } else {
            self.memory_state
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_policy_transitions_and_audio_exemption() {
        let mut tab = Tab::new(1, "https://example.com".into(), "Example".into());
        tab.memory_state = TabMemoryState::Active;
        let base = Instant::now();
        tab.last_active = base;

        let low = Duration::from_secs(30);
        let suspend = Duration::from_secs(300);
        let discard = Duration::from_secs(1200);

        assert_eq!(
            tab.evaluate_memory_policy(false, base + Duration::from_secs(10), low, suspend, discard),
            TabMemoryState::Active
        );
        assert_eq!(
            tab.evaluate_memory_policy(false, base + Duration::from_secs(35), low, suspend, discard),
            TabMemoryState::LowMemory
        );
        assert_eq!(
            tab.evaluate_memory_policy(false, base + Duration::from_secs(305), low, suspend, discard),
            TabMemoryState::Suspended
        );
        assert_eq!(
            tab.evaluate_memory_policy(false, base + Duration::from_secs(1300), low, suspend, discard),
            TabMemoryState::Discarded
        );

        // Audio-playing tab is never suspended or discarded.
        tab.is_playing_audio = true;
        assert_eq!(
            tab.evaluate_memory_policy(false, base + Duration::from_secs(2000), low, suspend, discard),
            TabMemoryState::Active
        );
    }
}
