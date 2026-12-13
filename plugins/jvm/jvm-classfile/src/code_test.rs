use super::{Handler, Instruction, Operand, disassemble, mnemonic, read_code};

fn at(offset: u32, opcode: u8, operand: Operand) -> Instruction {
    Instruction {
        offset,
        opcode,
        operand,
    }
}

#[test]
fn instructions_are_read_with_their_operands() {
    let code = [
        0x2a, // 0: aload_0
        0xb7, 0x00, 0x01, // 1: invokespecial #1
        0x10, 0xff, // 4: bipush -1
        0x11, 0x01, 0x00, // 6: sipush 256
        0x84, 0x01, 0xfe, // 9: iinc 1 -2
        0xc4, 0x15, 0x01, 0x00, // 12: wide iload 256
        0xc4, 0x84, 0x00, 0x02, 0x01, 0x00, // 16: wide iinc 2 256
        0xbc, 0x0a, // 22: newarray int
        0xb9, 0x00, 0x02, 0x02, 0x00, // 24: invokeinterface #2, 2
        0xc5, 0x00, 0x03, 0x02, // 29: multianewarray #3, 2
        0x99, 0xff, 0xdf, // 33: ifeq 0
        0xb1, // 36: return
    ];
    assert_eq!(
        disassemble(&code).expect("code"),
        [
            at(0, 0x2a, Operand::None),
            at(1, 0xb7, Operand::Constant(1)),
            at(4, 0x10, Operand::Int(-1)),
            at(6, 0x11, Operand::Int(256)),
            at(9, 0x84, Operand::Increment(1, -2)),
            at(12, 0x15, Operand::Local(256)),
            at(16, 0x84, Operand::Increment(2, 256)),
            at(22, 0xbc, Operand::ArrayType("int")),
            at(24, 0xb9, Operand::Interface(2, 2)),
            at(29, 0xc5, Operand::Dimensions(3, 2)),
            at(33, 0x99, Operand::Branch(0)),
            at(36, 0xb1, Operand::None),
        ]
    );
    assert_eq!(mnemonic(0xb7), "invokespecial");
    assert_eq!(mnemonic(0xfe), "???");
}

#[test]
fn switches_are_read_past_their_padding() {
    let mut code = vec![0x03, 0xaa, 0, 0]; // 0: iconst_0, 1: tableswitch, padded to 4
    for value in [30i32, 1, 2, 20, 25] {
        code.extend(value.to_be_bytes());
    }
    // 24: lookupswitch, padded to 28.
    code.extend([0xab, 0, 0, 0]);
    for value in [12i32, 1, -5, 6] {
        code.extend(value.to_be_bytes());
    }
    code.push(0xb1); // 44: return
    let read = disassemble(&code).expect("code");
    assert_eq!(
        read[1],
        at(
            1,
            0xaa,
            Operand::TableSwitch {
                default: 31,
                low: 1,
                targets: vec![21, 26],
            }
        )
    );
    assert_eq!(
        read[2],
        at(
            24,
            0xab,
            Operand::LookupSwitch {
                default: 36,
                pairs: vec![(-5, 30)],
            }
        )
    );
    assert_eq!(read[3], at(44, 0xb1, Operand::None));
}

#[test]
fn bad_code_is_malformed_not_a_panic() {
    for code in [
        &[0xfe][..],
        &[0x11, 0x00],
        &[0xc4, 0x60],
        &[0xaa, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 1],
    ] {
        assert_eq!(
            disassemble(code).expect_err("bad").code(),
            "classfile.malformed"
        );
    }
}

/// A class `A` with a method `m` whose code is `code` and which catches `java/lang/Exception`.
fn class_with(code: &[u8]) -> Vec<u8> {
    let utf8 = |text: &str| {
        let mut bytes = vec![1];
        bytes.extend(u16::try_from(text.len()).expect("short").to_be_bytes());
        bytes.extend(text.as_bytes());
        bytes
    };
    let mut bytes = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 52, 0, 11];
    bytes.extend([7, 0, 2]); // 1: class A
    bytes.extend(utf8("A")); // 2
    bytes.extend([7, 0, 4]); // 3: class Object
    bytes.extend(utf8("java/lang/Object")); // 4
    bytes.extend(utf8("m")); // 5
    bytes.extend(utf8("()V")); // 6
    bytes.extend(utf8("Code")); // 7
    bytes.extend([7, 0, 9]); // 8: class Exception
    bytes.extend(utf8("java/lang/Exception")); // 9
    bytes.extend(utf8("LineNumberTable")); // 10
    bytes.extend([0, 0x21, 0, 1, 0, 3, 0, 0]); // access, this, super, no interfaces
    bytes.extend([0, 0]); // no fields
    bytes.extend([0, 1, 0, 1, 0, 5, 0, 6, 0, 1, 0, 7]); // one method m()V with one attribute
    let mut body = vec![0, 1, 0, 1];
    body.extend(u32::try_from(code.len()).expect("short").to_be_bytes());
    body.extend(code);
    body.extend([0, 1, 0, 0, 0, 1, 0, 1, 0, 8]); // one handler
    body.extend([0, 1, 0, 10, 0, 0, 0, 6, 0, 1, 0, 0, 0, 7]); // LineNumberTable: pc 0 line 7
    bytes.extend(u32::try_from(body.len()).expect("short").to_be_bytes());
    bytes.extend(body);
    bytes.extend([0, 0]); // no class attributes
    bytes
}

#[test]
fn a_class_files_methods_give_their_code() {
    let read = read_code(&class_with(&[0xb1])).expect("class");
    assert_eq!(read.methods.len(), 1);
    let code = read.methods[0].as_ref().expect("code");
    assert_eq!((code.max_stack, code.max_locals), (1, 1));
    assert_eq!(code.instructions, [at(0, 0xb1, Operand::None)]);
    assert_eq!(
        code.handlers,
        [Handler {
            start: 0,
            end: 1,
            handler: 1,
            catch: Some("java/lang/Exception".into()),
        }]
    );
    assert_eq!(code.lines, [(0, 7)]);
    assert_eq!(read.pool.class_name(1).expect("name"), "A");
    assert_eq!(
        read_code(b"nope").expect_err("bad").code(),
        "classfile.malformed"
    );
}
