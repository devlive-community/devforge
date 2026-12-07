//! When to restart a crashed process plugin.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Exponential backoff with a crash budget per time window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RestartPolicy {
    /// Delay after the first crash in the window; doubled for each further crash.
    pub initial_delay: Duration,
    pub max_delay: Duration,
    /// Crashes older than this are forgotten, so a plugin that stayed up recovers its budget.
    pub window: Duration,
    /// Crashes within the window after which the plugin is not restarted again.
    pub max_crashes: u32,
}

impl Default for RestartPolicy {
    fn default() -> Self {
        Self {
            initial_delay: Duration::from_secs(1),
            max_delay: Duration::from_secs(60),
            window: Duration::from_secs(5 * 60),
            max_crashes: 5,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestartDecision {
    /// Restart after `delay`; `attempt` counts crashes in the current window, from 1.
    Restart { attempt: u32, delay: Duration },
    /// Too many crashes in the window: leave the plugin stopped.
    GiveUp { crashes: u32 },
}

/// Crashes within the policy window.
#[derive(Debug, Clone)]
pub struct CrashHistory {
    policy: RestartPolicy,
    crashes: VecDeque<Instant>,
}

impl CrashHistory {
    pub fn new(policy: RestartPolicy) -> Self {
        Self {
            policy,
            crashes: VecDeque::new(),
        }
    }

    pub fn policy(&self) -> &RestartPolicy {
        &self.policy
    }

    /// Crashes currently counted.
    pub fn recent(&self) -> u32 {
        u32::try_from(self.crashes.len()).unwrap_or(u32::MAX)
    }

    /// Records a crash at `at` and decides what to do.
    pub fn record(&mut self, at: Instant) -> RestartDecision {
        while self
            .crashes
            .front()
            .is_some_and(|crash| at.saturating_duration_since(*crash) >= self.policy.window)
        {
            self.crashes.pop_front();
        }
        self.crashes.push_back(at);
        let crashes = self.recent();
        if crashes >= self.policy.max_crashes {
            return RestartDecision::GiveUp { crashes };
        }
        let factor = 2_u32.saturating_pow(crashes - 1);
        let delay = self
            .policy
            .initial_delay
            .saturating_mul(factor)
            .min(self.policy.max_delay);
        RestartDecision::Restart {
            attempt: crashes,
            delay,
        }
    }

    /// Forgets every crash, e.g. after the user restores a plugin.
    pub fn reset(&mut self) {
        self.crashes.clear();
    }
}

#[cfg(test)]
#[path = "restart_test.rs"]
mod tests;
