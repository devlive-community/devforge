//! The size of the whole interface: a percentage every window of this computer is shown at, by
//! the browser engine's own zoom.

use std::sync::Arc;

use devforge_base::Result;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::projects::Shell;
use crate::settings::{SettingsService, ZOOM};

/// The sizes the actions go through, in percent.
const STEPS: [u64; 11] = [50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200];
const NORMAL: u64 = 100;

/// What an action asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Zoom {
    In,
    Out,
    Reset,
}

impl Zoom {
    /// The size after `percent`; the largest and the smallest stay.
    pub fn from(self, percent: u64) -> u64 {
        match self {
            Self::In => STEPS.into_iter().find(|step| *step > percent),
            Self::Out => STEPS.into_iter().rev().find(|step| *step < percent),
            Self::Reset => Some(NORMAL),
        }
        .unwrap_or(percent)
    }
}

/// The size the interface is shown at, in percent.
pub fn percent(settings: &SettingsService) -> u64 {
    settings
        .settings()
        .get(ZOOM)
        .and_then(|value| value.as_u64())
        .unwrap_or(NORMAL)
        .clamp(STEPS[0], STEPS[STEPS.len() - 1])
}

/// Changes the size where the windows are.
pub fn change(shell: &Arc<dyn Shell>, settings: &SettingsService, zoom: Zoom) -> Result<()> {
    if let Some(asked) = shell.zoom(zoom) {
        return asked;
    }
    let now = percent(settings);
    match zoom.from(now) {
        next if next == now => Ok(()),
        next => settings.set(ZOOM, json!(next)),
    }
}

#[cfg(test)]
#[path = "zoom_test.rs"]
mod tests;
