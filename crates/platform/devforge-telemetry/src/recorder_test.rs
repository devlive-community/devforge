use super::{BUCKETS_MS, Recorder, valid_name};

#[test]
fn records_only_while_on_and_only_plain_names() {
    let recorder = Recorder::default();
    recorder.count("command.platform.settings.open");
    assert!(recorder.take().is_none(), "off records nothing");

    recorder.set_enabled(true);
    recorder.count("command.platform.settings.open");
    recorder.count("command.platform.settings.open");
    recorder.count("/Users/someone/secret.txt");
    recorder.count("Command.Upper");
    recorder.time("startup.core", 7);
    recorder.time("startup.core", 600);
    recorder.time("startup.core", 60_000);
    let (counters, histograms) = recorder.take().expect("recorded");
    assert_eq!(counters.len(), 1);
    assert_eq!(counters["command.platform.settings.open"], 2);
    let buckets = &histograms["startup.core"];
    assert_eq!(buckets.len(), BUCKETS_MS.len() + 1);
    assert_eq!((buckets[0], buckets[5], buckets[9]), (1, 1, 1));
    assert!(recorder.take().is_none(), "taking forgets");

    recorder.count("feature.x");
    recorder.set_enabled(false);
    recorder.set_enabled(true);
    assert!(recorder.take().is_none(), "turning it off forgets");
}

#[test]
fn names_are_lowercase_words() {
    assert!(valid_name("editor.format-document_2"));
    assert!(!valid_name(""));
    assert!(!valid_name(".hidden"));
    assert!(!valid_name("has space"));
    assert!(!valid_name(&"a".repeat(97)));
}
