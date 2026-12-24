use super::*;

fn names(places: &[Place]) -> Vec<(&str, Option<&str>, usize, usize)> {
    places
        .iter()
        .map(|p| (p.class.as_str(), p.function.as_deref(), p.line, p.last))
        .collect()
}

#[test]
fn main_functions_are_found_where_the_jvm_has_them() {
    let source = Source::read(
        "tool-box",
        r#"package com.example.app // fun main() {}

/* fun main() { /* nested */ } */
val text = """ fun main() { """
val c = '{'

class Plain(val f: () -> Unit = { }) {
    fun main() {}
}

object Tool {
    @JvmStatic
    fun main(args: Array<String>) {
        val kind = String::class
        fun main() {}
    }
}

class Holder {
    companion object {
        @JvmStatic fun main(args: Array<String>) = run { }
    }
}

fun String.main() {}

suspend fun main() = coroutineScope {
    launch { }
}
"#,
    );
    assert_eq!(source.package.as_deref(), Some("com.example.app"));
    assert_eq!(
        names(&source.mains),
        [
            ("Tool", Some("main"), 12, 15),
            ("Holder", Some("main"), 20, 20),
            ("Tool_boxKt", Some("main"), 26, 28),
        ]
    );
    assert!(source.declares("com.example.app.Tool_boxKt"));
    assert!(source.declares("com.example.app.Holder"));
    assert!(!source.declares("Holder"));
    assert_eq!(source.test_at(3), None);
}

#[test]
fn a_file_may_name_the_class_of_its_functions() {
    let source = Source::read("a", "@file:JvmName(\"Start\")\n\nfun main() {}\n");
    assert_eq!(names(&source.mains), [("Start", Some("main"), 2, 2)]);
}

#[test]
fn tests_are_found_with_the_classes_around_them() {
    let source = Source::read(
        "CartTest",
        r#"package shop

import org.junit.jupiter.api.Test

data class Row(val a: Int)

fun interface Check {
    fun ok(): Boolean
}

class CartTest {
    @Test
    @DisplayName("sums {")
    fun `adds two items`() {
        val o = object : Check { override fun ok() = true }
    }

    fun helper() {}

    @Nested
    inner class Empty {
        @org.junit.jupiter.api.Test
        fun isFree() = runTest {
        }
    }
}
"#,
    );
    assert_eq!(
        names(&source.tests),
        [
            ("CartTest", Some("adds two items"), 13, 15),
            ("CartTest$Empty", Some("isFree"), 22, 23),
        ]
    );
    assert_eq!(source.tests[0].first, 11, "with its annotations");
    let classes: Vec<_> = source.classes.iter().map(|c| c.class.as_str()).collect();
    assert_eq!(classes, ["Row", "Check", "CartTest", "CartTest$Empty"]);
    let at = |line| {
        let place = source.test_at(line).expect("place");
        (place.class.as_str(), place.function.as_deref())
    };
    assert_eq!(at(14), ("CartTest", Some("adds two items")));
    assert_eq!(at(17), ("CartTest", None));
    assert_eq!(at(20), ("CartTest$Empty", None));
    assert_eq!(at(0), ("CartTest", None));
}

#[test]
fn unfinished_sources_are_read_to_their_end() {
    for text in [
        "fun",
        "class",
        "/* a",
        "\"\"\"",
        "`",
        "@",
        "fun <T",
        "}}}",
        "'\\",
        "fun main(",
    ] {
        Source::read("a", text);
    }
}
