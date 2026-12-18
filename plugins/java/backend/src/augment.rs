//! The extension point `org.devlive.devforge.java.augmentProvider`: plugins that give the
//! classes of Java sources members their text does not declare, such as those annotations
//! generate. An extension names the annotations it reads by simple name and its code:
//!
//! ```toml
//! [[extensions."org.devlive.devforge.java.augmentProvider"]]
//! id = "sample"
//! impl = "augment"
//! annotations = ["Getter", "Setter"]
//! ```
//!
//! For a file with one of them on a type or field, its code's `augment` gets the file's
//! annotated types ([`devforge_java_ide::AugmentRequest`]) and answers
//! `{types: [{name, members}]}`: for each type (by its name inside the file) the Java
//! declarations of its other members, written with the names the file uses.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use devforge_java_ide::{SourceFile, TypeMembers};
use devforge_process_sdk::Host;
use serde_json::Value;

use crate::navigation::Augmenter;

/// The point's full name.
pub const POINT: &str = "org.devlive.devforge.java.augmentProvider";
/// How long the list of extensions is trusted before it is asked for again.
const PROVIDERS_FOR: Duration = Duration::from_secs(10);
/// Answers kept, by request; all forgotten when there are more.
const CACHED: usize = 4_096;

/// An extension of the point.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Provider {
    pub plugin: String,
    pub id: Option<String>,
    /// The simple names of the annotations it reads.
    pub annotations: Vec<String>,
}

/// The providers among the IDE's answer to `extensions/list`.
pub fn providers(listed: Vec<devforge_process_sdk::Contribution>) -> Vec<Provider> {
    listed
        .into_iter()
        .filter(|c| c.callable)
        .map(|c| Provider {
            annotations: c.data["annotations"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect(),
            plugin: c.plugin,
            id: c.id,
        })
        .filter(|p| !p.annotations.is_empty())
        .collect()
}

/// What a provider answered: the members of each type.
pub fn answer(value: Value) -> Vec<TypeMembers> {
    serde_json::from_value::<Vec<TypeMembers>>(value["types"].clone()).unwrap_or_default()
}

/// Asks the providers the IDE lists.
#[derive(Debug)]
pub struct HostAugmenter {
    host: Host,
    providers: Mutex<Option<(Instant, Vec<Provider>)>>,
    answers: Mutex<HashMap<String, Vec<TypeMembers>>>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl HostAugmenter {
    pub fn new(host: Host) -> Self {
        Self {
            host,
            providers: Mutex::new(None),
            answers: Mutex::new(HashMap::new()),
        }
    }

    fn providers(&self) -> Vec<Provider> {
        let mut known = lock(&self.providers);
        if let Some((at, providers)) = &*known
            && at.elapsed() < PROVIDERS_FOR
        {
            return providers.clone();
        }
        let listed = match self.host.extensions(POINT) {
            Ok(listed) => providers(listed),
            Err(error) => {
                eprintln!("devforge-java: augment providers were not listed: {error}");
                Vec::new()
            }
        };
        *known = Some((Instant::now(), listed.clone()));
        listed
    }

    fn ask(&self, provider: &Provider, request: &Value) -> Vec<TypeMembers> {
        let key = format!("{}\u{0}{}", provider.plugin, request);
        if let Some(found) = lock(&self.answers).get(&key) {
            return found.clone();
        }
        let members = match self.host.call_extension(
            POINT,
            &provider.plugin,
            provider.id.as_deref(),
            "augment",
            request.clone(),
        ) {
            Ok(value) => answer(value),
            Err(error) => {
                eprintln!(
                    "devforge-java: {} did not augment a file: {error}",
                    provider.plugin
                );
                return Vec::new();
            }
        };
        let mut answers = lock(&self.answers);
        if answers.len() >= CACHED {
            answers.clear();
        }
        answers.insert(key, members.clone());
        members
    }
}

impl Augmenter for HostAugmenter {
    fn augment(&self, file: SourceFile) -> SourceFile {
        let providers = self.providers();
        if providers.is_empty() {
            return file;
        }
        let mut additions = Vec::new();
        for provider in &providers {
            let wanted = |name: &str| provider.annotations.iter().any(|a| a == name);
            let Some(request) = file.augment_request(&wanted) else {
                continue;
            };
            let Ok(request) = serde_json::to_value(&request) else {
                continue;
            };
            additions.extend(self.ask(provider, &request));
        }
        if additions.is_empty() {
            file
        } else {
            file.with_members(&additions)
        }
    }
}

#[cfg(test)]
#[path = "augment_test.rs"]
mod tests;
