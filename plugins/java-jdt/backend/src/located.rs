//! Libraries for the project's tree: the JDK a project is compiled with, and where a class JDT LS
//! names (`jdt://contents/<archive>/<package>/<Class>.class?…`) is.

use std::path::Path;

use serde_json::{Value, json};

/// The JDK at `home` as a library: the classes of its image or `rt.jar`, and its sources.
pub fn jdk(home: &Path, name: &str) -> Value {
    let home = home.display().to_string().replace('\\', "/");
    let home = home.trim_start_matches('/');
    json!({
        "name": name,
        "sdk": true,
        "classes": [
            format!("jar:///{home}/jre/lib/rt.jar!/"),
            format!("jrt:///{home}/lib/modules!/"),
            format!("jrt:///{home}!/"),
        ],
        "sources": [format!("jar:///{home}/lib/src.zip!/"), format!("jar:///{home}/src.zip!/")],
    })
}

/// The archive (or the module of a JDK) `uri` names a class of, and the class's file in it.
pub fn class(uri: &str) -> Option<Value> {
    let rest = uri.strip_prefix("jdt://contents/")?;
    let mut parts = rest.split('?').next()?.split('/');
    let (archive, package, class) = (parts.next()?, parts.next()?, parts.next()?);
    let entry = if package.is_empty() {
        class.to_string()
    } else {
        format!("{}/{class}", package.replace('.', "/"))
    };
    Some(json!({ "archive": archive, "entry": entry }))
}

#[cfg(test)]
#[path = "located_test.rs"]
mod tests;
