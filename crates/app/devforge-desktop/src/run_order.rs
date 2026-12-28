//! What one run configuration has other ones do: those that run to their end before it
//! (`before`), and those a configuration of the platform's [`GROUP_TYPE`] starts together.

use devforge_base::{Error, Result};

use crate::run_configurations::{Configuration, GROUP_TYPE};

/// Finds a configuration by its name.
pub type Lookup<'a> = &'a dyn Fn(&str) -> Result<Configuration>;

/// The names of the configurations `configuration` starts, for a group.
fn named(configuration: &Configuration) -> Vec<String> {
    let listed = configuration.options["configurations"].as_array();
    listed
        .into_iter()
        .flatten()
        .filter_map(|name| name.as_str().map(String::from))
        .collect()
}

/// Whether `configuration` starts others and nothing itself.
pub fn is_group(configuration: &Configuration) -> bool {
    configuration.kind == GROUP_TYPE
}

/// Fails when `configuration` would, through others, wait for itself or start itself, or when
/// one of those is gone.
pub fn check(configuration: &Configuration, lookup: Lookup) -> Result<()> {
    walk(configuration, lookup, &mut Vec::new())
}

fn walk(configuration: &Configuration, lookup: Lookup, path: &mut Vec<String>) -> Result<()> {
    if let Some(at) = path.iter().position(|name| *name == configuration.name) {
        let mut round = path.split_off(at);
        round.push(configuration.name.clone());
        return Err(Error::new("run.configuration.circular").with("names", round.join(" → ")));
    }
    path.push(configuration.name.clone());
    let mut others = if is_group(configuration) {
        named(configuration)
    } else {
        Vec::new()
    };
    others.extend(configuration.before.iter().cloned());
    for name in others {
        walk(&lookup(&name)?, lookup, path)?;
    }
    path.pop();
    Ok(())
}

/// What starts for `configuration`: itself, or for a group what it names, groups among them
/// opened, each once. [`check`] comes first.
pub fn members(configuration: Configuration, lookup: Lookup) -> Result<Vec<Configuration>> {
    let mut found: Vec<Configuration> = Vec::new();
    let mut open = vec![configuration];
    while let Some(next) = open.pop() {
        if is_group(&next) {
            for name in named(&next).iter().rev() {
                open.push(lookup(name)?);
            }
        } else if found.iter().all(|known| known.name != next.name) {
            found.push(next);
        }
    }
    Ok(found)
}

/// Puts `to` for the name `from` where `configuration` names it; whether it did.
pub fn rename(configuration: &mut Configuration, from: &str, to: &str) -> bool {
    let mut changed = false;
    for name in &mut configuration.before {
        if name == from {
            *name = to.to_string();
            changed = true;
        }
    }
    if is_group(configuration) {
        let listed = configuration.options["configurations"].as_array_mut();
        for name in listed.into_iter().flatten() {
            if name == from {
                *name = to.into();
                changed = true;
            }
        }
    }
    changed
}

#[cfg(test)]
#[path = "run_order_test.rs"]
mod tests;
