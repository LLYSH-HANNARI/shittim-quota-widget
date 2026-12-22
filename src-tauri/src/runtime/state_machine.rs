use std::time::{Duration, Instant};

const VALID_PERSISTENT: &[&str] = &["idle", "thinking", "warning", "error", "offline"];
const VALID_TRANSIENT: &[&str] = &[
    "pressed",
    "dragged",
    "release",
    "petting",
    "success",
    "multi_harness",
    "theme_conflict",
];

pub struct WidgetStateMachine {
    persistent_state: String,
    transient_state: Option<String>,
    transient_until: Option<Instant>,
    last_petting: Option<Instant>,
    petting_cooldown: Duration,
}

impl Default for WidgetStateMachine {
    fn default() -> Self {
        Self::new("idle")
    }
}

impl WidgetStateMachine {
    pub fn new(initial: &str) -> Self {
        let persistent = if VALID_PERSISTENT.contains(&initial) {
            initial.to_string()
        } else {
            "idle".to_string()
        };
        Self {
            persistent_state: persistent,
            transient_state: None,
            transient_until: None,
            last_petting: None,
            petting_cooldown: Duration::from_secs(10),
        }
    }

    /// 定期或读取前自动过期瞬态状态，返回是否有状态变化
    pub fn poll_expiry(&mut self) -> bool {
        if let Some(until) = self.transient_until {
            if Instant::now() >= until {
                self.transient_state = None;
                self.transient_until = None;
                return true;
            }
        }
        false
    }

    pub fn current_state(&mut self) -> String {
        self.poll_expiry();
        self.transient_state
            .clone()
            .unwrap_or_else(|| self.persistent_state.clone())
    }

    pub fn persistent_state(&self) -> &str {
        &self.persistent_state
    }

    pub fn set_persistent_state(&mut self, state: &str) -> bool {
        if !VALID_PERSISTENT.contains(&state) || self.persistent_state == state {
            return false;
        }
        self.persistent_state = state.to_string();
        self.transient_state.is_none()
    }

    pub fn trigger_transient(&mut self, state: &str, duration_ms: u64) -> bool {
        if !VALID_TRANSIENT.contains(&state) {
            return false;
        }
        self.transient_state = Some(state.to_string());
        self.transient_until = if duration_ms > 0 {
            Some(Instant::now() + Duration::from_millis(duration_ms))
        } else {
            None
        };
        true
    }

    #[allow(dead_code)]
    pub fn clear_transient(&mut self) -> bool {
        self.transient_until = None;
        self.transient_state.take().is_some()
    }

    pub fn handle_pointer_down(&mut self) -> bool {
        self.trigger_transient("pressed", 0)
    }

    pub fn handle_drag_start(&mut self) -> bool {
        self.trigger_transient("dragged", 0)
    }

    pub fn handle_pointer_up(&mut self) -> bool {
        self.trigger_transient("release", 460)
    }

    pub fn handle_petting(&mut self) -> bool {
        let now = Instant::now();
        if let Some(last) = self.last_petting {
            if now.duration_since(last) < self.petting_cooldown {
                return false;
            }
        }
        self.last_petting = Some(now);
        self.trigger_transient("petting", 1600)
    }

    pub fn handle_turn_success(&mut self) -> bool {
        self.poll_expiry();
        if self.persistent_state == "thinking"
            || matches!(self.transient_state.as_deref(), Some("pressed" | "dragged"))
        {
            return false;
        }
        self.trigger_transient("success", 900)
    }
}
