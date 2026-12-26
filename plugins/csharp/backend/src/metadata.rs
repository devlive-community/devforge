//! The types of an assembly, read from its metadata (ECMA-335, partition II): what .NET and
//! packages bring, with the types their members give.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use devforge_classes::service::short;
use devforge_classes::{Decl, File, Kind, Lexed, Param, Span};

use crate::read::CSHARP;

// The tables used, by their numbers.
const TYPE_REF: usize = 0x01;
const TYPE_DEF: usize = 0x02;
const FIELD: usize = 0x04;
const METHOD: usize = 0x06;
const PARAM: usize = 0x08;
const INTERFACE: usize = 0x09;
const MEMBER_REF: usize = 0x0a;
const ATTRIBUTE: usize = 0x0c;
const PROPERTY_MAP: usize = 0x15;
const PROPERTY: usize = 0x17;
const TYPE_SPEC: usize = 0x1b;
const NESTED: usize = 0x29;
const GENERIC: usize = 0x2a;
/// A number no table has.
const NONE: usize = 0x3f;
/// The number of tables whose columns are known: those after them are not needed.
const TABLES: usize = 0x2b;

/// The deepest type written in a signature that is followed.
const DEPTH: usize = 16;

#[derive(Debug, Clone, Copy)]
enum Column {
    /// A number of so many bytes.
    Number(usize),
    Text,
    Id,
    Blob,
    /// A row of a table.
    Row(usize),
    /// A row of one of several tables, which the lowest bits tell.
    Coded(u32, &'static [usize]),
}

use Column::{Blob, Coded, Id, Number, Row, Text};

const TYPE_DEF_OR_REF: Column = Coded(2, &[TYPE_DEF, TYPE_REF, TYPE_SPEC]);
const HAS_ATTRIBUTE: &[usize] = &[
    METHOD, FIELD, TYPE_REF, TYPE_DEF, PARAM, INTERFACE, MEMBER_REF, 0x00, 0x0e, PROPERTY, 0x14,
    0x11, 0x1a, TYPE_SPEC, 0x20, 0x23, 0x26, 0x27, 0x28, GENERIC, 0x2c, 0x2b,
];

fn columns(table: usize) -> &'static [Column] {
    match table {
        0x00 => &[Number(2), Text, Id, Id, Id],
        TYPE_REF => &[Coded(2, &[0x00, 0x1a, 0x23, TYPE_REF]), Text, Text],
        TYPE_DEF => &[
            Number(4),
            Text,
            Text,
            TYPE_DEF_OR_REF,
            Row(FIELD),
            Row(METHOD),
        ],
        0x03 => &[Row(FIELD)],
        FIELD => &[Number(2), Text, Blob],
        0x05 => &[Row(METHOD)],
        METHOD => &[Number(4), Number(2), Number(2), Text, Blob, Row(PARAM)],
        0x07 => &[Row(PARAM)],
        PARAM => &[Number(2), Number(2), Text],
        INTERFACE => &[Row(TYPE_DEF), TYPE_DEF_OR_REF],
        MEMBER_REF => &[
            Coded(3, &[TYPE_DEF, TYPE_REF, 0x1a, METHOD, TYPE_SPEC]),
            Text,
            Blob,
        ],
        0x0b => &[Number(2), Coded(2, &[FIELD, PARAM, PROPERTY]), Blob],
        ATTRIBUTE => &[
            Coded(5, HAS_ATTRIBUTE),
            Coded(3, &[NONE, NONE, METHOD, MEMBER_REF]),
            Blob,
        ],
        0x0d => &[Coded(1, &[FIELD, PARAM]), Blob],
        0x0e => &[Number(2), Coded(2, &[TYPE_DEF, METHOD, 0x20]), Blob],
        0x0f => &[Number(2), Number(4), Row(TYPE_DEF)],
        0x10 => &[Number(4), Row(FIELD)],
        0x11 | TYPE_SPEC => &[Blob],
        0x12 => &[Row(TYPE_DEF), Row(0x14)],
        0x13 => &[Row(0x14)],
        0x14 => &[Number(2), Text, TYPE_DEF_OR_REF],
        PROPERTY_MAP => &[Row(TYPE_DEF), Row(PROPERTY)],
        0x16 => &[Row(PROPERTY)],
        PROPERTY => &[Number(2), Text, Blob],
        0x18 => &[Number(2), Row(METHOD), Coded(1, &[0x14, PROPERTY])],
        0x19 => &[
            Row(TYPE_DEF),
            Coded(1, &[METHOD, MEMBER_REF]),
            Coded(1, &[METHOD, MEMBER_REF]),
        ],
        0x1a => &[Text],
        0x1c => &[Number(2), Coded(1, &[FIELD, METHOD]), Text, Row(0x1a)],
        0x1d => &[Number(4), Row(FIELD)],
        0x1e => &[Number(4), Number(4)],
        0x1f => &[Number(4)],
        0x20 => &[
            Number(4),
            Number(2),
            Number(2),
            Number(2),
            Number(2),
            Number(4),
            Blob,
            Text,
            Text,
        ],
        0x21 => &[Number(4)],
        0x22 => &[Number(4), Number(4), Number(4)],
        0x23 => &[
            Number(2),
            Number(2),
            Number(2),
            Number(2),
            Number(4),
            Blob,
            Text,
            Text,
            Blob,
        ],
        0x24 => &[Number(4), Row(0x23)],
        0x25 => &[Number(4), Number(4), Number(4), Row(0x23)],
        0x26 => &[Number(4), Text, Blob],
        0x27 => &[
            Number(4),
            Number(4),
            Text,
            Text,
            Coded(2, &[0x26, 0x23, 0x27]),
        ],
        0x28 => &[Number(4), Number(4), Text, Coded(2, &[0x26, 0x23, 0x27])],
        NESTED => &[Row(TYPE_DEF), Row(TYPE_DEF)],
        GENERIC => &[Number(2), Number(2), Coded(1, &[TYPE_DEF, METHOD]), Text],
        _ => &[],
    }
}

fn number(bytes: &[u8], at: usize, length: usize) -> Option<usize> {
    let bytes = bytes.get(at..at.checked_add(length)?)?;
    let value = bytes
        .iter()
        .rev()
        .fold(0u64, |value, b| value << 8 | u64::from(*b));
    usize::try_from(value).ok()
}

#[derive(Debug, Clone, Copy, Default)]
struct Table {
    start: usize,
    rows: usize,
    size: usize,
}

#[derive(Debug)]
struct Metadata<'b> {
    bytes: &'b [u8],
    texts: &'b [u8],
    blobs: &'b [u8],
    /// The bytes of a place in the texts, the ids and the blobs.
    wide: [usize; 3],
    tables: Vec<Table>,
}

impl<'b> Metadata<'b> {
    fn new(file: &'b [u8]) -> Option<Self> {
        let pe = number(file, 0x3c, 4)?;
        if file.get(pe..pe + 4)? != b"PE\0\0" {
            return None;
        }
        let sections = number(file, pe + 6, 2)?;
        let optional = pe + 24;
        let after = optional + number(file, pe + 20, 2)?;
        let directories = match number(file, optional, 2)? {
            0x10b => optional + 96,
            _ => optional + 112,
        };
        let place = |address: usize| {
            (0..sections).find_map(|section| {
                let at = after + section * 40;
                let start = number(file, at + 12, 4)?;
                let length = number(file, at + 16, 4)?.max(number(file, at + 8, 4)?);
                let inner = address.checked_sub(start).filter(|inner| *inner < length)?;
                Some(number(file, at + 20, 4)? + inner)
            })
        };
        let header = place(number(file, directories + 14 * 8, 4)?)?;
        let root = place(number(file, header + 8, 4)?)?;
        let bytes = file.get(root..)?;
        if bytes.get(..4)? != b"BSJB" {
            return None;
        }
        let mut at = 16 + number(bytes, 12, 4)?;
        let mut streams: HashMap<&[u8], &[u8]> = HashMap::new();
        let count = number(bytes, at + 2, 2)?;
        at += 4;
        for _ in 0..count {
            let start = number(bytes, at, 4)?;
            let length = number(bytes, at + 4, 4)?;
            let name = bytes.get(at + 8..)?;
            let name = &name[..name.iter().position(|b| *b == 0)?];
            streams.insert(name, bytes.get(start..start.checked_add(length)?)?);
            at += 8 + (name.len() / 4 + 1) * 4;
        }
        let bytes: &[u8] = streams.get(b"#~".as_slice())?;
        let sizes = number(bytes, 6, 1)?;
        let wide = [1, 2, 4].map(|bit| if sizes & bit == 0 { 2 } else { 4 });
        let present = number(bytes, 8, 8)?;
        let mut at = 24;
        let mut tables = vec![Table::default(); 64];
        for (index, table) in tables.iter_mut().enumerate() {
            if present >> index & 1 == 1 {
                table.rows = number(bytes, at, 4)?;
                at += 4;
            }
        }
        let mut this = Self {
            bytes,
            texts: streams.get(b"#Strings".as_slice())?,
            blobs: streams
                .get(b"#Blob".as_slice())
                .copied()
                .unwrap_or_default(),
            wide,
            tables,
        };
        for index in 0..TABLES {
            let size = columns(index)
                .iter()
                .map(|column| this.width(*column))
                .sum();
            let table = &mut this.tables[index];
            table.start = at;
            table.size = size;
            at = at.checked_add(table.rows.checked_mul(size)?)?;
        }
        (at <= bytes.len()).then_some(this)
    }

    fn width(&self, column: Column) -> usize {
        let rows = |table: usize| self.tables[table].rows;
        match column {
            Number(bytes) => bytes,
            Text => self.wide[0],
            Id => self.wide[1],
            Blob => self.wide[2],
            Row(table) => {
                if rows(table) < 1 << 16 {
                    2
                } else {
                    4
                }
            }
            Coded(bits, tables) => {
                let most = tables.iter().map(|t| rows(*t)).max().unwrap_or_default();
                if most < 1 << (16 - bits) { 2 } else { 4 }
            }
        }
    }

    fn rows(&self, table: usize) -> std::ops::RangeInclusive<usize> {
        1..=self.tables[table].rows
    }

    /// The column `column` of row `row`, the first being 1.
    fn cell(&self, table: usize, row: usize, column: usize) -> usize {
        let all = columns(table);
        let place = self.tables[table];
        if row == 0 || row > place.rows {
            return 0;
        }
        let inner: usize = all[..column].iter().map(|c| self.width(*c)).sum();
        let at = place.start + (row - 1) * place.size + inner;
        number(self.bytes, at, self.width(all[column])).unwrap_or_default()
    }

    /// The table and row a coded column names.
    fn coded(&self, table: usize, row: usize, column: usize) -> (usize, usize) {
        let Coded(bits, tables) = columns(table)[column] else {
            return (0, 0);
        };
        let value = self.cell(table, row, column);
        let table = tables.get(value & ((1 << bits) - 1));
        (table.copied().unwrap_or(usize::MAX), value >> bits)
    }

    fn text(&self, table: usize, row: usize, column: usize) -> &'b str {
        let rest = self
            .texts
            .get(self.cell(table, row, column)..)
            .unwrap_or_default();
        let end = rest.iter().position(|b| *b == 0).unwrap_or_default();
        std::str::from_utf8(&rest[..end]).unwrap_or_default()
    }

    fn blob(&self, table: usize, row: usize, column: usize) -> Signature<'b> {
        let mut blob = Signature {
            bytes: self
                .blobs
                .get(self.cell(table, row, column)..)
                .unwrap_or_default(),
        };
        let length = blob.number();
        blob.bytes = blob.bytes.get(..length).unwrap_or_default();
        blob
    }

    /// The rows of `inner` that belong to `row`: from its first to before that of the next.
    fn owned(
        &self,
        table: usize,
        row: usize,
        column: usize,
        inner: usize,
    ) -> std::ops::Range<usize> {
        let end = self.tables[inner].rows + 1;
        let next = if row < self.tables[table].rows {
            self.cell(table, row + 1, column)
        } else {
            end
        };
        let next = next.min(end);
        self.cell(table, row, column).clamp(1, next.max(1))..next.max(1)
    }
}

/// Bytes read from the front.
#[derive(Debug, Clone, Copy)]
struct Signature<'b> {
    bytes: &'b [u8],
}

impl Signature<'_> {
    fn byte(&mut self) -> u8 {
        let (first, rest) = self.bytes.split_first().unwrap_or((&0, &[]));
        self.bytes = rest;
        *first
    }

    /// A number of one, two or four bytes, which its first bits tell.
    fn number(&mut self) -> usize {
        let first = usize::from(self.byte());
        if first & 0x80 == 0 {
            return first;
        }
        let second = usize::from(self.byte());
        if first & 0x40 == 0 {
            return (first & 0x3f) << 8 | second;
        }
        let third = usize::from(self.byte());
        (first & 0x1f) << 24 | second << 16 | third << 8 | usize::from(self.byte())
    }
}

fn is_named(name: &str) -> bool {
    let mut letters = name.chars();
    letters
        .next()
        .is_some_and(|c| c.is_alphabetic() || c == '_')
        && letters.all(|c| c.is_alphanumeric() || c == '_')
}

/// `List` of `` List`1 ``.
fn bare(name: &str) -> &str {
    name.split('`').next().unwrap_or(name)
}

/// The names of the types in scope: those of the type, then those of the method.
#[derive(Debug, Clone, Copy)]
struct Names<'n> {
    of_type: &'n [String],
    of_method: &'n [String],
}

struct Reader<'b> {
    data: Metadata<'b>,
    /// The type each nested type is in.
    outer: HashMap<usize, usize>,
    /// The names in angle brackets, by the table and row they belong to.
    generics: HashMap<(usize, usize), Vec<String>>,
    /// The rows that tell what each type implements, and the one that tells its properties.
    interfaces: HashMap<usize, Vec<usize>>,
    properties: HashMap<usize, usize>,
    /// The methods called on objects of another type.
    extensions: HashSet<usize>,
    text: String,
    decls: Vec<Decl>,
}

impl<'b> Reader<'b> {
    fn new(data: Metadata<'b>) -> Self {
        let outer = data
            .rows(NESTED)
            .map(|row| (data.cell(NESTED, row, 0), data.cell(NESTED, row, 1)))
            .collect();
        let mut generics: HashMap<_, Vec<String>> = HashMap::new();
        for row in data.rows(GENERIC) {
            let owner = data.coded(GENERIC, row, 2);
            let name = data.text(GENERIC, row, 3).to_string();
            generics.entry(owner).or_default().push(name);
        }
        let mut interfaces: HashMap<_, Vec<usize>> = HashMap::new();
        for row in data.rows(INTERFACE) {
            interfaces
                .entry(data.cell(INTERFACE, row, 0))
                .or_default()
                .push(row);
        }
        let properties = data
            .rows(PROPERTY_MAP)
            .map(|row| (data.cell(PROPERTY_MAP, row, 0), row))
            .collect();
        let own = data
            .rows(TYPE_DEF)
            .filter(|row| data.text(TYPE_DEF, *row, 1) == "ExtensionAttribute")
            .flat_map(|row| data.owned(TYPE_DEF, row, 5, METHOD))
            .collect::<HashSet<_>>();
        let extends = |(table, row): (usize, usize)| match table {
            METHOD => own.contains(&row),
            MEMBER_REF => {
                let (table, row) = data.coded(MEMBER_REF, row, 0);
                table == TYPE_REF && data.text(TYPE_REF, row, 1) == "ExtensionAttribute"
            }
            _ => false,
        };
        let extensions = data
            .rows(ATTRIBUTE)
            .filter_map(|row| {
                let (table, method) = data.coded(ATTRIBUTE, row, 0);
                (table == METHOD && extends(data.coded(ATTRIBUTE, row, 1))).then_some(method)
            })
            .collect();
        Self {
            data,
            outer,
            generics,
            interfaces,
            properties,
            extensions,
            text: String::new(),
            decls: Vec::new(),
        }
    }

    fn joined(space: &str, name: &str) -> String {
        if space.is_empty() {
            bare(name).to_string()
        } else {
            format!("{space}.{}", bare(name))
        }
    }

    /// The whole name of a type, wherever it is.
    fn full(&self, (table, row): (usize, usize), depth: usize) -> String {
        if depth > DEPTH {
            return String::new();
        }
        let data = &self.data;
        match table {
            TYPE_DEF => match self.outer.get(&row) {
                Some(outer) => {
                    let outer = self.full((TYPE_DEF, *outer), depth + 1);
                    Self::joined(&outer, data.text(TYPE_DEF, row, 1))
                }
                None => Self::joined(data.text(TYPE_DEF, row, 2), data.text(TYPE_DEF, row, 1)),
            },
            TYPE_REF => {
                let scope = data.coded(TYPE_REF, row, 0);
                if scope.0 == TYPE_REF {
                    let outer = self.full(scope, depth + 1);
                    return Self::joined(&outer, data.text(TYPE_REF, row, 1));
                }
                Self::joined(data.text(TYPE_REF, row, 2), data.text(TYPE_REF, row, 1))
            }
            _ => String::new(),
        }
    }

    /// A type as it is written, with its whole name.
    fn written(&self, of: (usize, usize), names: Names<'_>, depth: usize) -> String {
        if of.0 == TYPE_SPEC {
            let mut signature = self.data.blob(TYPE_SPEC, of.1, 0);
            return self.ty(&mut signature, names, depth + 1);
        }
        let full = self.full(of, 0);
        match full.as_str() {
            "" => "object".into(),
            "System.Object" => "object".into(),
            "System.String" => "string".into(),
            _ => format!("global::{full}"),
        }
    }

    fn ty(&self, signature: &mut Signature<'_>, names: Names<'_>, depth: usize) -> String {
        if depth > DEPTH {
            return "object".into();
        }
        let token = |signature: &mut Signature<'_>| {
            let value = signature.number();
            let table = [TYPE_DEF, TYPE_REF, TYPE_SPEC].get(value & 3).copied();
            (table.unwrap_or(usize::MAX), value >> 2)
        };
        let nth = |names: &[String], at: usize| names.get(at).cloned().unwrap_or("object".into());
        match signature.byte() {
            0x01 => "void".into(),
            0x02 => "bool".into(),
            0x03 => "char".into(),
            0x04 => "sbyte".into(),
            0x05 => "byte".into(),
            0x06 => "short".into(),
            0x07 => "ushort".into(),
            0x08 => "int".into(),
            0x09 => "uint".into(),
            0x0a => "long".into(),
            0x0b => "ulong".into(),
            0x0c => "float".into(),
            0x0d => "double".into(),
            0x0e => "string".into(),
            0x0f => self.ty(signature, names, depth + 1) + "*",
            // By reference, or at a fixed place.
            0x10 | 0x45 => self.ty(signature, names, depth + 1),
            0x11 | 0x12 => {
                let of = token(signature);
                self.written(of, names, depth)
            }
            0x13 => nth(names.of_type, signature.number()),
            0x14 => {
                let held = self.ty(signature, names, depth + 1);
                let rank = signature.number();
                for _ in 0..2 {
                    for _ in 0..signature.number().min(32) {
                        signature.number();
                    }
                }
                format!("{held}[{}]", ",".repeat(rank.clamp(1, 32) - 1))
            }
            0x15 => {
                signature.byte();
                let of = token(signature);
                let name = self.written(of, names, depth);
                let count = signature.number().min(32);
                let types: Vec<String> = (0..count)
                    .map(|_| self.ty(signature, names, depth + 1))
                    .collect();
                if name == "global::System.Nullable" {
                    return format!("{}?", types.join(", "));
                }
                format!("{name}<{}>", types.join(", "))
            }
            0x18 => "nint".into(),
            0x19 => "nuint".into(),
            0x1d => self.ty(signature, names, depth + 1) + "[]",
            0x1e => nth(names.of_method, signature.number()),
            // A modifier the compiler needs.
            0x1f | 0x20 => {
                token(signature);
                self.ty(signature, names, depth + 1)
            }
            _ => "object".into(),
        }
    }

    /// Adds a declaration that is written `before` its name, the name, and `after`.
    fn declare(&mut self, kind: Kind, before: &str, name: &str, after: &str) -> Decl {
        let start = self.text.len();
        self.text.push_str(before);
        let at = self.text.len();
        self.text.push_str(name);
        let named = Span::new(at, self.text.len());
        self.text.push_str(after);
        let span = Span::new(start, self.text.len());
        self.text.push('\n');
        Decl::new(kind, named, span)
    }

    fn type_def(&mut self, row: usize) {
        let data = &self.data;
        let flags = data.cell(TYPE_DEF, row, 0);
        let mut around = row;
        // Seen from outside: public, and in what is.
        loop {
            let seen = data.cell(TYPE_DEF, around, 0) & 7;
            match self.outer.get(&around) {
                Some(outer) if seen == 2 => around = *outer,
                None if seen == 1 => break,
                _ => return,
            }
        }
        let name = bare(data.text(TYPE_DEF, row, 1));
        if !is_named(name) {
            return;
        }
        let base = data.coded(TYPE_DEF, row, 3);
        let extended = if base.1 == 0 {
            String::new()
        } else {
            self.full(base, 0)
        };
        let (kind, word) = match extended.as_str() {
            _ if flags & 0x20 != 0 => (Kind::Interface, "interface"),
            "System.Enum" => (Kind::Enum, "enum"),
            "System.ValueType" => (Kind::Struct, "struct"),
            _ if flags & 0x180 == 0x180 => (Kind::Class, "static class"),
            _ => (Kind::Class, "class"),
        };
        let none = Vec::new();
        let generics = self.generics.get(&(TYPE_DEF, row)).unwrap_or(&none).clone();
        let names = Names {
            of_type: &generics,
            of_method: &[],
        };
        let mut bases = Vec::new();
        if base.1 != 0 {
            bases.push(self.written(base, names, 0));
        } else if kind == Kind::Interface {
            bases.push("object".into());
        }
        let own = self.interfaces.get(&row).into_iter().flatten();
        bases.extend(own.map(|i| self.written(self.data.coded(INTERFACE, *i, 1), names, 0)));
        let full = self.full((TYPE_DEF, row), 0);
        let inner = if generics.is_empty() {
            String::new()
        } else {
            format!("<{}>", generics.join(", "))
        };
        let name = name.to_string();
        let mut decl = self.declare(kind, &format!("public {word} "), &name, &inner);
        decl.full = full;
        decl.bases = bases;
        decl.generics.clone_from(&generics);
        decl.is_static = Some(true);
        let parent = self.decls.len();
        self.decls.push(decl);
        self.fields(row, parent, names, kind == Kind::Enum);
        let seen = self.methods(row, parent, names, &name);
        self.properties(row, parent, names, &seen);
    }

    fn member(&mut self, mut decl: Decl, name: &str, parent: usize, access: usize, fixed: bool) {
        decl.full = name.to_string();
        decl.parent = Some(parent);
        decl.guarded = access != 6;
        decl.is_static = Some(fixed);
        self.decls.push(decl);
    }

    fn fields(&mut self, row: usize, parent: usize, names: Names<'_>, cases: bool) {
        for field in self.data.owned(TYPE_DEF, row, 4, FIELD) {
            let flags = self.data.cell(FIELD, field, 0);
            let name = self.data.text(FIELD, field, 1);
            if !matches!(flags & 7, 4..=6) || flags & 0x200 != 0 || !is_named(name) {
                continue;
            }
            let mut signature = self.data.blob(FIELD, field, 2);
            signature.byte();
            let ty = self.ty(&mut signature, names, 0);
            let constant = flags & 0x40 != 0;
            let kind = match constant {
                true if cases => Kind::Case,
                true => Kind::Constant,
                false => Kind::Field,
            };
            let before = if cases {
                String::new()
            } else {
                format!("{} ", short(&ty))
            };
            let mut decl = self.declare(kind, &before, name, "");
            decl.ty = (!cases).then_some(ty);
            self.member(decl, name, parent, flags & 7, flags & 0x10 != 0);
        }
    }

    /// The methods; how those that are parts of properties are seen is given, by their names.
    fn methods(
        &mut self,
        row: usize,
        parent: usize,
        names: Names<'_>,
        type_name: &str,
    ) -> HashMap<&'b str, usize> {
        let mut parts = HashMap::new();
        for method in self.data.owned(TYPE_DEF, row, 5, METHOD) {
            let flags = self.data.cell(METHOD, method, 2);
            let name = self.data.text(METHOD, method, 3);
            if !matches!(flags & 7, 4..=6) {
                continue;
            }
            let made = name == ".ctor";
            if flags & 0x800 != 0 && !made {
                parts.insert(name, flags);
                continue;
            }
            if !made && !is_named(name) {
                continue;
            }
            let generics = self
                .generics
                .get(&(METHOD, method))
                .cloned()
                .unwrap_or_default();
            let names = Names {
                of_method: &generics,
                ..names
            };
            let mut signature = self.data.blob(METHOD, method, 4);
            if signature.byte() & 0x10 != 0 {
                signature.number();
            }
            let count = signature.number().min(256);
            let ty = self.ty(&mut signature, names, 0);
            let mut called = vec![String::new(); count];
            for param in self.data.owned(METHOD, method, 5, PARAM) {
                let place = self.data.cell(PARAM, param, 1);
                if let Some(name) = place.checked_sub(1).and_then(|at| called.get_mut(at)) {
                    *name = self.data.text(PARAM, param, 2).to_string();
                }
            }
            let mut params: Vec<Param> = Vec::new();
            for name in called {
                let ty = Some(self.ty(&mut signature, names, 0));
                params.push(Param { name, ty });
            }
            let extends = self.extensions.contains(&method) && !params.is_empty();
            let written: Vec<String> = params
                .iter()
                .map(|p| format!("{} {}", short(p.ty.as_deref().unwrap_or_default()), p.name))
                .collect();
            let this = if extends { "this " } else { "" };
            let inner = if generics.is_empty() {
                String::new()
            } else {
                format!("<{}>", generics.join(", "))
            };
            let after = format!("{inner}({this}{})", written.join(", "));
            let (kind, before, name) = if made {
                (Kind::Constructor, String::new(), type_name)
            } else {
                let fixed = if flags & 0x10 != 0 { "static " } else { "" };
                (Kind::Method, format!("{fixed}{} ", short(&ty)), name)
            };
            let mut decl = self.declare(kind, &before, name, &after);
            if extends {
                decl.extends = params.remove(0).ty;
            }
            decl.ty = (!made).then_some(ty);
            decl.params = params;
            decl.generics = generics;
            self.member(decl, name, parent, flags & 7, flags & 0x10 != 0);
        }
        parts
    }

    fn properties(
        &mut self,
        row: usize,
        parent: usize,
        names: Names<'_>,
        parts: &HashMap<&'b str, usize>,
    ) {
        let Some(map) = self.properties.get(&row).copied() else {
            return;
        };
        for property in self.data.owned(PROPERTY_MAP, map, 1, PROPERTY) {
            let name = self.data.text(PROPERTY, property, 1);
            let get = parts.get(format!("get_{name}").as_str());
            let set = parts.get(format!("set_{name}").as_str());
            let Some(flags) = get.or(set).copied() else {
                continue;
            };
            let mut signature = self.data.blob(PROPERTY, property, 2);
            signature.byte();
            // One with arguments is written with brackets, not with its name.
            if signature.number() != 0 || !is_named(name) {
                continue;
            }
            let ty = self.ty(&mut signature, names, 0);
            let after = match (get, set) {
                (Some(_), Some(_)) => " { get; set; }",
                (Some(_), None) => " { get; }",
                _ => " { set; }",
            };
            let before = format!("{} ", short(&ty));
            let mut decl = self.declare(Kind::Property, &before, name, after);
            decl.ty = Some(ty);
            self.member(decl, name, parent, flags & 7, flags & 0x10 != 0);
        }
    }
}

/// The public types of the assembly at `path`, whose content is `bytes`.
pub fn read(path: &Path, bytes: &[u8]) -> Option<File> {
    let mut reader = Reader::new(Metadata::new(bytes)?);
    for row in reader.data.rows(TYPE_DEF) {
        reader.type_def(row);
    }
    if reader.decls.is_empty() {
        return None;
    }
    let mut file = File::new(path, &reader.text, Lexed::default(), &CSHARP);
    file.decls = reader.decls;
    file.builtin = true;
    Some(file)
}

#[cfg(test)]
#[path = "metadata_test.rs"]
mod tests;
