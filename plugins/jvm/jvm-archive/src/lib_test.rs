use std::collections::HashMap;
use std::io::{Cursor, Write};

use super::*;
use crate::jimage::hash;

fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    for (name, bytes) in entries {
        if let Some(dir) = name.strip_suffix('/') {
            writer.add_directory(dir, options).expect("directory");
        } else {
            writer.start_file(*name, options).expect("file");
            writer.write_all(bytes).expect("write");
        }
    }
    writer.finish().expect("finish").into_inner()
}

const MULTI_RELEASE: &[u8] = b"Manifest-Version: 1.0\r\nMulti-Release: true\r\n\r\n";

#[test]
fn a_multi_release_jar_serves_each_release_its_classes() {
    let jar = Jar::from_bytes(zip_of(&[
        ("META-INF/MANIFEST.MF", MULTI_RELEASE),
        ("a/", b""),
        ("a/A.class", b"base A"),
        ("a/B.class", b"base B"),
        ("META-INF/versions/9/a/A.class", b"9 A"),
        ("META-INF/versions/11/a/A.class", b"11 A"),
        ("META-INF/versions/11/a/C.class", b"11 C"),
        ("META-INF/versions/8/a/B.class", b"too old"),
        ("META-INF/versions/x/a/B.class", b"not a version"),
    ]))
    .expect("reads");
    assert!(jar.is_multi_release());
    assert!(!jar.entries().contains(&"a/".to_string()), "no directories");
    let view = |release| {
        jar.view(release)
            .into_iter()
            .filter(|(path, _)| path.starts_with("a/"))
            .collect::<Vec<_>>()
    };
    let pair = |path: &str, entry: &str| (path.to_string(), entry.to_string());
    assert_eq!(
        view(None),
        [
            pair("a/A.class", "a/A.class"),
            pair("a/B.class", "a/B.class")
        ]
    );
    assert_eq!(view(Some(8)), view(None));
    assert_eq!(
        view(Some(10)),
        [
            pair("a/A.class", "META-INF/versions/9/a/A.class"),
            pair("a/B.class", "a/B.class")
        ]
    );
    assert_eq!(
        view(Some(21)),
        [
            pair("a/A.class", "META-INF/versions/11/a/A.class"),
            pair("a/B.class", "a/B.class"),
            pair("a/C.class", "META-INF/versions/11/a/C.class")
        ]
    );
    assert_eq!(
        jar.read("META-INF/versions/11/a/A.class").expect("reads"),
        Some(b"11 A".to_vec())
    );
    assert_eq!(jar.read("a/Missing.class").expect("reads"), None);
    assert_eq!(jar.read("a/").expect("reads"), None, "a directory");
}

#[test]
fn only_the_main_manifest_section_makes_a_jar_multi_release() {
    let plain = Jar::from_bytes(zip_of(&[
        (
            "META-INF/MANIFEST.MF",
            b"Manifest-Version: 1.0\n\nName: a/A.class\nMulti-Release: true\n",
        ),
        ("a/A.class", b"base"),
        ("META-INF/versions/11/a/A.class", b"11"),
    ]))
    .expect("reads");
    assert!(!plain.is_multi_release());
    assert_eq!(
        plain.view(Some(21)).get("a/A.class").map(String::as_str),
        Some("a/A.class")
    );
    let no_manifest = Jar::from_bytes(zip_of(&[("a/A.class", b"base")])).expect("reads");
    assert!(!no_manifest.is_multi_release());
    let error = Jar::from_bytes(b"not a zip".to_vec()).expect_err("not a zip");
    assert_eq!(error.code(), "jvm.archive.malformed");
}

#[test]
fn a_jmod_reads_behind_its_header_from_bytes_and_from_a_file() {
    let mut bytes = b"JM\x01\x00".to_vec();
    bytes.extend(zip_of(&[
        ("classes/module-info.class", b"module"),
        ("classes/p/A.class", b"A"),
        ("lib/libx.dylib", b"native"),
        ("legal/LICENSE", b"text"),
    ]));
    let check = |jmod: &Jmod| {
        let classes: Vec<&str> = jmod.classes().collect();
        assert_eq!(classes, ["module-info.class", "p/A.class"]);
        assert_eq!(
            jmod.read("classes/p/A.class").expect("reads"),
            Some(b"A".to_vec())
        );
        assert_eq!(jmod.entries().len(), 4);
    };
    check(&Jmod::from_bytes(&bytes).expect("reads"));
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("m.jmod");
    std::fs::write(&path, &bytes).expect("write");
    check(&Jmod::open(&path).expect("reads"));

    let error = Jmod::from_bytes(&bytes[4..]).expect_err("no header");
    assert_eq!(error.code(), "jvm.archive.malformed");
    let error = Jmod::open(&dir.path().join("missing.jmod")).expect_err("missing");
    assert_eq!(error.code(), "jvm.archive.not-found");
}

/// A resource of a test image: its module, parent, base and extension, and its bytes.
struct Resource {
    name: [&'static str; 4],
    bytes: Vec<u8>,
    /// Stored compressed by the decompressor named.
    compression: Option<&'static str>,
}

fn resource(name: [&'static str; 4], bytes: &[u8]) -> Resource {
    Resource {
        name,
        bytes: bytes.to_vec(),
        compression: None,
    }
}

fn full_name(name: &[&str; 4]) -> String {
    let [module, parent, base, extension] = name;
    let mut full = String::new();
    if !module.is_empty() {
        full.push_str(&format!("/{module}/"));
    }
    if !parent.is_empty() {
        full.push_str(&format!("{parent}/"));
    }
    full.push_str(base);
    if !extension.is_empty() {
        full.push_str(&format!(".{extension}"));
    }
    full
}

/// A jimage of `resources`, as jlink writes one.
fn image_of(resources: &[Resource], big_endian: bool) -> Vec<u8> {
    let u4 = |v: u32| {
        if big_endian {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        }
    };
    let u8_ = |v: u64| {
        if big_endian {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        }
    };
    let mut strings = vec![0u8];
    let mut offsets: HashMap<String, u32> = HashMap::new();
    let mut string = |text: &str| -> u64 {
        if text.is_empty() {
            return 0;
        }
        let at = *offsets.entry(text.to_string()).or_insert_with(|| {
            let at = strings.len() as u32;
            strings.extend(text.as_bytes());
            strings.push(0);
            at
        });
        u64::from(at)
    };
    let mut content = Vec::new();
    let mut locations = Vec::new();
    let mut location_at = Vec::new();
    for resource in resources {
        let [module, parent, base, extension] = resource.name;
        let (stored, compressed) = match resource.compression {
            None => (resource.bytes.clone(), 0),
            Some(name) => {
                let payload = if name == "zip" {
                    let mut encoder =
                        flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
                    encoder.write_all(&resource.bytes).expect("compress");
                    encoder.finish().expect("compress")
                } else {
                    resource.bytes.clone()
                };
                let mut stored = u4(0xCAFE_FAFA).to_vec();
                stored.extend(u8_(payload.len() as u64));
                stored.extend(u8_(resource.bytes.len() as u64));
                stored.extend(u4(string(name) as u32));
                stored.extend(u4(0));
                stored.push(1);
                stored.extend(payload);
                let len = stored.len() as u64;
                (stored, len)
            }
        };
        let attributes = [
            (1, string(module)),
            (2, string(parent)),
            (3, string(base)),
            (4, string(extension)),
            (5, content.len() as u64),
            (6, compressed),
            (7, resource.bytes.len() as u64),
        ];
        content.extend(stored);
        location_at.push(locations.len() as u32);
        for (kind, value) in attributes {
            if value == 0 {
                continue;
            }
            let len = (8 - value.leading_zeros() as usize / 8).max(1);
            locations.push((kind << 3) | (len as u8 - 1));
            locations.extend(&value.to_be_bytes()[8 - len..]);
        }
        locations.push(0);
    }
    // The perfect hash: crowded buckets get a seed, lone names a slot of their own.
    let count = resources.len() as u32;
    let names: Vec<String> = resources.iter().map(|r| full_name(&r.name)).collect();
    let mut buckets: Vec<Vec<usize>> = vec![Vec::new(); count as usize];
    for (i, name) in names.iter().enumerate() {
        buckets[(hash(name, 0x0100_0193) % count) as usize].push(i);
    }
    let mut redirect = vec![0i32; count as usize];
    let mut slots: Vec<Option<usize>> = vec![None; count as usize];
    let mut order: Vec<usize> = (0..buckets.len()).collect();
    order.sort_by_key(|b| std::cmp::Reverse(buckets[*b].len()));
    for bucket in order {
        let members = &buckets[bucket];
        match members.len() {
            0 => {}
            1 => {
                let free = slots.iter().position(Option::is_none).expect("a free slot");
                slots[free] = Some(members[0]);
                redirect[bucket] = -1 - free as i32;
            }
            _ => {
                let seed = (1..)
                    .find(|seed| {
                        let wanted: Vec<usize> = members
                            .iter()
                            .map(|m| (hash(&names[*m], *seed) % count) as usize)
                            .collect();
                        let distinct: std::collections::HashSet<_> = wanted.iter().collect();
                        distinct.len() == wanted.len() && wanted.iter().all(|s| slots[*s].is_none())
                    })
                    .expect("a seed");
                for m in members {
                    slots[(hash(&names[*m], seed) % count) as usize] = Some(*m);
                }
                redirect[bucket] = seed as i32;
            }
        }
    }
    let mut image = Vec::new();
    for field in [
        0xCAFE_DADA,
        1 << 16,
        0,
        count,
        count,
        locations.len() as u32,
        strings.len() as u32,
    ] {
        image.extend(u4(field));
    }
    for r in &redirect {
        image.extend(u4(r.cast_unsigned()));
    }
    for slot in &slots {
        image.extend(u4(location_at[slot.expect("filled")]));
    }
    image.extend(locations);
    image.extend(strings);
    image.extend(content);
    image
}

fn sample_resources() -> Vec<Resource> {
    let mut resources = vec![
        resource(["java.base", "java/lang", "Object", "class"], b"object"),
        resource(["java.base", "java/lang", "String", "class"], b"string"),
        resource(["java.base", "", "module-info", "class"], b"module"),
        resource(["java.sql", "java/sql", "Driver", "class"], b"driver"),
        resource(["java.base", "jdk/internal", "LICENSE", ""], b"text"),
        resource(["packages", "java.lang", "java.base", ""], b""),
        Resource {
            name: ["java.base", "java/util", "List", "class"],
            bytes: b"list list list list list list list".to_vec(),
            compression: Some("zip"),
        },
    ];
    for i in 0..40 {
        let base: &'static str = Box::leak(format!("C{i}").into_boxed_str());
        resources.push(resource(["java.base", "p", base, "class"], base.as_bytes()));
    }
    resources
}

#[test]
fn a_runtime_image_finds_and_reads_its_resources_in_either_byte_order() {
    for big_endian in [false, true] {
        let resources = sample_resources();
        let image = JImage::from_bytes(image_of(&resources, big_endian)).expect("reads");
        assert_eq!(image.len(), resources.len());
        for resource in &resources {
            let name = full_name(&resource.name);
            assert_eq!(
                image.read(&name).expect("reads").as_deref(),
                Some(resource.bytes.as_slice()),
                "{name}"
            );
        }
        assert_eq!(
            image
                .read_class("java.base", "java/lang/Object")
                .expect("reads"),
            Some(b"object".to_vec())
        );
        assert_eq!(
            image
                .find("/java.base/java/lang/Nope.class")
                .expect("finds"),
            None
        );
        assert_eq!(
            image.find("/java.base/java/lang/Object").expect("finds"),
            None
        );
        let location = image
            .find("/java.base/java/util/List.class")
            .expect("finds")
            .expect("found");
        assert_eq!(location.size(), 34);
        let mut names = image.names().expect("names");
        names.sort();
        assert!(names.contains(&"/java.base/jdk/internal/LICENSE".to_string()));
        assert!(names.contains(&"/java.base/module-info.class".to_string()));
        let modules: Vec<String> = image.modules().expect("modules").into_iter().collect();
        assert_eq!(
            modules,
            ["java.base", "java.sql"],
            "packages is not a module"
        );
    }
}

#[test]
fn a_runtime_image_reads_from_a_file() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("modules");
    let resources = sample_resources();
    std::fs::write(&path, image_of(&resources, false)).expect("write");
    let image = std::sync::Arc::new(JImage::open(&path).expect("opens"));
    let threads: Vec<_> = (0..4)
        .map(|_| {
            let image = image.clone();
            std::thread::spawn(move || {
                image
                    .read("/java.base/java/util/List.class")
                    .expect("reads")
                    .map(|b| b.len())
            })
        })
        .collect();
    for thread in threads {
        assert_eq!(thread.join().expect("joins"), Some(34));
    }
    let error = JImage::open(&dir.path().join("none")).expect_err("missing");
    assert_eq!(error.code(), "jvm.archive.not-found");
}

#[test]
fn a_compression_it_does_not_know_is_said() {
    let resources = vec![Resource {
        name: ["java.base", "p", "A", "class"],
        bytes: b"shared strings".to_vec(),
        compression: Some("compact-cp"),
    }];
    let image = JImage::from_bytes(image_of(&resources, false)).expect("reads");
    let error = image.read("/java.base/p/A.class").expect_err("unknown");
    assert_eq!(error.code(), "jvm.archive.compression-unsupported");
    assert!(error.to_string().contains("compact-cp"), "{error}");
}

#[test]
fn a_broken_image_gives_errors_not_panics() {
    let bytes = image_of(&sample_resources(), false);
    let names: Vec<String> = sample_resources()
        .iter()
        .map(|r| full_name(&r.name))
        .collect();
    for len in (0..bytes.len()).step_by(7) {
        let Ok(image) = JImage::from_bytes(bytes[..len].to_vec()) else {
            continue;
        };
        let _ = image.names();
        for name in &names {
            let _ = image.read(name);
        }
    }
    let mut seed: u32 = 7;
    for at in 0..bytes.len() {
        let mut changed = bytes.clone();
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        changed[at] ^= (seed >> 24) as u8 | 1;
        if let Ok(image) = JImage::from_bytes(changed) {
            let _ = image.names();
            let _ = image.modules();
            for name in names.iter().take(8) {
                let _ = image.read(name);
            }
        }
    }
    let error = JImage::from_bytes(b"\xde\xad\xbe\xef".repeat(8)).expect_err("magic");
    assert_eq!(error.code(), "jvm.archive.malformed");
}

#[test]
fn ct_sym_reads_releases_in_both_layouts() {
    let current = CtSym::from_bytes(zip_of(&[
        ("8/java.base/java/lang/Object.sig", b"8 object"),
        ("9ABC/java.base/java/lang/Object.sig", b"later object"),
        ("89ABC/java.sql/java/sql/Driver.sig", b"driver"),
        ("9ABC/java.base/module-info.sig", b"module"),
        ("9ABC/java.base/java/lang/", b""),
        ("META-INF/MANIFEST.MF", b"Manifest-Version: 1.0\n"),
        ("system-modules", b"java.base"),
    ]))
    .expect("reads");
    assert_eq!(
        current.releases().into_iter().collect::<Vec<_>>(),
        [8, 9, 10, 11, 12]
    );
    let classes = |ct: &CtSym, release| {
        let mut found: Vec<(Option<String>, String, String)> = ct
            .classes(release)
            .map(|e| (e.module.clone(), e.class.clone(), e.entry.clone()))
            .collect();
        found.sort();
        found
    };
    let base = Some("java.base".to_string());
    assert_eq!(
        classes(&current, 8),
        [
            (
                base.clone(),
                "java/lang/Object".to_string(),
                "8/java.base/java/lang/Object.sig".to_string()
            ),
            (
                Some("java.sql".to_string()),
                "java/sql/Driver".to_string(),
                "89ABC/java.sql/java/sql/Driver.sig".to_string()
            )
        ]
    );
    assert_eq!(
        classes(&current, 11)[0].2,
        "9ABC/java.base/java/lang/Object.sig"
    );
    assert!(classes(&current, 13).is_empty());
    let modules: Vec<&str> = current.modules(10).map(|e| e.entry.as_str()).collect();
    assert_eq!(modules, ["9ABC/java.base/module-info.sig"]);
    assert_eq!(current.modules(8).count(), 0);
    assert_eq!(
        current
            .read("9ABC/java.base/java/lang/Object.sig")
            .expect("reads"),
        Some(b"later object".to_vec())
    );

    let older = CtSym::from_bytes(zip_of(&[
        ("A789/java/lang/Object.sig", b"object"),
        ("9A/jdk/Exported.sig", b"jdk package"),
        ("9-modules/java.base/module-info.sig", b"module"),
        ("9-modules/java.base/stray.sig", b"not a module"),
    ]))
    .expect("reads");
    assert_eq!(
        older.releases().into_iter().collect::<Vec<_>>(),
        [7, 8, 9, 10]
    );
    assert_eq!(
        classes(&older, 9),
        [
            (
                None,
                "java/lang/Object".to_string(),
                "A789/java/lang/Object.sig".to_string()
            ),
            (
                None,
                "jdk/Exported".to_string(),
                "9A/jdk/Exported.sig".to_string()
            )
        ]
    );
    let modules: Vec<(Option<String>, &str)> = older
        .modules(9)
        .map(|e| (e.module.clone(), e.class.as_str()))
        .collect();
    assert_eq!(modules, [(base, "module-info")]);
}
