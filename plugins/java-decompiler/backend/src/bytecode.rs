//! The bytecode view of a class file: its declarations and each method's instructions, in the
//! layout class file disassemblers commonly print (the operands' constants as comments, then
//! the exception table, line numbers and local variables).

use std::fmt::Write as _;

use devforge_base::Result;
use devforge_jvm_api::classfile::{
    Access, ClassCode, ClassFile, Code, Constant, ConstantPool, Member, Operand, read_code,
};

/// Where an instruction's constant comment starts.
const COMMENT_COLUMN: usize = 46;

/// The bytecode view of the class file `bytes`.
pub fn render(bytes: &[u8]) -> Result<String> {
    let class = ClassFile::parse(bytes)?;
    let code = read_code(bytes)?;
    let mut out = String::new();
    header(&mut out, &class);
    out.push_str("{\n");
    for field in &class.fields {
        member(&mut out, field, Kind::Field);
        out.push('\n');
    }
    for (index, method) in class.methods.iter().enumerate() {
        member(&mut out, method, Kind::Method);
        if let Some(Some(body)) = code.methods.get(index) {
            write_code(&mut out, &class, &code, body);
        }
        out.push('\n');
    }
    if out.ends_with("\n\n") {
        out.pop();
    }
    out.push_str("}\n");
    Ok(out)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Class,
    Field,
    Method,
}

fn header(out: &mut String, class: &ClassFile) {
    if let Some(source) = &class.attributes.source_file {
        let _ = writeln!(out, "// Compiled from \"{source}\"");
    }
    let _ = writeln!(
        out,
        "// class file version {}.{}",
        class.major_version, class.minor_version
    );
    let access = class.access.0;
    let mut line = modifiers(access, Kind::Class);
    let keyword = if access & Access::ANNOTATION != 0 {
        "@interface"
    } else if access & Access::INTERFACE != 0 {
        "interface"
    } else if access & Access::ENUM != 0 {
        "enum"
    } else {
        "class"
    };
    line.push_str(keyword);
    line.push(' ');
    line.push_str(&dotted(&class.name));
    if let Some(parent) = &class.super_name
        && access & Access::INTERFACE == 0
    {
        line.push_str(" extends ");
        line.push_str(&dotted(parent));
    }
    if !class.interfaces.is_empty() {
        line.push_str(if access & Access::INTERFACE != 0 {
            " extends "
        } else {
            " implements "
        });
        let names: Vec<String> = class.interfaces.iter().map(|i| dotted(i)).collect();
        line.push_str(&names.join(", "));
    }
    let _ = writeln!(out, "{line}");
    if let Some(signature) = &class.attributes.signature {
        let _ = writeln!(out, "  // signature: {signature}");
    }
    let _ = writeln!(out, "  // flags: {}", flags(access, Kind::Class));
}

fn member(out: &mut String, member: &Member, kind: Kind) {
    let access = member.access.0;
    let mut line = format!("  {}", modifiers(access, kind));
    if kind == Kind::Method {
        let (parameters, result) = method_types(&member.descriptor);
        let varargs = access & Access::VARARGS != 0;
        let mut shown: Vec<String> = parameters;
        if varargs
            && let Some(last) = shown.last_mut()
            && last.ends_with("[]")
        {
            last.truncate(last.len() - 2);
            last.push_str("...");
        }
        let _ = write!(line, "{result} {}({})", member.name, shown.join(", "));
        if !member.attributes.exceptions.is_empty() {
            let thrown: Vec<String> = member
                .attributes
                .exceptions
                .iter()
                .map(|e| dotted(e))
                .collect();
            let _ = write!(line, " throws {}", thrown.join(", "));
        }
    } else {
        let _ = write!(line, "{} {}", java_type(&member.descriptor), member.name);
    }
    let _ = writeln!(out, "{line};");
    let _ = writeln!(out, "    descriptor: {}", member.descriptor);
    let _ = writeln!(out, "    flags: {}", flags(access, kind));
    if let Some(signature) = &member.attributes.signature {
        let _ = writeln!(out, "    signature: {signature}");
    }
}

fn write_code(out: &mut String, class: &ClassFile, code: &ClassCode, body: &Code) {
    let _ = writeln!(out, "    Code:");
    let _ = writeln!(
        out,
        "      stack={}, locals={}",
        body.max_stack, body.max_locals
    );
    for instruction in &body.instructions {
        let mut line = format!("{:>10}: {}", instruction.offset, instruction.mnemonic());
        let constant = |index: u16| describe(&code.pool, index, &class.name);
        let mut comment = None;
        match &instruction.operand {
            Operand::None => {}
            Operand::Int(value) => pad_then(&mut line, &value.to_string()),
            Operand::Local(index) => pad_then(&mut line, &index.to_string()),
            Operand::Increment(index, by) => pad_then(&mut line, &format!("{index}, {by}")),
            Operand::Constant(index) => {
                pad_then(&mut line, &format!("#{index}"));
                comment = Some(constant(*index));
            }
            Operand::Interface(index, count) => {
                pad_then(&mut line, &format!("#{index},  {count}"));
                comment = Some(constant(*index));
            }
            Operand::Dimensions(index, dimensions) => {
                pad_then(&mut line, &format!("#{index},  {dimensions}"));
                comment = Some(constant(*index));
            }
            Operand::ArrayType(element) => pad_then(&mut line, element),
            Operand::Branch(target) => pad_then(&mut line, &target.to_string()),
            Operand::TableSwitch {
                default,
                low,
                targets,
            } => {
                let high = i64::from(*low) + targets.len() as i64 - 1;
                pad_then(&mut line, &format!("{{ // {low} to {high}"));
                for (step, target) in targets.iter().enumerate() {
                    let _ = write!(line, "\n{:>24}: {target}", i64::from(*low) + step as i64);
                }
                let _ = write!(line, "\n{:>24}: {default}\n{:>13}", "default", "}");
            }
            Operand::LookupSwitch { default, pairs } => {
                pad_then(&mut line, &format!("{{ // {}", pairs.len()));
                for (key, target) in pairs {
                    let _ = write!(line, "\n{key:>24}: {target}");
                }
                let _ = write!(line, "\n{:>24}: {default}\n{:>13}", "default", "}");
            }
        }
        if let Some(comment) = comment.filter(|c| !c.is_empty()) {
            let width = line.chars().count();
            line.push_str(&" ".repeat(COMMENT_COLUMN.saturating_sub(width).max(1)));
            let _ = write!(line, "// {comment}");
        }
        let _ = writeln!(out, "{line}");
    }
    if !body.handlers.is_empty() {
        let _ = writeln!(out, "      Exception table:");
        let _ = writeln!(out, "         from    to  target type");
        for handler in &body.handlers {
            let caught = handler
                .catch
                .as_deref()
                .map_or_else(|| "any".to_string(), |c| format!("Class {c}"));
            let _ = writeln!(
                out,
                "         {:>4}  {:>4}  {:>5}   {caught}",
                handler.start, handler.end, handler.handler
            );
        }
    }
    if !body.lines.is_empty() {
        let _ = writeln!(out, "      LineNumberTable:");
        for (pc, line) in &body.lines {
            let _ = writeln!(out, "        line {line}: {pc}");
        }
    }
    if !body.locals.is_empty() {
        let _ = writeln!(out, "      LocalVariableTable:");
        let _ = writeln!(out, "        Start  Length  Slot  Name   Signature");
        for local in &body.locals {
            let _ = writeln!(
                out,
                "        {:>5}  {:>6}  {:>4}  {:<6} {}",
                local.start, local.length, local.index, local.name, local.descriptor
            );
        }
    }
}

/// `line` with `operand` after the mnemonic, in the operand column.
fn pad_then(line: &mut String, operand: &str) {
    let width = line.chars().count();
    line.push_str(&" ".repeat(26usize.saturating_sub(width).max(1)));
    line.push_str(operand);
}

/// What the constant at `index` is, for a comment: `Method java/lang/Object."<init>":()V`.
pub fn describe(pool: &ConstantPool, index: u16, this: &str) -> String {
    let utf8 = |i: u16| pool.utf8(i).map(str::to_string).unwrap_or_default();
    let class = |i: u16| pool.class_name(i).map(str::to_string).unwrap_or_default();
    let name_and_type = |i: u16| match pool.get(i) {
        Ok(Constant::NameAndType(name, descriptor)) => {
            let name = utf8(*name);
            let name = if name.starts_with('<') {
                format!("\"{name}\"")
            } else {
                name
            };
            format!("{name}:{}", utf8(*descriptor))
        }
        _ => String::new(),
    };
    let member = |owner: u16, nt: u16| {
        let owner = class(owner);
        if owner == this {
            name_and_type(nt)
        } else {
            format!("{owner}.{}", name_and_type(nt))
        }
    };
    match pool.get(index) {
        Ok(Constant::Class(i)) => format!("class {}", utf8(*i)),
        Ok(Constant::String(i)) => format!("String {}", escape(&utf8(*i))),
        Ok(Constant::Integer(v)) => format!("int {v}"),
        Ok(Constant::Float(v)) => format!("float {v}f"),
        Ok(Constant::Long(v)) => format!("long {v}l"),
        Ok(Constant::Double(v)) => format!("double {v}d"),
        Ok(Constant::FieldRef(c, nt)) => format!("Field {}", member(*c, *nt)),
        Ok(Constant::MethodRef(c, nt)) => format!("Method {}", member(*c, *nt)),
        Ok(Constant::InterfaceMethodRef(c, nt)) => format!("InterfaceMethod {}", member(*c, *nt)),
        Ok(Constant::MethodType(i)) => format!("MethodType {}", utf8(*i)),
        Ok(Constant::MethodHandle(_, i)) => format!("MethodHandle {}", describe(pool, *i, this)),
        Ok(Constant::InvokeDynamic(bootstrap, nt)) => {
            format!("InvokeDynamic #{bootstrap}:{}", name_and_type(*nt))
        }
        Ok(Constant::Dynamic(bootstrap, nt)) => {
            format!("Dynamic #{bootstrap}:{}", name_and_type(*nt))
        }
        _ => String::new(),
    }
}

/// A string constant as a comment shows it: on one line.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().take(200) {
        match c {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
}

/// The modifiers of `access` as Java source writes them, each followed by a space.
fn modifiers(access: u16, kind: Kind) -> String {
    let mut words: Vec<&str> = Vec::new();
    let mut add = |flag: u16, word: &'static str| {
        if access & flag != 0 {
            words.push(word);
        }
    };
    add(Access::PUBLIC, "public");
    add(Access::PRIVATE, "private");
    add(Access::PROTECTED, "protected");
    add(Access::STATIC, "static");
    match kind {
        Kind::Class => {
            if access & Access::INTERFACE == 0 {
                add(Access::ABSTRACT, "abstract");
            }
            if access & Access::ENUM == 0 {
                add(Access::FINAL, "final");
            }
        }
        Kind::Field => {
            add(Access::FINAL, "final");
            add(Access::BRIDGE, "volatile");
            add(Access::VARARGS, "transient");
        }
        Kind::Method => {
            add(Access::ABSTRACT, "abstract");
            add(Access::FINAL, "final");
            add(Access::SYNCHRONIZED, "synchronized");
            add(Access::NATIVE, "native");
            add(Access::STRICT, "strictfp");
        }
    }
    words.iter().map(|w| format!("{w} ")).collect()
}

/// `(0x0021) ACC_PUBLIC, ACC_SUPER`.
fn flags(access: u16, kind: Kind) -> String {
    let named: &[(u16, &str)] = match kind {
        Kind::Class => &[
            (Access::PUBLIC, "ACC_PUBLIC"),
            (Access::FINAL, "ACC_FINAL"),
            (Access::SYNCHRONIZED, "ACC_SUPER"),
            (Access::INTERFACE, "ACC_INTERFACE"),
            (Access::ABSTRACT, "ACC_ABSTRACT"),
            (Access::SYNTHETIC, "ACC_SYNTHETIC"),
            (Access::ANNOTATION, "ACC_ANNOTATION"),
            (Access::ENUM, "ACC_ENUM"),
            (0x8000, "ACC_MODULE"),
        ],
        Kind::Field => &[
            (Access::PUBLIC, "ACC_PUBLIC"),
            (Access::PRIVATE, "ACC_PRIVATE"),
            (Access::PROTECTED, "ACC_PROTECTED"),
            (Access::STATIC, "ACC_STATIC"),
            (Access::FINAL, "ACC_FINAL"),
            (Access::BRIDGE, "ACC_VOLATILE"),
            (Access::VARARGS, "ACC_TRANSIENT"),
            (Access::SYNTHETIC, "ACC_SYNTHETIC"),
            (Access::ENUM, "ACC_ENUM"),
        ],
        Kind::Method => &[
            (Access::PUBLIC, "ACC_PUBLIC"),
            (Access::PRIVATE, "ACC_PRIVATE"),
            (Access::PROTECTED, "ACC_PROTECTED"),
            (Access::STATIC, "ACC_STATIC"),
            (Access::FINAL, "ACC_FINAL"),
            (Access::SYNCHRONIZED, "ACC_SYNCHRONIZED"),
            (Access::BRIDGE, "ACC_BRIDGE"),
            (Access::VARARGS, "ACC_VARARGS"),
            (Access::NATIVE, "ACC_NATIVE"),
            (Access::ABSTRACT, "ACC_ABSTRACT"),
            (Access::STRICT, "ACC_STRICT"),
            (Access::SYNTHETIC, "ACC_SYNTHETIC"),
        ],
    };
    let names: Vec<&str> = named
        .iter()
        .filter(|(flag, _)| access & flag != 0)
        .map(|(_, name)| *name)
        .collect();
    format!("(0x{access:04x}) {}", names.join(", "))
}

/// `java/util/Map$Entry` as `java.util.Map$Entry`.
fn dotted(internal: &str) -> String {
    internal.replace('/', ".")
}

/// The Java type a field descriptor names (`[Ljava/lang/String;` → `java.lang.String[]`).
pub fn java_type(descriptor: &str) -> String {
    let mut chars = descriptor.chars().peekable();
    read_type(&mut chars).unwrap_or_else(|| descriptor.to_string())
}

fn read_type(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Option<String> {
    let mut dimensions = 0;
    while chars.peek() == Some(&'[') {
        chars.next();
        dimensions += 1;
    }
    let base = match chars.next()? {
        'B' => "byte".to_string(),
        'C' => "char".to_string(),
        'D' => "double".to_string(),
        'F' => "float".to_string(),
        'I' => "int".to_string(),
        'J' => "long".to_string(),
        'S' => "short".to_string(),
        'Z' => "boolean".to_string(),
        'V' => "void".to_string(),
        'L' => {
            let mut name = String::new();
            for c in chars.by_ref() {
                if c == ';' {
                    break;
                }
                name.push(if c == '/' { '.' } else { c });
            }
            name
        }
        _ => return None,
    };
    Some(format!("{base}{}", "[]".repeat(dimensions)))
}

/// The parameter types and the result of a method descriptor.
pub fn method_types(descriptor: &str) -> (Vec<String>, String) {
    let Some(rest) = descriptor.strip_prefix('(') else {
        return (Vec::new(), descriptor.to_string());
    };
    let Some((parameters, result)) = rest.split_once(')') else {
        return (Vec::new(), descriptor.to_string());
    };
    let mut chars = parameters.chars().peekable();
    let mut types = Vec::new();
    while chars.peek().is_some() {
        match read_type(&mut chars) {
            Some(found) => types.push(found),
            None => break,
        }
    }
    (types, java_type(result))
}

#[cfg(test)]
#[path = "bytecode_test.rs"]
mod tests;
