//! Translations.
//!
//! The platform and every plugin ship their messages in the source language, English. Every
//! other language comes from language pack plugins, each translating several targets (the
//! platform or plugins) for a range of their versions. For one locale and one target the
//! catalog merges, highest first: the user's overrides, matching language packs, the target's
//! own file for that locale, and English. Messages use ICU MessageFormat; formatting happens
//! in the frontend, the catalog only selects text.

mod catalog;
mod messages;

pub use catalog::{Bundle, Coverage, PackTarget, SOURCE_LOCALE, Source, TranslationCatalog};
pub use messages::{Messages, parse_messages, placeholders};
