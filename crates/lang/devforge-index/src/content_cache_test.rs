use super::{CACHE, ContentCache, hash};
use crate::file_index::Entries;

fn entries(n: u32) -> Entries {
    Entries::from([
        (format!("key{n}").into_bytes(), n.to_le_bytes().to_vec()),
        (b"common".to_vec(), Vec::new()),
    ])
}

#[test]
fn contents_are_found_by_hash_before_and_after_flushing() {
    let dir = tempfile::tempdir().expect("temp");
    let path = dir.path().join(CACHE);
    let mut cache = ContentCache::open(&path, 1 << 20).expect("opens");
    assert!(cache.is_empty());
    cache.put(hash(b"one"), &entries(1));
    assert_eq!(cache.get(&hash(b"one")).expect("reads"), Some(entries(1)));
    assert_eq!(cache.get(&hash(b"two")).expect("reads"), None);
    cache.flush().expect("flushes");
    cache.put(hash(b"two"), &entries(2));
    cache.flush().expect("flushes");
    assert_eq!(cache.len(), 2);

    let again = ContentCache::open(&path, 1 << 20).expect("opens");
    assert_eq!(again.len(), 2);
    assert_eq!(again.get(&hash(b"one")).expect("reads"), Some(entries(1)));
    assert_eq!(again.get(&hash(b"two")).expect("reads"), Some(entries(2)));
}

#[test]
fn a_record_cut_short_is_dropped_and_a_foreign_file_started_over() {
    let dir = tempfile::tempdir().expect("temp");
    let path = dir.path().join(CACHE);
    let mut cache = ContentCache::open(&path, 1 << 20).expect("opens");
    cache.put(hash(b"one"), &entries(1));
    cache.flush().expect("flushes");
    cache.put(hash(b"two"), &entries(2));
    cache.flush().expect("flushes");
    let bytes = std::fs::read(&path).expect("read");
    std::fs::write(&path, &bytes[..bytes.len() - 3]).expect("cut");

    let mut cut = ContentCache::open(&path, 1 << 20).expect("opens");
    assert_eq!(cut.len(), 1, "the whole record stays");
    assert_eq!(cut.get(&hash(b"one")).expect("reads"), Some(entries(1)));
    // What is written next follows the last whole record.
    cut.put(hash(b"three"), &entries(3));
    cut.flush().expect("flushes");
    let reopened = ContentCache::open(&path, 1 << 20).expect("opens");
    assert_eq!(reopened.len(), 2);
    assert_eq!(
        reopened.get(&hash(b"three")).expect("reads"),
        Some(entries(3))
    );

    std::fs::write(&path, b"something else").expect("write");
    let fresh = ContentCache::open(&path, 1 << 20).expect("opens");
    assert!(fresh.is_empty());
}

#[test]
fn past_its_limit_the_cache_keeps_its_newest_records() {
    let dir = tempfile::tempdir().expect("temp");
    let path = dir.path().join(CACHE);
    let mut cache = ContentCache::open(&path, 2000).expect("opens");
    for n in 0..100u32 {
        cache.put(hash(&n.to_le_bytes()), &entries(n));
        cache.flush().expect("flushes");
    }
    let size = std::fs::metadata(&path).expect("size").len();
    assert!(size <= 2000, "{size}");
    assert!(
        cache
            .get(&hash(&0u32.to_le_bytes()))
            .expect("reads")
            .is_none()
    );
    assert_eq!(
        cache.get(&hash(&99u32.to_le_bytes())).expect("reads"),
        Some(entries(99))
    );
    let again = ContentCache::open(&path, 2000).expect("opens");
    assert_eq!(again.len(), cache.len());
}
