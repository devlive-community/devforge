use super::{java_type, method_types, render};

/// A class `demo/A` from `A.java` with `public static int m(int)` returning its argument + 1,
/// catching `java/lang/Exception` around it, with a line number.
fn class_file() -> Vec<u8> {
    let utf8 = |text: &str| {
        let mut bytes = vec![1];
        bytes.extend(u16::try_from(text.len()).expect("short").to_be_bytes());
        bytes.extend(text.as_bytes());
        bytes
    };
    let mut bytes = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 65, 0, 14];
    bytes.extend([7, 0, 2]); // 1: class demo/A
    bytes.extend(utf8("demo/A")); // 2
    bytes.extend([7, 0, 4]); // 3: class Object
    bytes.extend(utf8("java/lang/Object")); // 4
    bytes.extend(utf8("m")); // 5
    bytes.extend(utf8("(I)I")); // 6
    bytes.extend(utf8("Code")); // 7
    bytes.extend([7, 0, 9]); // 8: class Exception
    bytes.extend(utf8("java/lang/Exception")); // 9
    bytes.extend(utf8("LineNumberTable")); // 10
    bytes.extend(utf8("SourceFile")); // 11
    bytes.extend(utf8("A.java")); // 12
    bytes.extend([8, 0, 12]); // 13: String "A.java"
    bytes.extend([0, 0x21, 0, 1, 0, 3, 0, 0, 0, 0]); // public class, no interfaces or fields
    bytes.extend([0, 1, 0, 9, 0, 5, 0, 6, 0, 1, 0, 7]); // public static m(I)I with Code
    let code = [0x1a, 0x04, 0x60, 0x12, 0x0d, 0x57, 0xac]; // iload_0 iconst_1 iadd ldc #13 pop ireturn
    let mut body = vec![0, 2, 0, 1];
    body.extend(u32::try_from(code.len()).expect("short").to_be_bytes());
    body.extend(code);
    body.extend([0, 1, 0, 0, 0, 3, 0, 6, 0, 8]); // handler: 0..3 at 6, catching Exception
    body.extend([0, 1, 0, 10, 0, 0, 0, 6, 0, 1, 0, 0, 0, 3]); // line 3 at pc 0
    bytes.extend(u32::try_from(body.len()).expect("short").to_be_bytes());
    bytes.extend(body);
    bytes.extend([0, 1, 0, 11, 0, 0, 0, 2, 0, 12]); // SourceFile A.java
    bytes
}

#[test]
fn a_class_shows_its_declarations_and_instructions() {
    let text = render(&class_file()).expect("render");
    for expected in [
        "// Compiled from \"A.java\"",
        "// class file version 65.0",
        "public class demo.A extends java.lang.Object",
        "  public static int m(int);",
        "    descriptor: (I)I",
        "    flags: (0x0009) ACC_PUBLIC, ACC_STATIC",
        "      stack=2, locals=1",
        "         0: iload_0",
        "         2: iadd",
        "         3: ldc           #13",
        "// String A.java",
        "         6: ireturn",
        "      Exception table:",
        "            0     3      6   Class java/lang/Exception",
        "        line 3: 0",
    ] {
        assert!(text.contains(expected), "missing {expected:?} in\n{text}");
    }
    assert!(text.trim_end().ends_with('}'));
    assert_eq!(
        render(b"nope").expect_err("bad").code(),
        "classfile.malformed"
    );
}

#[test]
fn descriptors_read_as_java_types() {
    assert_eq!(java_type("[[Ljava/lang/String;"), "java.lang.String[][]");
    assert_eq!(java_type("J"), "long");
    assert_eq!(
        method_types("(I[BLjava/util/Map$Entry;)V"),
        (
            vec![
                "int".to_string(),
                "byte[]".to_string(),
                "java.util.Map$Entry".to_string()
            ],
            "void".to_string()
        )
    );
}
