//! Lifecycle tests over the sample plugins in `plugins/samples`.
//!
//! The tests build the samples, pack them into `.dfp` packages, stage and install them in a
//! temporary plugin directory, and drive them through a plugin manager with the WASM and
//! process loaders: activation, calls, hot update with state transfer, rollback, unload,
//! uninstall and quarantine. A native plugin's update takes the pending path and completes
//! when the bootstrapper applies the journal.

#[cfg(test)]
mod samples;

#[cfg(test)]
#[path = "lifecycle_test.rs"]
mod tests;
