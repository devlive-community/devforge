//! Manifest data types. Field names follow `plugin.toml` (kebab-case tables, snake/camel keys
//! as documented); unknown fields are rejected so typos surface at build time.

use std::collections::BTreeMap;

use devforge_base::PluginId;
use semver::{Version, VersionReq};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub schema: u32,
    pub plugin: PluginInfo,
    #[serde(default)]
    pub compatibility: Compatibility,
    #[serde(default)]
    pub dependencies: BTreeMap<PluginId, VersionReq>,
    #[serde(default, rename = "optional-dependencies")]
    pub optional_dependencies: BTreeMap<PluginId, VersionReq>,
    #[serde(default)]
    pub incompatible: BTreeMap<PluginId, VersionReq>,
    #[serde(default)]
    pub permissions: Permissions,
    #[serde(default)]
    pub activation: Activation,
    #[serde(default, rename = "extension-points")]
    pub extension_points: Vec<ExtensionPointDecl>,
    /// Contributions keyed by the full extension point id. The payload belongs to the point's
    /// owner and is kept as data.
    #[serde(default)]
    pub extensions: BTreeMap<String, Vec<Value>>,
    #[serde(default)]
    pub services: Vec<ServiceDecl>,
    #[serde(default)]
    pub actions: Vec<ActionDecl>,
    #[serde(default)]
    pub settings: Option<SettingsDecl>,
    #[serde(default)]
    pub pack: Option<PackDecl>,
    #[serde(default, rename = "language-pack")]
    pub language_pack: Option<LanguagePackDecl>,
    /// Large external components downloaded when first needed.
    #[serde(default)]
    pub resources: Vec<ResourceDecl>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginInfo {
    pub id: PluginId,
    /// Translation key of the display name.
    pub name: String,
    pub version: Version,
    #[serde(default)]
    pub kind: PluginKind,
    #[serde(default)]
    pub vendor: Option<Vendor>,
    /// SPDX expression or `Commercial`.
    #[serde(default)]
    pub license: Option<String>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub edition: Edition,
    /// Finer-grained entitlements required in addition to the edition.
    #[serde(default)]
    pub entitlements: Vec<String>,
    #[serde(default)]
    pub runtime: Option<Runtime>,
    /// Entry file inside the package (component, executable or library).
    #[serde(default)]
    pub entry: Option<String>,
    #[serde(default)]
    pub dynamic: DynamicMode,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Vendor {
    pub name: String,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PluginKind {
    #[default]
    Plugin,
    /// No code; installs a set of member plugins.
    Pack,
    /// No code; translations of the platform and of other plugins into one language.
    LanguagePack,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Edition {
    #[default]
    Community,
    Ultimate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Runtime {
    /// Linked into the IDE; first-party language engines only.
    Native,
    Wasm,
    Process,
}

/// Whether the plugin may be loaded and unloaded without a restart.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DynamicMode {
    /// Decided by the platform from the runtime and the extension points used.
    #[default]
    Auto,
    /// Every change needs a restart.
    RestartRequired,
}

impl Serialize for DynamicMode {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Auto => serializer.serialize_str("auto"),
            Self::RestartRequired => serializer.serialize_bool(false),
        }
    }
}

impl<'de> Deserialize<'de> for DynamicMode {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Flag(bool),
            Text(String),
        }
        match Raw::deserialize(deserializer)? {
            Raw::Flag(false) => Ok(Self::RestartRequired),
            Raw::Flag(true) => Ok(Self::Auto),
            Raw::Text(text) if text == "auto" => Ok(Self::Auto),
            Raw::Text(other) => Err(serde::de::Error::custom(format!(
                "dynamic must be \"auto\" or false, found \"{other}\""
            ))),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Compatibility {
    /// Platform version range, e.g. `>=1.0.0, <2.0.0`.
    #[serde(default)]
    pub platform: Option<VersionReq>,
    /// API package versions, e.g. `devforge:platform = "^1.2"`.
    #[serde(default)]
    pub api: BTreeMap<String, VersionReq>,
    /// Empty means every operating system.
    #[serde(default)]
    pub os: Vec<String>,
    /// Empty means every architecture.
    #[serde(default)]
    pub arch: Vec<String>,
}

/// Requested capabilities per category. Grammar of each entry is checked by the validator.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Permissions {
    #[serde(default)]
    pub fs: Vec<String>,
    #[serde(default)]
    pub process: Vec<String>,
    #[serde(default)]
    pub network: Vec<String>,
    #[serde(default)]
    pub workspace: Vec<String>,
    #[serde(default)]
    pub ui: Vec<String>,
    #[serde(default)]
    pub secrets: Vec<String>,
    /// `credentials`: the credentials of the user's accounts (see the platform's `account`
    /// extension point), to reach the services they are for.
    #[serde(default)]
    pub accounts: Vec<String>,
    /// `complete`: fill in text at the editor's cursor with the user's completion model, as
    /// the user's AI settings allow (the request is logged like any other).
    #[serde(default)]
    pub ai: Vec<String>,
}

impl Permissions {
    pub fn is_empty(&self) -> bool {
        self.fs.is_empty()
            && self.process.is_empty()
            && self.network.is_empty()
            && self.workspace.is_empty()
            && self.ui.is_empty()
            && self.secrets.is_empty()
            && self.accounts.is_empty()
            && self.ai.is_empty()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Activation {
    /// Events that instantiate the plugin's code, e.g. `workspaceContains:**/pom.xml`.
    #[serde(default)]
    pub on: Vec<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Level {
    #[default]
    App,
    Project,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtensionPointDecl {
    /// Short name; the full id is `<plugin id>.<name>`.
    pub name: String,
    /// WIT interface implemented by extensions, when they carry code.
    #[serde(default)]
    pub interface: Option<String>,
    #[serde(default)]
    pub area: Level,
    #[serde(default)]
    pub dynamic: bool,
    #[serde(default)]
    pub declarative: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceDecl {
    pub interface: String,
    #[serde(rename = "impl")]
    pub implementation: String,
    #[serde(default)]
    pub level: Level,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActionDecl {
    pub id: String,
    pub command: String,
    /// Translation key.
    pub text: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub when: Option<String>,
    #[serde(default)]
    pub groups: Vec<String>,
    #[serde(default)]
    pub keybinding: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingsDecl {
    /// JSON Schema file inside the package: an object schema whose `properties` are the
    /// settings. Either this or `properties`.
    #[serde(default)]
    pub schema: Option<String>,
    /// The settings written in the manifest, in the order the page shows them: each the JSON
    /// Schema of one setting with its name as `key`, such as
    /// `{key = "timeout", type = "integer", minimum = 1, default = 30, title = "settings.timeout"}`.
    /// Either this or `schema`.
    #[serde(default)]
    pub properties: Vec<Value>,
    /// Version of the settings layout, raised when stored values need migrating.
    #[serde(default = "first_settings_version")]
    pub version: u32,
    #[serde(default)]
    pub page: Option<Value>,
}

fn first_settings_version() -> u32 {
    1
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackDecl {
    pub members: Vec<PackMember>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackMember {
    pub id: PluginId,
    pub version: VersionReq,
    /// The user may untick it when installing the pack.
    #[serde(default)]
    pub optional: bool,
    /// Bridges a feature until its native replacement ships; removed by later pack versions.
    #[serde(default)]
    pub transitional: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LanguagePackDecl {
    /// BCP 47 tag, e.g. `zh-CN`.
    pub locale: String,
    /// The language's name in itself, shown in the language picker.
    #[serde(rename = "native-name")]
    pub native_name: String,
    pub targets: Vec<LanguagePackTarget>,
}

/// Translations for one plugin (or the platform). Applied only while the installed version
/// of the target matches `version`; a target that is not installed is ignored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LanguagePackTarget {
    pub plugin: PluginId,
    pub version: VersionReq,
    /// Key → message file inside the package.
    pub file: String,
}

/// An external component (language server, debug adapter, …) the plugin downloads on first
/// use instead of carrying it in its package.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResourceDecl {
    pub id: String,
    /// The upstream version; not necessarily semantic.
    pub version: String,
    pub kind: ResourceKind,
    /// `any`, or `<os>-<arch>` such as `linux-x86_64`; a resource id may be declared once per
    /// platform.
    #[serde(default = "any_platform")]
    pub platform: String,
    /// `https` URL, tried first.
    pub url: String,
    /// Further `https` URLs or `@settings:<key>` references to them, tried in order.
    #[serde(default)]
    pub mirrors: Vec<String>,
    /// Lowercase hex sha256 of the downloaded file.
    pub sha256: String,
    /// Size of the downloaded file in bytes.
    pub size: u64,
    /// SPDX expression shown before downloading.
    #[serde(default)]
    pub license: Option<String>,
    /// Toolchains needed to run the resource, e.g. `@toolchain:jdk>=21`.
    #[serde(default)]
    pub requires: Vec<String>,
}

fn any_platform() -> String {
    ANY_PLATFORM.to_string()
}

/// The platform value of a resource that runs everywhere.
pub const ANY_PLATFORM: &str = "any";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ResourceKind {
    /// A `.zip`, `.tar.gz` or `.tgz` file, unpacked.
    Archive,
    /// Kept as downloaded.
    File,
    /// A Java archive, kept as downloaded.
    Jar,
}

impl Manifest {
    /// The declaration of resource `id` for `platform` (`<os>-<arch>`), preferring one made
    /// for that platform over one for any.
    pub fn resource(&self, id: &str, platform: &str) -> Option<&ResourceDecl> {
        let declared = || self.resources.iter().filter(move |r| r.id == id);
        declared()
            .find(|r| r.platform == platform)
            .or_else(|| declared().find(|r| r.platform == ANY_PLATFORM))
    }

    pub fn id(&self) -> &PluginId {
        &self.plugin.id
    }

    /// The object schema of the settings written in the manifest (`[[settings.properties]]`),
    /// each ordered by where it stands (`x-order`) unless it says otherwise; `None` when the
    /// plugin has no such settings.
    pub fn inline_settings_schema(&self) -> Option<Value> {
        let settings = self.settings.as_ref()?;
        if settings.properties.is_empty() {
            return None;
        }
        let mut properties = serde_json::Map::new();
        for (index, property) in settings.properties.iter().enumerate() {
            let mut fields = property.as_object().cloned().unwrap_or_default();
            let Some(key) = fields
                .remove("key")
                .and_then(|key| key.as_str().map(str::to_owned))
            else {
                continue;
            };
            fields
                .entry("x-order")
                .or_insert_with(|| Value::from(index));
            properties.insert(key, Value::Object(fields));
        }
        Some(serde_json::json!({ "type": "object", "properties": properties }))
    }

    /// The settings layout version, when the plugin has settings.
    pub fn settings_version(&self) -> Option<u32> {
        self.settings.as_ref().map(|settings| settings.version)
    }

    pub fn is_pack(&self) -> bool {
        self.plugin.kind == PluginKind::Pack
    }

    pub fn is_language_pack(&self) -> bool {
        self.plugin.kind == PluginKind::LanguagePack
    }

    /// Full id of a point this plugin declares.
    pub fn extension_point_id(&self, decl: &ExtensionPointDecl) -> String {
        format!("{}.{}", self.plugin.id, decl.name)
    }
}
