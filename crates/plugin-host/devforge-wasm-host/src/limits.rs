//! Resource limits: per-call deadlines and fuel, and per-instance memory.

use std::thread;
use std::time::Duration;

use wasmtime::{EngineWeak, ResourceLimiter};

/// How often the engine epoch advances. Deadlines are rounded up to whole ticks.
pub(crate) const EPOCH_TICK: Duration = Duration::from_millis(10);

/// Limits for one export call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    /// Wall-clock time the call may take, host imports included.
    pub deadline: Duration,
    /// Fuel the call may consume; `None` leaves only the deadline.
    pub fuel: Option<u64>,
}

impl Budget {
    /// Default for commands, events and lifecycle calls.
    pub const DEFAULT: Self = Self {
        deadline: Duration::from_secs(2),
        fuel: None,
    };

    /// For interactive paths such as completion.
    pub const INTERACTIVE: Self = Self {
        deadline: Duration::from_millis(100),
        fuel: None,
    };

    /// Epoch ticks until the deadline; one extra tick because the next tick may be imminent.
    pub(crate) fn ticks(&self) -> u64 {
        let tick = EPOCH_TICK.as_nanos();
        let ticks = self.deadline.as_nanos().div_ceil(tick).max(1) + 1;
        u64::try_from(ticks).unwrap_or(u64::MAX)
    }

    pub(crate) fn fuel(&self) -> u64 {
        self.fuel.unwrap_or(u64::MAX)
    }
}

impl Default for Budget {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Limits for one plugin instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Budget of calls that do not name their own.
    pub call: Budget,
    /// Total bytes of all linear memories of the instance.
    pub memory_bytes: usize,
    /// Total elements of all tables of the instance.
    pub table_elements: usize,
}

impl Limits {
    pub const DEFAULT_MEMORY_BYTES: usize = 256 << 20;
    pub const DEFAULT_TABLE_ELEMENTS: usize = 1 << 20;
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            call: Budget::DEFAULT,
            memory_bytes: Self::DEFAULT_MEMORY_BYTES,
            table_elements: Self::DEFAULT_TABLE_ELEMENTS,
        }
    }
}

/// Which limit stopped a call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Exceeded {
    Memory,
    Tables,
}

/// Tracks the totals of one store and refuses growth past the limits with a trap.
#[derive(Debug)]
pub(crate) struct Limiter {
    memory_limit: usize,
    table_limit: usize,
    memory: usize,
    tables: usize,
    /// Set when a growth was refused; read and cleared after the call.
    pub exceeded: Option<Exceeded>,
}

impl Limiter {
    pub fn new(limits: &Limits) -> Self {
        Self {
            memory_limit: limits.memory_bytes,
            table_limit: limits.table_elements,
            memory: 0,
            tables: 0,
            exceeded: None,
        }
    }
}

fn grow(total: &mut usize, limit: usize, current: usize, desired: usize) -> bool {
    let next = total.saturating_add(desired.saturating_sub(current));
    if next > limit {
        return false;
    }
    *total = next;
    true
}

impl ResourceLimiter for Limiter {
    fn memory_growing(
        &mut self,
        current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        if grow(&mut self.memory, self.memory_limit, current, desired) {
            return Ok(true);
        }
        self.exceeded = Some(Exceeded::Memory);
        Err(wasmtime::Error::msg("plugin memory limit exceeded"))
    }

    fn table_growing(
        &mut self,
        current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        if grow(&mut self.tables, self.table_limit, current, desired) {
            return Ok(true);
        }
        self.exceeded = Some(Exceeded::Tables);
        Err(wasmtime::Error::msg("plugin table limit exceeded"))
    }
}

/// Advances the epoch of the engine every [`EPOCH_TICK`] until the engine is dropped.
pub(crate) fn start_ticker(engine: EngineWeak) -> std::io::Result<()> {
    thread::Builder::new()
        .name("devforge-wasm-epoch".into())
        .spawn(move || {
            loop {
                thread::sleep(EPOCH_TICK);
                match engine.upgrade() {
                    Some(engine) => engine.increment_epoch(),
                    None => break,
                }
            }
        })
        .map(drop)
}

#[cfg(test)]
#[path = "limits_test.rs"]
mod tests;
