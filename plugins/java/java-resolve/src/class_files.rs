//! Classes read from class files: a JDK's (its image, or `rt.jar` before 9) and jars'.

use std::path::Path;

use devforge_java_stubs::{JdkClasses, binary_stub};
use devforge_jvm_api::archive::{JImage, Jar};

use crate::class_path::ClassSet;

/// Adds the classes of the JDK at `home`.
pub fn add_jdk(classes: &mut ClassSet, home: &Path) -> Result<(), String> {
    match JdkClasses::of(home).map_err(|e| format!("not a JDK: {} ({e:?})", home.display()))? {
        JdkClasses::Image(path) => {
            let image = JImage::open(&path).map_err(|e| format!("{}: {e:?}", path.display()))?;
            let names = image
                .names()
                .map_err(|e| format!("{}: {e:?}", path.display()))?;
            for name in names.iter().filter(|name| name.ends_with(".class")) {
                let Some(module) = name.split('/').nth(1) else {
                    continue;
                };
                let Ok(Some(bytes)) = image.read(name) else {
                    continue;
                };
                let mut nested = |internal: &str| {
                    image
                        .read(&format!("/{module}/{internal}.class"))
                        .ok()
                        .flatten()
                };
                if let Ok(Some(stub)) = binary_stub(&bytes, &mut nested) {
                    if let Some(package) = &stub.package {
                        classes.add_module_package(module, package);
                    }
                    classes.add_stub(&stub);
                }
            }
            Ok(())
        }
        JdkClasses::Jar(path) => add_jar(classes, &path),
    }
}

/// Adds the classes of the jar at `path`.
pub fn add_jar(classes: &mut ClassSet, path: &Path) -> Result<(), String> {
    let jar = Jar::open(path).map_err(|e| format!("{}: {e:?}", path.display()))?;
    for name in jar.entries().iter().filter(|name| name.ends_with(".class")) {
        let Ok(Some(bytes)) = jar.read(name) else {
            continue;
        };
        let mut nested = |internal: &str| jar.read(&format!("{internal}.class")).ok().flatten();
        if let Ok(Some(stub)) = binary_stub(&bytes, &mut nested) {
            classes.add_stub(&stub);
        }
    }
    Ok(())
}
