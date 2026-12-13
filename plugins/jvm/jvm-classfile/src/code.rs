//! The code of a class file's methods (JVMS 4.7.3, chapter 6): their instructions with their
//! operands, exception handlers, line numbers and local variables, for showing bytecode.
//! Read on its own ([`read_code`]), so reading what a class declares stays quick.

use devforge_base::Result;

use crate::constant::ConstantPool;
use crate::reader::{Reader, malformed};

const MAGIC: u32 = 0xCAFE_BABE;

/// The code of each method of a class file, with the constant pool its operands refer to.
#[derive(Debug, Clone, PartialEq)]
pub struct ClassCode {
    pub pool: ConstantPool,
    /// One per method, in the order of the class file's methods; `None` for one without code
    /// (abstract or native).
    pub methods: Vec<Option<Code>>,
}

/// A method's `Code` attribute.
#[derive(Debug, Clone, PartialEq)]
pub struct Code {
    pub max_stack: u16,
    pub max_locals: u16,
    pub instructions: Vec<Instruction>,
    pub handlers: Vec<Handler>,
    /// `(pc, line)`, as the class file lists them.
    pub lines: Vec<(u16, u16)>,
    pub locals: Vec<LocalVariable>,
}

/// One instruction: where it starts in the method's code, its opcode and operand.
#[derive(Debug, Clone, PartialEq)]
pub struct Instruction {
    pub offset: u32,
    pub opcode: u8,
    pub operand: Operand,
}

impl Instruction {
    /// The opcode's mnemonic (`invokevirtual`); with `wide` before it, the widened one's.
    pub fn mnemonic(&self) -> &'static str {
        mnemonic(self.opcode)
    }
}

/// What follows an opcode.
#[derive(Debug, Clone, PartialEq)]
pub enum Operand {
    None,
    /// `bipush` and `sipush`.
    Int(i32),
    /// A local variable's index (loads, stores, `ret`), widened or not.
    Local(u16),
    /// `iinc`: a local variable and the amount it changes by.
    Increment(u16, i16),
    /// A constant pool index (`ldc`, fields, methods, classes).
    Constant(u16),
    /// `invokeinterface`: the method and its argument count.
    Interface(u16, u8),
    /// `multianewarray`: the class and its dimensions.
    Dimensions(u16, u8),
    /// `newarray`: the element type (`int`).
    ArrayType(&'static str),
    /// A branch's target, as an offset in the method's code.
    Branch(i64),
    TableSwitch {
        default: i64,
        low: i32,
        targets: Vec<i64>,
    },
    LookupSwitch {
        default: i64,
        pairs: Vec<(i32, i64)>,
    },
}

/// An exception handler: code from `start` to `end` (exclusive) is handled at `handler`.
#[derive(Debug, Clone, PartialEq)]
pub struct Handler {
    pub start: u16,
    pub end: u16,
    pub handler: u16,
    /// The class caught; `None` for any (`finally`).
    pub catch: Option<String>,
}

/// An entry of `LocalVariableTable`.
#[derive(Debug, Clone, PartialEq)]
pub struct LocalVariable {
    pub start: u16,
    pub length: u16,
    pub name: String,
    pub descriptor: String,
    pub index: u16,
}

/// The code of the methods of the class file `bytes`; `classfile.malformed` (`reason`) when
/// they are not one.
pub fn read_code(bytes: &[u8]) -> Result<ClassCode> {
    let mut reader = Reader::new(bytes);
    if reader.u4()? != MAGIC {
        return Err(malformed("magic"));
    }
    reader.u2()?;
    reader.u2()?;
    let pool = ConstantPool::read(&mut reader)?;
    // Access, this class, super class.
    reader.take(6)?;
    let interfaces = reader.u2()?;
    reader.take(usize::from(interfaces) * 2)?;
    for _ in 0..reader.u2()? {
        reader.take(6)?;
        skip_attributes(&mut reader)?;
    }
    let count = reader.u2()?;
    let mut methods = Vec::with_capacity(usize::from(count));
    for _ in 0..count {
        reader.take(6)?;
        let mut code = None;
        for _ in 0..reader.u2()? {
            let name = pool.utf8(reader.u2()?)?;
            let len = reader.len4()?;
            let body = reader.take(len)?;
            if name == "Code" {
                code = Some(code_attribute(&mut Reader::new(body), &pool)?);
            }
        }
        methods.push(code);
    }
    Ok(ClassCode { pool, methods })
}

fn skip_attributes(reader: &mut Reader<'_>) -> Result<()> {
    for _ in 0..reader.u2()? {
        reader.u2()?;
        let len = reader.len4()?;
        reader.take(len)?;
    }
    Ok(())
}

fn code_attribute(reader: &mut Reader<'_>, pool: &ConstantPool) -> Result<Code> {
    let max_stack = reader.u2()?;
    let max_locals = reader.u2()?;
    let len = reader.len4()?;
    let instructions = disassemble(reader.take(len)?)?;
    let mut handlers = Vec::new();
    for _ in 0..reader.u2()? {
        handlers.push(Handler {
            start: reader.u2()?,
            end: reader.u2()?,
            handler: reader.u2()?,
            catch: pool.optional_class_name(reader.u2()?)?.map(str::to_string),
        });
    }
    let mut lines = Vec::new();
    let mut locals = Vec::new();
    for _ in 0..reader.u2()? {
        let name = pool.utf8(reader.u2()?)?;
        let len = reader.len4()?;
        let mut body = Reader::new(reader.take(len)?);
        match name {
            "LineNumberTable" => {
                for _ in 0..body.u2()? {
                    lines.push((body.u2()?, body.u2()?));
                }
            }
            "LocalVariableTable" => {
                for _ in 0..body.u2()? {
                    locals.push(LocalVariable {
                        start: body.u2()?,
                        length: body.u2()?,
                        name: pool.utf8(body.u2()?)?.to_string(),
                        descriptor: pool.utf8(body.u2()?)?.to_string(),
                        index: body.u2()?,
                    });
                }
            }
            _ => {}
        }
    }
    Ok(Code {
        max_stack,
        max_locals,
        instructions,
        handlers,
        lines,
        locals,
    })
}

/// The instructions of a method's `code`.
pub fn disassemble(code: &[u8]) -> Result<Vec<Instruction>> {
    let mut reader = Reader::new(code);
    let mut instructions = Vec::new();
    let mut offset = 0usize;
    while !reader.is_empty() {
        let start = offset;
        let mut opcode = reader.u1()?;
        let mut read = 1usize;
        let s1 = |r: &mut Reader<'_>| r.u1().map(|b| i32::from(b as i8));
        let s2 = |r: &mut Reader<'_>| r.u2().map(|v| i32::from(v as i16));
        let s4 = |r: &mut Reader<'_>| r.u4().map(|v| v as i32);
        let target = |delta: i32| start as i64 + i64::from(delta);
        let operand = match opcode {
            0..=15 | 26..=53 | 59..=131 | 133..=152 | 172..=177 | 190 | 191 | 194 | 195 => {
                Operand::None
            }
            16 => {
                read += 1;
                Operand::Int(s1(&mut reader)?)
            }
            17 => {
                read += 2;
                Operand::Int(s2(&mut reader)?)
            }
            18 => {
                read += 1;
                Operand::Constant(u16::from(reader.u1()?))
            }
            19 | 20 | 178..=184 | 187 | 189 | 192 | 193 => {
                read += 2;
                Operand::Constant(reader.u2()?)
            }
            21..=25 | 54..=58 | 169 => {
                read += 1;
                Operand::Local(u16::from(reader.u1()?))
            }
            132 => {
                read += 2;
                let local = u16::from(reader.u1()?);
                Operand::Increment(local, s1(&mut reader)? as i16)
            }
            153..=168 | 198 | 199 => {
                read += 2;
                Operand::Branch(target(s2(&mut reader)?))
            }
            200 | 201 => {
                read += 4;
                Operand::Branch(target(s4(&mut reader)?))
            }
            170 | 171 => {
                let pad = (4 - (start + 1) % 4) % 4;
                reader.take(pad)?;
                read += pad;
                let default = target(s4(&mut reader)?);
                read += 4;
                if opcode == 170 {
                    let low = s4(&mut reader)?;
                    let high = s4(&mut reader)?;
                    read += 8;
                    if high < low {
                        return Err(malformed("tableswitch bounds"));
                    }
                    let count = usize::try_from(i64::from(high) - i64::from(low) + 1)
                        .map_err(|_| malformed("tableswitch bounds"))?;
                    if count > code.len() {
                        return Err(malformed("tableswitch bounds"));
                    }
                    let mut targets = Vec::with_capacity(count);
                    for _ in 0..count {
                        targets.push(target(s4(&mut reader)?));
                        read += 4;
                    }
                    Operand::TableSwitch {
                        default,
                        low,
                        targets,
                    }
                } else {
                    let count = s4(&mut reader)?;
                    read += 4;
                    let count =
                        usize::try_from(count).map_err(|_| malformed("lookupswitch count"))?;
                    if count > code.len() {
                        return Err(malformed("lookupswitch count"));
                    }
                    let mut pairs = Vec::with_capacity(count);
                    for _ in 0..count {
                        let key = s4(&mut reader)?;
                        pairs.push((key, target(s4(&mut reader)?)));
                        read += 8;
                    }
                    Operand::LookupSwitch { default, pairs }
                }
            }
            185 => {
                read += 4;
                let method = reader.u2()?;
                let count = reader.u1()?;
                reader.u1()?;
                Operand::Interface(method, count)
            }
            186 => {
                read += 4;
                let site = reader.u2()?;
                reader.take(2)?;
                Operand::Constant(site)
            }
            188 => {
                read += 1;
                Operand::ArrayType(array_type(reader.u1()?)?)
            }
            196 => {
                opcode = reader.u1()?;
                read += 1;
                match opcode {
                    132 => {
                        read += 4;
                        let local = reader.u2()?;
                        Operand::Increment(local, s2(&mut reader)? as i16)
                    }
                    21..=25 | 54..=58 | 169 => {
                        read += 2;
                        Operand::Local(reader.u2()?)
                    }
                    _ => return Err(malformed("wide opcode")),
                }
            }
            197 => {
                read += 3;
                let class = reader.u2()?;
                Operand::Dimensions(class, reader.u1()?)
            }
            _ => return Err(malformed("opcode")),
        };
        instructions.push(Instruction {
            offset: u32::try_from(start).map_err(|_| malformed("code length"))?,
            opcode,
            operand,
        });
        offset += read;
    }
    Ok(instructions)
}

fn array_type(code: u8) -> Result<&'static str> {
    Ok(match code {
        4 => "boolean",
        5 => "char",
        6 => "float",
        7 => "double",
        8 => "byte",
        9 => "short",
        10 => "int",
        11 => "long",
        _ => return Err(malformed("newarray type")),
    })
}

/// The mnemonics of opcodes 0 to 201 (JVMS chapter 6).
const MNEMONICS: [&str; 202] = [
    "nop",
    "aconst_null",
    "iconst_m1",
    "iconst_0",
    "iconst_1",
    "iconst_2",
    "iconst_3",
    "iconst_4",
    "iconst_5",
    "lconst_0",
    "lconst_1",
    "fconst_0",
    "fconst_1",
    "fconst_2",
    "dconst_0",
    "dconst_1",
    "bipush",
    "sipush",
    "ldc",
    "ldc_w",
    "ldc2_w",
    "iload",
    "lload",
    "fload",
    "dload",
    "aload",
    "iload_0",
    "iload_1",
    "iload_2",
    "iload_3",
    "lload_0",
    "lload_1",
    "lload_2",
    "lload_3",
    "fload_0",
    "fload_1",
    "fload_2",
    "fload_3",
    "dload_0",
    "dload_1",
    "dload_2",
    "dload_3",
    "aload_0",
    "aload_1",
    "aload_2",
    "aload_3",
    "iaload",
    "laload",
    "faload",
    "daload",
    "aaload",
    "baload",
    "caload",
    "saload",
    "istore",
    "lstore",
    "fstore",
    "dstore",
    "astore",
    "istore_0",
    "istore_1",
    "istore_2",
    "istore_3",
    "lstore_0",
    "lstore_1",
    "lstore_2",
    "lstore_3",
    "fstore_0",
    "fstore_1",
    "fstore_2",
    "fstore_3",
    "dstore_0",
    "dstore_1",
    "dstore_2",
    "dstore_3",
    "astore_0",
    "astore_1",
    "astore_2",
    "astore_3",
    "iastore",
    "lastore",
    "fastore",
    "dastore",
    "aastore",
    "bastore",
    "castore",
    "sastore",
    "pop",
    "pop2",
    "dup",
    "dup_x1",
    "dup_x2",
    "dup2",
    "dup2_x1",
    "dup2_x2",
    "swap",
    "iadd",
    "ladd",
    "fadd",
    "dadd",
    "isub",
    "lsub",
    "fsub",
    "dsub",
    "imul",
    "lmul",
    "fmul",
    "dmul",
    "idiv",
    "ldiv",
    "fdiv",
    "ddiv",
    "irem",
    "lrem",
    "frem",
    "drem",
    "ineg",
    "lneg",
    "fneg",
    "dneg",
    "ishl",
    "lshl",
    "ishr",
    "lshr",
    "iushr",
    "lushr",
    "iand",
    "land",
    "ior",
    "lor",
    "ixor",
    "lxor",
    "iinc",
    "i2l",
    "i2f",
    "i2d",
    "l2i",
    "l2f",
    "l2d",
    "f2i",
    "f2l",
    "f2d",
    "d2i",
    "d2l",
    "d2f",
    "i2b",
    "i2c",
    "i2s",
    "lcmp",
    "fcmpl",
    "fcmpg",
    "dcmpl",
    "dcmpg",
    "ifeq",
    "ifne",
    "iflt",
    "ifge",
    "ifgt",
    "ifle",
    "if_icmpeq",
    "if_icmpne",
    "if_icmplt",
    "if_icmpge",
    "if_icmpgt",
    "if_icmple",
    "if_acmpeq",
    "if_acmpne",
    "goto",
    "jsr",
    "ret",
    "tableswitch",
    "lookupswitch",
    "ireturn",
    "lreturn",
    "freturn",
    "dreturn",
    "areturn",
    "return",
    "getstatic",
    "putstatic",
    "getfield",
    "putfield",
    "invokevirtual",
    "invokespecial",
    "invokestatic",
    "invokeinterface",
    "invokedynamic",
    "new",
    "newarray",
    "anewarray",
    "arraylength",
    "athrow",
    "checkcast",
    "instanceof",
    "monitorenter",
    "monitorexit",
    "wide",
    "multianewarray",
    "ifnull",
    "ifnonnull",
    "goto_w",
    "jsr_w",
];

/// The mnemonic of `opcode`; `???` for one the JVM does not define.
pub fn mnemonic(opcode: u8) -> &'static str {
    MNEMONICS.get(usize::from(opcode)).copied().unwrap_or("???")
}

#[cfg(test)]
#[path = "code_test.rs"]
mod tests;
