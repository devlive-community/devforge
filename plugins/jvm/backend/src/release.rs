//! What a JDK says about itself in its `release` file: version, vendor, architecture and
//! modules, read without starting a JVM.

use std::collections::BTreeMap;
use std::path::Path;

/// The `KEY="value"` lines of a `release` file.
pub fn parse(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| {
            let value = value.trim();
            let value = value
                .strip_prefix('"')
                .and_then(|v| v.strip_suffix('"'))
                .unwrap_or(value);
            (key.trim().to_string(), value.to_string())
        })
        .collect()
}

/// A version as the toolchains plugin reads it (`21.0.5+11`, `8.0.392+8`, `22-ea+5`), from a
/// JDK's own spelling (`21.0.5+11-LTS`, `1.8.0_392-b08`, `25.0.4+7-LTS-jvmci-b01`,
/// `22-ea+5-2024`). `None` when it is not a version.
pub fn normalize_version(text: &str) -> Option<String> {
    let text = text.trim();
    // Java 8 and before: 1.<feature>.0_<update>[-b<build>].
    if let Some(rest) = text.strip_prefix("1.") {
        let (core, build) = match rest.split_once("-b") {
            Some((core, build)) => (core, Some(build)),
            None => (rest.split('-').next().unwrap_or(rest), None),
        };
        let (numbers, update) = match core.split_once('_') {
            Some((numbers, update)) => (numbers, Some(update)),
            None => (core, None),
        };
        let mut parts: Vec<&str> = numbers.split('.').collect();
        if parts.len() < 2 || !all_digits(parts[0]) {
            return None;
        }
        let feature = parts.remove(0);
        let minor = parts.first().copied().unwrap_or("0");
        let mut version = format!("{feature}.{minor}");
        if let Some(update) = update {
            let update = leading_digits(update);
            if update.is_empty() {
                return None;
            }
            version.push('.');
            version.push_str(update);
        }
        if let Some(build) = build.map(leading_digits).filter(|b| !b.is_empty()) {
            version.push('+');
            // `b08` is build 8.
            let trimmed = build.trim_start_matches('0');
            version.push_str(if trimmed.is_empty() { "0" } else { trimmed });
        }
        return all_digits_dotted(minor).then_some(version);
    }
    // Java 9 and later: <numbers>[-<pre>][+<build>[-<opt>]].
    let (before, build) = match text.split_once('+') {
        Some((before, after)) => (before, Some(leading_digits(after))),
        None => (text, None),
    };
    let (numbers, pre) = match before.split_once('-') {
        Some((numbers, pre)) => (numbers, Some(pre)),
        None => (before, None),
    };
    if !all_digits_dotted(numbers) {
        return None;
    }
    let mut version = numbers.to_string();
    // Only early access is a pre-release; `-LTS` and vendor tags are not.
    if let Some(pre) = pre.map(str::to_ascii_lowercase)
        && (pre.starts_with("ea") || pre.starts_with("beta") || pre.starts_with("rc"))
    {
        version.push('-');
        version.push_str(pre.split(['-', '+']).next().unwrap_or("ea"));
    }
    if let Some(build) = build.filter(|b| !b.is_empty()) {
        version.push('+');
        version.push_str(build);
    }
    Some(version)
}

fn leading_digits(text: &str) -> &str {
    let end = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    &text[..end]
}

fn all_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

fn all_digits_dotted(text: &str) -> bool {
    text.split('.').all(all_digits)
}

/// The vendor's short name, as the toolchains plugin and download catalogs use it, from the
/// `release` facts. `None` when the JDK does not say.
pub fn vendor(facts: &BTreeMap<String, String>) -> Option<String> {
    let implementor = facts.get("IMPLEMENTOR").map(|s| s.to_ascii_lowercase());
    let implementor_version = facts
        .get("IMPLEMENTOR_VERSION")
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let graal = facts.contains_key("GRAALVM_VERSION") || implementor_version.contains("graalvm");
    let implementor = implementor?;
    let named = |needle: &str| implementor.contains(needle);
    let vendor = if named("graalvm community") || (graal && implementor_version.contains("ce")) {
        "graalvm-ce"
    } else if graal && named("oracle") {
        "oracle-graalvm"
    } else if named("adoptium") || implementor_version.starts_with("temurin") {
        "temurin"
    } else if named("adoptopenjdk") {
        "adoptopenjdk"
    } else if named("azul") {
        "zulu"
    } else if named("amazon") {
        "corretto"
    } else if named("bellsoft") {
        "liberica"
    } else if named("microsoft") {
        "microsoft"
    } else if named("sap") {
        "sapmachine"
    } else if named("ibm") || named("openj9") || implementor_version.contains("semeru") {
        "semeru"
    } else if implementor_version.starts_with("jbr") {
        // Its runtime: `JBRSDK-17.0.14+1-…`.
        "jbr"
    } else if named("alibaba") {
        "dragonwell"
    } else if named("tencent") {
        "kona"
    } else if named("red hat") {
        "redhat"
    } else if named("oracle") {
        "oracle"
    } else {
        // Someone else (a Linux distribution, Homebrew…): their name as a word.
        let word: String = implementor
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|part| {
                !part.is_empty()
                    && !matches!(*part, "inc" | "corporation" | "ltd" | "s" | "r" | "o")
            })
            .collect::<Vec<_>>()
            .join("-");
        return (!word.is_empty()).then_some(word);
    };
    Some(vendor.to_string())
}

/// What this build has beyond a plain JDK: `javafx`, `crac`, `graalvm-native-image`.
pub fn features(facts: &BTreeMap<String, String>, home: &Path) -> Vec<String> {
    let modules = facts.get("MODULES").map(String::as_str).unwrap_or_default();
    let has = |module: &str| modules.split_whitespace().any(|m| m == module);
    let exe = std::env::consts::EXE_SUFFIX;
    let mut features = Vec::new();
    if has("javafx.base") || home.join("lib").join("javafx.properties").is_file() {
        features.push("javafx".to_string());
    }
    if has("jdk.crac") {
        features.push("crac".to_string());
    }
    if has("org.graalvm.nativeimage")
        || home
            .join("bin")
            .join(format!("native-image{exe}"))
            .is_file()
    {
        features.push("graalvm-native-image".to_string());
    }
    features
}

#[cfg(test)]
#[path = "release_test.rs"]
mod tests;
