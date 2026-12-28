//! JSON Schema validation for the editor.
//!
//! The document is an [`Instance`]: a JSON value whose every part knows where it stands in the
//! text, built by the language that read it (JSON, TOML, YAML). Schemas are plain
//! `serde_json` values gathered in a [`SchemaSet`] under their URLs; [`validate`] checks an
//! instance against one of them and says what is wrong where, as [`Problem`]s whose `key` is a
//! message of the plugin (`json.schema.*`). References to schemas the set does not hold are
//! listed, so that whoever loads schemas can fetch them and validate again.
//!
//! Keywords of drafts 4 to 2020-12 that say what a value may be are checked: `type`, `enum`,
//! `const`, the number, string, array and object limits, `pattern`, `properties`,
//! `patternProperties`, `additionalProperties`, `propertyNames`, `required`, `dependencies`,
//! `dependentRequired`, `dependentSchemas`, `items` (both forms), `prefixItems`,
//! `additionalItems`, `contains`, `allOf`, `anyOf`, `oneOf`, `not`, `if`/`then`/`else`,
//! `$ref` (with `$id`, `id`, `$anchor` and JSON pointers), and `deprecated`. The messages
//! some schemas carry (`errorMessage`, `patternErrorMessage`, `deprecationMessage`) are shown
//! in place of the plain ones. `format` and the `unevaluated*` keywords are not checked.
//!
//! [`Guide`] tells what a schema has for a place in a document: its properties, values and what
//! they are for, and [`suggest`] makes the items of a language service of that. [`Loader`] finds the schema of a file and gets it: from the disk, a cache or
//! the network the plugin gives it.

mod chosen;
pub mod glob;
mod guide;
mod instance;
mod schemas;
mod seek;
mod set;
pub mod suggest;
mod url;
mod validate;

pub use chosen::Chosen;
pub use guide::{About, Guide, Member, Step};
pub use instance::{Instance, Kind, Property, Span};
pub use schemas::{
    CATALOG_URL, Loader, Mapping, Remote, Settings, State, Status, file_url, read_schema,
};
pub use seek::Marked;
pub use set::SchemaSet;
pub use url::{resolve, split_fragment};
pub use validate::{Outcome, Problem, Severity, validate};
