//! The plugin manager: which plugins exist, what state each is in, what they contribute, and
//! how they are installed, updated and removed while the IDE runs.

mod activation;
mod contributions;
mod disabled;
mod dynamic;
mod entitlements;
mod journal;
mod language_packs;
mod layout;
mod lifecycle;
mod package;
mod perf;
mod registry;
mod resources;
mod runtimes;
mod snapshot;
mod staging;
mod state;

pub use activation::{ActivationIndex, Trigger, glob_matches};
pub use contributions::{
    ACTIONS_POINT, Contributions, PluginExtension, SETTINGS_POINT, load_contributions,
    unload_contributions,
};
pub use disabled::DisabledList;
pub use dynamic::{DynamicCheck, check_dynamic, check_dynamic_manifest};
pub use entitlements::{
    CommunityEntitlements, ENTITLEMENTS_CHANGED, EntitlementProvider, EntitlementsChanged,
    LicenseInfo, check_entitled, edition_feature,
};
pub use journal::{Journal, PendingAction, PendingOp, Transaction, TxState, new_txid};
pub use language_packs::{LanguagePack, read_language_pack};
pub use layout::PluginDirs;
pub use lifecycle::{
    ChangeOutcome, CrashPolicy, DisableImpact, FailureRelay, FailureWindow, KeptVersion,
    PackChanges, PluginInstance, PluginLoader, PluginManager, PluginSettingsStore, StoredSettings,
    UpdateFiles, kept_version, pack_changes,
};
pub use package::{
    AUTHOR_SIGNATURE, DIGESTS_FILE, MANIFEST_FILE, MARKETPLACE_SIGNATURE, PackageBuilder,
    PackageLimits, check_path, parse_digests, render_digests,
};
pub use perf::{
    BUCKETS_MS, CallKind, CallStats, MeasuredLoader, PerfRecorder, PerfThresholds, PluginPerf,
    SlowCall,
};
pub use registry::{
    InstallReason, Origin, PLUGIN_STATE_CHANGED, PluginRecord, PluginRegistry, PluginStateChanged,
};
pub use resources::{Fetcher, ResourceStore, resource_key};
pub use runtimes::RuntimeLoaders;
pub use snapshot::{
    InstalledPlugin, InstalledPlugins, invalidate_snapshot, load_installed, scan_installed,
};
pub use staging::{StagedPlugin, Staging, Target, added_permissions, check_target};
pub use state::{PluginEvent, PluginState};
