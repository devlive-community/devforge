//! Code > Generate for Java: members written for the class at the cursor.
//!
//! - a constructor taking the fields chosen (calling the superclass's constructor with the
//!   fewest parameters when it has no constructor without any);
//! - getters and setters for fields that have none yet;
//! - `equals()` and `hashCode()` on the fields chosen, with `java.util.Objects`;
//! - `toString()` listing the fields chosen;
//! - methods to override, and the abstract methods still to implement, with the types the
//!   class gives its supertypes' type parameters (`compareTo(Money o)` for
//!   `Comparable<Money>`).
//!
//! The code goes after the member the cursor is in or after, else first in the class body,
//! indented as the class's members are. Types are written by their simple names, importing
//! those the file does not see yet, unless the name is taken by another class.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::Arc;

use devforge_java_resolve::{ClassInfo, ClassPath, Members, OBJECT, Resolution, package_of};
use devforge_java_stubs::{
    ClassRef, MethodStub, Modifiers, Primitive, TypeArgument, TypeKind, TypeParameter, TypeRef,
};
use devforge_java_syntax::kinds::{
    ANNOTATION_TYPE_DECL, CLASS_BODY, CLASS_DECL, COMMA, ENUM_BODY, ENUM_CONSTANT, ENUM_DECL, EQ,
    FIELD_DECL, FINAL_KW, INTERFACE_DECL, L_CURLY, MODIFIERS, NAME, NEW_EXPR, R_CURLY, RECORD_DECL,
    SEMICOLON, STATIC_KW, VARIABLE_DECLARATOR,
};
use devforge_syntax::{SyntaxNode, TextSize};

use super::complete::{import_edits, type_text};
use super::{Project, Reader, SourceFile};

/// What can be generated in a class.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct GenerateAction {
    pub id: &'static str,
    /// A message of the Java plugin.
    pub title: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub members: Option<Vec<GenerateMember>>,
}

/// A field or method to choose for an action.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct GenerateMember {
    pub id: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    pub selected: bool,
}

/// What generating made: edits of the text in bytes, in order, and where the cursor goes in
/// the text they make.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize)]
pub struct Generated {
    pub edits: Vec<GeneratedEdit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cursor: Option<usize>,
    /// Why nothing was generated, a message of the Java plugin.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<&'static str>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct GeneratedEdit {
    pub start: usize,
    pub end: usize,
    pub text: String,
}

const CONSTRUCTOR: &str = "constructor";
const GETTER: &str = "getter";
const SETTER: &str = "setter";
const GETTER_AND_SETTER: &str = "getterAndSetter";
const EQUALS_HASH_CODE: &str = "equalsHashCode";
const TO_STRING: &str = "toString";
const OVERRIDE: &str = "override";
const IMPLEMENT: &str = "implement";

impl Project {
    /// What can be generated at `offset` (in bytes) of `file`, in the order to list it: none
    /// outside a class, enum or record, or in an anonymous class.
    pub fn generate_actions(&self, file: &SourceFile, offset: usize) -> Vec<GenerateAction> {
        self.as_of(file, |project| {
            let reader = Reader::new(project, file);
            Target::at(&reader, offset)
                .map(|target| target.actions())
                .unwrap_or_default()
        })
    }

    /// Generates `action` for `members` (the ids its listing gave) at `offset` of `file`.
    pub fn generate(
        &self,
        file: &SourceFile,
        offset: usize,
        action: &str,
        members: &[String],
    ) -> Generated {
        self.as_of(file, |project| {
            let reader = Reader::new(project, file);
            match Target::at(&reader, offset) {
                Some(target) => target.generate(action, members),
                None => Generated {
                    reason: Some("java.generate.no-class"),
                    ..Generated::default()
                },
            }
        })
    }
}

/// A field the class declares.
struct Field {
    name: String,
    ty: TypeRef,
    is_static: bool,
    is_final: bool,
    initialized: bool,
}

/// A method the class inherits, its types as the class sees them.
struct Inherited {
    owner: String,
    /// Whether `owner` is an interface the class names itself.
    direct_interface: bool,
    method: MethodStub,
    is_abstract: bool,
}

/// One line of a member, `level` units in from the member's own indent.
type Line = (usize, String);

/// The class code is generated in.
struct Target<'r, 'a> {
    reader: &'r Reader<'a>,
    decl: SyntaxNode,
    body: SyntaxNode,
    binary: String,
    info: Arc<ClassInfo>,
    offset: usize,
}

impl<'r, 'a> Target<'r, 'a> {
    /// The class, enum or record whose declaration holds `offset`.
    fn at(reader: &'r Reader<'a>, offset: usize) -> Option<Self> {
        let at = TextSize::from(u32::try_from(offset).ok()?);
        let root = &reader.file.root;
        let token = root
            .token_at_offset(at)
            .right_biased()
            .or_else(|| root.last_token())?;
        let decl = token
            .parent()
            .ancestors()
            .find_map(|node| match node.kind() {
                // An anonymous class, or an enum constant's body.
                CLASS_BODY
                    if node
                        .parent()
                        .is_some_and(|p| matches!(p.kind(), NEW_EXPR | ENUM_CONSTANT)) =>
                {
                    Some(None)
                }
                CLASS_DECL | ENUM_DECL | RECORD_DECL | INTERFACE_DECL | ANNOTATION_TYPE_DECL => {
                    Some(Some(node))
                }
                _ => None,
            })??;
        let body = decl
            .children()
            .find(|c| matches!(c.kind(), CLASS_BODY | ENUM_BODY))?;
        let id = *reader.types.get(&(decl.kind(), decl.text_range()))?;
        let binary = reader.scope.binary_name(id);
        let info = reader.project.classes.class(&binary)?;
        Some(Self {
            reader,
            decl,
            body,
            binary,
            info,
            offset,
        })
    }

    fn text(&self) -> &str {
        &self.reader.file.text
    }

    /// The class's simple name.
    fn name(&self) -> String {
        self.decl
            .children()
            .find(|c| c.kind() == NAME)
            .map(|n| n.text().to_string().trim().to_string())
            .unwrap_or_default()
    }

    fn actions(&self) -> Vec<GenerateAction> {
        let kind = self.info.kind;
        if !matches!(kind, TypeKind::Class | TypeKind::Enum | TypeKind::Record) {
            return Vec::new();
        }
        let mut found = Vec::new();
        let add = |found: &mut Vec<GenerateAction>,
                   id: &'static str,
                   title: &'static str,
                   members: Vec<GenerateMember>| {
            if !members.is_empty() {
                found.push(GenerateAction {
                    id,
                    title,
                    members: Some(members),
                });
            }
        };
        if kind != TypeKind::Record {
            let fields = self.fields();
            let field_member = |field: &Field, selected: bool| GenerateMember {
                id: field.name.clone(),
                label: field.name.clone(),
                detail: Some(type_text(&field.ty)),
                group: None,
                selected,
            };
            let settable: Vec<&Field> = fields
                .iter()
                .filter(|f| !f.is_static && !(f.is_final && f.initialized))
                .collect();
            let must = settable.iter().any(|f| f.is_final);
            let constructor: Vec<GenerateMember> = settable
                .iter()
                .map(|f| field_member(f, !must || f.is_final))
                .collect();
            // A constructor is offered even for a class without fields.
            found.push(GenerateAction {
                id: CONSTRUCTOR,
                title: "java.generate.constructor",
                members: (!constructor.is_empty()).then_some(constructor),
            });
            let getters: Vec<GenerateMember> = fields
                .iter()
                .filter(|f| !self.has_getter(f))
                .map(|f| field_member(f, true))
                .collect();
            let setters: Vec<GenerateMember> = fields
                .iter()
                .filter(|f| !f.is_final && !self.has_setter(f))
                .map(|f| field_member(f, true))
                .collect();
            let both: Vec<GenerateMember> = fields
                .iter()
                .filter(|f| !f.is_final && (!self.has_getter(f) || !self.has_setter(f)))
                .map(|f| field_member(f, true))
                .collect();
            add(&mut found, GETTER, "java.generate.getter", getters);
            add(&mut found, SETTER, "java.generate.setter", setters);
            add(
                &mut found,
                GETTER_AND_SETTER,
                "java.generate.getterAndSetter",
                both,
            );
            let instance: Vec<GenerateMember> = fields
                .iter()
                .filter(|f| !f.is_static)
                .map(|f| field_member(f, true))
                .collect();
            if kind == TypeKind::Class
                && !self.declares("equals", 1)
                && !self.declares("hashCode", 0)
            {
                found.push(GenerateAction {
                    id: EQUALS_HASH_CODE,
                    title: "java.generate.equalsHashCode",
                    members: Some(instance.clone()),
                });
            }
            if !self.declares("toString", 0) {
                found.push(GenerateAction {
                    id: TO_STRING,
                    title: "java.generate.toString",
                    members: Some(instance),
                });
            }
        }
        let (overridable, abstracts) = self.inherited();
        let method_member = |m: &Inherited, selected: bool| GenerateMember {
            id: method_id(&m.owner, &m.method),
            label: method_label(&m.method),
            detail: None,
            group: Some(m.owner.replace('$', ".")),
            selected,
        };
        let override_members: Vec<GenerateMember> = overridable
            .iter()
            .map(|m| method_member(m, false))
            .collect();
        let implement_members: Vec<GenerateMember> =
            abstracts.iter().map(|m| method_member(m, true)).collect();
        add(
            &mut found,
            OVERRIDE,
            "java.generate.override",
            override_members,
        );
        add(
            &mut found,
            IMPLEMENT,
            "java.generate.implement",
            implement_members,
        );
        found
    }

    fn generate(&self, action: &str, chosen: &[String]) -> Generated {
        let fields = self.fields();
        let picked = |filter: &dyn Fn(&Field) -> bool| -> Vec<&Field> {
            chosen
                .iter()
                .filter_map(|id| fields.iter().find(|f| &f.name == id && filter(f)))
                .collect()
        };
        let mut names = Names::new(self.reader, &self.body);
        let members: Vec<Vec<Line>> = match action {
            CONSTRUCTOR => vec![self.constructor(&picked(&|f| !f.is_static), &mut names)],
            GETTER => picked(&|f| !self.has_getter(f))
                .into_iter()
                .map(|f| self.getter(f, &mut names))
                .collect(),
            SETTER => picked(&|f| !f.is_final && !self.has_setter(f))
                .into_iter()
                .map(|f| self.setter(f, &mut names))
                .collect(),
            GETTER_AND_SETTER => picked(&|f| !f.is_final)
                .into_iter()
                .flat_map(|f| {
                    let mut both = Vec::new();
                    if !self.has_getter(f) {
                        both.push(self.getter(f, &mut names));
                    }
                    if !self.has_setter(f) {
                        both.push(self.setter(f, &mut names));
                    }
                    both
                })
                .collect(),
            EQUALS_HASH_CODE => {
                let chosen = picked(&|f| !f.is_static);
                vec![
                    self.equals(&chosen, &mut names),
                    self.hash_code(&chosen, &mut names),
                ]
            }
            TO_STRING => vec![self.to_string(&picked(&|f| !f.is_static), &mut names)],
            OVERRIDE | IMPLEMENT => {
                let (overridable, abstracts) = self.inherited();
                let list = if action == OVERRIDE {
                    overridable
                } else {
                    abstracts
                };
                chosen
                    .iter()
                    .filter_map(|id| list.iter().find(|m| &method_id(&m.owner, &m.method) == id))
                    .map(|m| self.method(m, &mut names))
                    .collect()
            }
            _ => {
                return Generated {
                    reason: Some("java.generate.unknown-action"),
                    ..Generated::default()
                };
            }
        };
        if members.is_empty() {
            return Generated::default();
        }
        self.insert(&members, &names.imports())
    }

    /// The fields the class declares, in their order.
    fn fields(&self) -> Vec<Field> {
        let mut found = Vec::new();
        for decl in self.body.children().filter(|c| c.kind() == FIELD_DECL) {
            let modifier = |kind| {
                decl.children()
                    .filter(|c| c.kind() == MODIFIERS)
                    .any(|m| m.children_with_tokens().any(|t| t.kind() == kind))
            };
            let (is_static, is_final) = (modifier(STATIC_KW), modifier(FINAL_KW));
            for declarator in decl.children().filter(|c| c.kind() == VARIABLE_DECLARATOR) {
                let Some(name) = declarator
                    .children()
                    .find(|c| c.kind() == NAME)
                    .map(|n| n.text().to_string().trim().to_string())
                else {
                    continue;
                };
                let Some(stub) = self.info.fields.iter().find(|f| f.name == name) else {
                    continue;
                };
                found.push(Field {
                    name,
                    ty: stub.ty.clone(),
                    is_static,
                    is_final,
                    initialized: declarator.children_with_tokens().any(|t| t.kind() == EQ),
                });
            }
        }
        found
    }

    /// Whether the class declares a method `name` of `count` parameters.
    fn declares(&self, name: &str, count: usize) -> bool {
        self.info.methods.iter().any(|m| {
            m.name == name
                && m.parameters.len() == count
                && !m.modifiers.has(Modifiers::CONSTRUCTOR)
        })
    }

    fn has_getter(&self, field: &Field) -> bool {
        self.declares(&getter_name(field), 0)
    }

    fn has_setter(&self, field: &Field) -> bool {
        self.declares(&setter_name(field), 1)
    }

    fn constructor(&self, fields: &[&Field], names: &mut Names<'_, '_>) -> Vec<Line> {
        let mut parameters = Vec::new();
        let mut taken: HashSet<String> = fields.iter().map(|f| f.name.clone()).collect();
        let mut body = Vec::new();
        let mut type_parameters = String::new();
        if let Some(call) = self.super_constructor() {
            // A generic constructor's type parameters are the new one's too.
            if !call.type_parameters.is_empty() {
                let list: Vec<String> = call
                    .type_parameters
                    .iter()
                    .map(|p| type_parameter(p, names))
                    .collect();
                type_parameters = format!("<{}> ", list.join(", "));
            }
            let mut arguments = Vec::new();
            for (n, parameter) in call.parameters.iter().enumerate() {
                let name = unique(
                    parameter
                        .name
                        .clone()
                        .unwrap_or_else(|| name_for(&parameter.ty)),
                    &mut taken,
                );
                let varargs =
                    call.modifiers.has(Modifiers::VARARGS) && n + 1 == call.parameters.len();
                parameters.push(format!(
                    "{} {name}",
                    names.parameter(&parameter.ty, varargs)
                ));
                arguments.push(name);
            }
            body.push((1, format!("super({});", arguments.join(", "))));
        }
        for field in fields {
            parameters.push(format!("{} {}", names.ty(&field.ty), field.name));
            body.push((1, format!("this.{0} = {0};", field.name)));
        }
        let modifier = if self.info.kind == TypeKind::Enum {
            ""
        } else {
            "public "
        };
        let mut lines = vec![(
            0,
            format!(
                "{modifier}{type_parameters}{}({}) {{",
                self.name(),
                parameters.join(", ")
            ),
        )];
        lines.extend(body);
        lines.push((0, "}".to_string()));
        lines
    }

    /// The constructor of the superclass to call: the one with the fewest parameters, when the
    /// superclass has constructors and none takes no arguments.
    fn super_constructor(&self) -> Option<MethodStub> {
        if self.info.kind != TypeKind::Class {
            return None;
        }
        let TypeRef::Class(superclass) = self.info.superclass.as_ref()? else {
            return None;
        };
        let members = Members::new(&self.reader.project.classes);
        let constructors: Vec<MethodStub> = members
            .constructors(&superclass.name)
            .into_iter()
            .filter(|c| !c.modifiers.has(Modifiers::PRIVATE))
            .collect();
        if constructors.is_empty() || constructors.iter().any(|c| c.parameters.is_empty()) {
            return None;
        }
        let env = self.supertype_env(superclass);
        constructors
            .into_iter()
            .min_by_key(|c| c.parameters.len())
            .map(|c| substitute_method(&c, &env))
    }

    fn getter(&self, field: &Field, names: &mut Names<'_, '_>) -> Vec<Line> {
        let modifier = if field.is_static {
            "public static"
        } else {
            "public"
        };
        vec![
            (
                0,
                format!(
                    "{modifier} {} {}() {{",
                    names.ty(&field.ty),
                    getter_name(field)
                ),
            ),
            (1, format!("return {};", field.name)),
            (0, "}".to_string()),
        ]
    }

    fn setter(&self, field: &Field, names: &mut Names<'_, '_>) -> Vec<Line> {
        let modifier = if field.is_static {
            "public static"
        } else {
            "public"
        };
        let owner = if field.is_static {
            self.name()
        } else {
            "this".to_string()
        };
        vec![
            (
                0,
                format!(
                    "{modifier} void {}({} {}) {{",
                    setter_name(field),
                    names.ty(&field.ty),
                    field.name
                ),
            ),
            (1, format!("{owner}.{0} = {0};", field.name)),
            (0, "}".to_string()),
        ]
    }

    /// Whether a superclass other than `Object` declares `name` with `count` parameters.
    fn super_declares(&self, name: &str, count: usize) -> bool {
        let Some(TypeRef::Class(superclass)) = &self.info.superclass else {
            return false;
        };
        Members::new(&self.reader.project.classes)
            .methods(&superclass.name, name)
            .iter()
            .any(|(owner, m)| owner != OBJECT && m.parameters.len() == count)
    }

    fn equals(&self, fields: &[&Field], names: &mut Names<'_, '_>) -> Vec<Line> {
        let class = self.name();
        let parameter = if fields.iter().any(|f| f.name == "o") {
            "other"
        } else {
            "o"
        };
        let mut that = decapitalize(&class);
        if that == parameter || fields.iter().any(|f| f.name == that) || is_keyword(&that) {
            that = "that".to_string();
        }
        let generic = if self.info.type_parameters.is_empty() {
            String::new()
        } else {
            format!(
                "<{}>",
                vec!["?"; self.info.type_parameters.len()].join(", ")
            )
        };
        let mut lines = vec![
            (0, "@Override".to_string()),
            (0, format!("public boolean equals(Object {parameter}) {{")),
            (1, format!("if (this == {parameter}) return true;")),
            (
                1,
                format!(
                    "if ({parameter} == null || getClass() != {parameter}.getClass()) return false;"
                ),
            ),
        ];
        if self.super_declares("equals", 1) {
            lines.push((1, format!("if (!super.equals({parameter})) return false;")));
        }
        if fields.is_empty() {
            lines.push((1, "return true;".to_string()));
        } else {
            lines.push((
                1,
                format!("{class}{generic} {that} = ({class}{generic}) {parameter};"),
            ));
            let tests: Vec<String> = fields
                .iter()
                .map(|f| {
                    let (a, b) = (&f.name, format!("{that}.{}", f.name));
                    match &f.ty {
                        TypeRef::Primitive(Primitive::Float) => {
                            format!("Float.compare({a}, {b}) == 0")
                        }
                        TypeRef::Primitive(Primitive::Double) => {
                            format!("Double.compare({a}, {b}) == 0")
                        }
                        TypeRef::Primitive(_) => format!("{a} == {b}"),
                        TypeRef::Array(element) => {
                            let arrays = names.class("java.util.Arrays");
                            let how = if matches!(**element, TypeRef::Array(_)) {
                                "deepEquals"
                            } else {
                                "equals"
                            };
                            format!("{arrays}.{how}({a}, {b})")
                        }
                        _ => format!("{}.equals({a}, {b})", names.class("java.util.Objects")),
                    }
                })
                .collect();
            lines.push((1, format!("return {};", tests.join(" && "))));
        }
        lines.push((0, "}".to_string()));
        lines
    }

    fn hash_code(&self, fields: &[&Field], names: &mut Names<'_, '_>) -> Vec<Line> {
        let mut hashed: Vec<String> = Vec::new();
        if self.super_declares("hashCode", 0) {
            hashed.push("super.hashCode()".to_string());
        }
        let (arrays, others): (Vec<&&Field>, Vec<&&Field>) = fields
            .iter()
            .partition(|f| matches!(f.ty, TypeRef::Array(_)));
        hashed.extend(others.iter().map(|f| f.name.clone()));
        let mut lines = vec![
            (0, "@Override".to_string()),
            (0, "public int hashCode() {".to_string()),
        ];
        let array_hash = |field: &Field, names: &mut Names<'_, '_>| {
            let how = match &field.ty {
                TypeRef::Array(element) if matches!(**element, TypeRef::Array(_)) => "deepHashCode",
                _ => "hashCode",
            };
            format!("{}.{how}({})", names.class("java.util.Arrays"), field.name)
        };
        if arrays.is_empty() {
            if hashed.is_empty() {
                lines.push((1, "return 0;".to_string()));
            } else if hashed == ["super.hashCode()"] {
                lines.push((1, "return super.hashCode();".to_string()));
            } else {
                let objects = names.class("java.util.Objects");
                lines.push((1, format!("return {objects}.hash({});", hashed.join(", "))));
            }
        } else {
            let mut rest = arrays.iter();
            let first = if hashed.is_empty() {
                rest.next()
                    .map(|f| array_hash(f, names))
                    .unwrap_or_default()
            } else {
                format!(
                    "{}.hash({})",
                    names.class("java.util.Objects"),
                    hashed.join(", ")
                )
            };
            lines.push((1, format!("int result = {first};")));
            for field in rest {
                lines.push((
                    1,
                    format!("result = 31 * result + {};", array_hash(field, names)),
                ));
            }
            lines.push((1, "return result;".to_string()));
        }
        lines.push((0, "}".to_string()));
        lines
    }

    fn to_string(&self, fields: &[&Field], names: &mut Names<'_, '_>) -> Vec<Line> {
        let class = self.name();
        let mut lines = vec![
            (0, "@Override".to_string()),
            (0, "public String toString() {".to_string()),
        ];
        if fields.is_empty() {
            lines.push((1, format!("return \"{class}{{}}\";")));
        } else {
            lines.push((1, format!("return \"{class}{{\" +")));
            for (n, field) in fields.iter().enumerate() {
                let separator = if n == 0 { "" } else { ", " };
                let name = &field.name;
                let line = match &field.ty {
                    TypeRef::Class(c) if c.name == "java.lang.String" => {
                        format!("\"{separator}{name}='\" + {name} + '\\'' +")
                    }
                    TypeRef::Array(element) => {
                        let how = if matches!(**element, TypeRef::Array(_)) {
                            "deepToString"
                        } else {
                            "toString"
                        };
                        let arrays = names.class("java.util.Arrays");
                        format!("\"{separator}{name}=\" + {arrays}.{how}({name}) +")
                    }
                    _ => format!("\"{separator}{name}=\" + {name} +"),
                };
                lines.push((3, line));
            }
            lines.push((3, "'}';".to_string()));
        }
        lines.push((0, "}".to_string()));
        lines
    }

    /// An inherited method written to override or implement it.
    fn method(&self, inherited: &Inherited, names: &mut Names<'_, '_>) -> Vec<Line> {
        let method = &inherited.method;
        let interface_owner = self
            .reader
            .project
            .classes
            .class(&inherited.owner)
            .is_some_and(|i| matches!(i.kind, TypeKind::Interface | TypeKind::Annotation));
        let visibility = if interface_owner || method.modifiers.has(Modifiers::PUBLIC) {
            "public "
        } else if method.modifiers.has(Modifiers::PROTECTED) {
            "protected "
        } else {
            ""
        };
        let type_parameters = if method.type_parameters.is_empty() {
            String::new()
        } else {
            let list: Vec<String> = method
                .type_parameters
                .iter()
                .map(|p| type_parameter(p, names))
                .collect();
            format!("<{}> ", list.join(", "))
        };
        let mut taken = HashSet::new();
        let count = method.parameters.len();
        let mut parameters = Vec::new();
        let mut arguments = Vec::new();
        for (n, parameter) in method.parameters.iter().enumerate() {
            let name = unique(
                parameter
                    .name
                    .clone()
                    .unwrap_or_else(|| name_for(&parameter.ty)),
                &mut taken,
            );
            let varargs = method.modifiers.has(Modifiers::VARARGS) && n + 1 == count;
            parameters.push(format!(
                "{} {name}",
                names.parameter(&parameter.ty, varargs)
            ));
            arguments.push(name);
        }
        let throws = if method.throws.is_empty() {
            String::new()
        } else {
            let list: Vec<String> = method.throws.iter().map(|t| names.ty(t)).collect();
            format!(" throws {}", list.join(", "))
        };
        let returns = &method.return_type;
        let mut lines = vec![
            (0, "@Override".to_string()),
            (
                0,
                format!(
                    "{visibility}{type_parameters}{} {}({}){throws} {{",
                    names.ty(returns),
                    method.name,
                    parameters.join(", ")
                ),
            ),
        ];
        let void = matches!(returns, TypeRef::Primitive(Primitive::Void));
        let call = if inherited.is_abstract {
            None
        } else if interface_owner {
            inherited.direct_interface.then(|| {
                format!(
                    "{}.super.{}({})",
                    names.class(&inherited.owner),
                    method.name,
                    arguments.join(", ")
                )
            })
        } else {
            Some(format!("super.{}({})", method.name, arguments.join(", ")))
        };
        match (call, void) {
            (Some(call), true) => lines.push((1, format!("{call};"))),
            (Some(call), false) => lines.push((1, format!("return {call};"))),
            (None, true) => {}
            (None, false) => lines.push((1, format!("return {};", default_value(returns)))),
        }
        lines.push((0, "}".to_string()));
        lines
    }

    /// The type parameters of the class's supertype `supertype` mapped to its arguments, or
    /// to their erasure when it is raw.
    fn supertype_env(&self, supertype: &ClassRef) -> Env {
        env_of(&self.reader.project.classes, supertype)
    }

    /// The methods the class may override (not abstract, nor final), and the abstract ones it
    /// does not implement, nearest supertype first, each signature once.
    fn inherited(&self) -> (Vec<Inherited>, Vec<Inherited>) {
        let classes = &self.reader.project.classes;
        let package = package_of(&self.binary);
        let own: HashSet<String> = self
            .info
            .methods
            .iter()
            .filter(|m| !m.modifiers.has(Modifiers::CONSTRUCTOR))
            .map(signature)
            .collect();
        let direct: HashSet<String> = self
            .info
            .interfaces
            .iter()
            .filter_map(|t| match t {
                TypeRef::Class(c) => Some(c.name.clone()),
                _ => None,
            })
            .collect();
        let mut all: Vec<Inherited> = Vec::new();
        let mut seen: HashSet<String> = HashSet::from([self.binary.clone()]);
        let mut queue: VecDeque<(String, Env)> = supertypes(classes, &self.info, &Env::new())
            .into_iter()
            .collect();
        while let Some((owner, env)) = queue.pop_front() {
            if seen.len() > 4_096 || !seen.insert(owner.clone()) {
                continue;
            }
            let Some(info) = classes.class(&owner) else {
                continue;
            };
            let interface = matches!(info.kind, TypeKind::Interface | TypeKind::Annotation);
            let source = self.reader.project.declared.contains_key(&owner);
            for method in &info.methods {
                let m = method.modifiers;
                if m.has(Modifiers::CONSTRUCTOR)
                    || m.has(Modifiers::STATIC)
                    || m.has(Modifiers::PRIVATE)
                    || m.has(Modifiers::SYNTHETIC)
                {
                    continue;
                }
                let package_private =
                    !interface && !m.has(Modifiers::PUBLIC) && !m.has(Modifiers::PROTECTED);
                if package_private && package_of(&owner) != package {
                    continue;
                }
                // A source interface writes no `abstract`: a method without `default` is one.
                let is_abstract = m.has(Modifiers::ABSTRACT)
                    || (interface && source && !m.has(Modifiers::DEFAULT));
                all.push(Inherited {
                    owner: owner.clone(),
                    direct_interface: interface && direct.contains(&owner),
                    method: substitute_method(method, &env),
                    is_abstract,
                });
            }
            queue.extend(supertypes(classes, &info, &env));
        }
        let concrete: HashSet<String> = own
            .iter()
            .cloned()
            .chain(
                all.iter()
                    .filter(|m| !m.is_abstract)
                    .map(|m| signature(&m.method)),
            )
            .collect();
        let mut listed: HashSet<String> = HashSet::new();
        let mut overridable = Vec::new();
        let mut abstracts = Vec::new();
        for inherited in all {
            let key = signature(&inherited.method);
            if own.contains(&key) || !listed.insert(key.clone()) {
                continue;
            }
            if inherited.is_abstract {
                if !concrete.contains(&key) {
                    abstracts.push(inherited);
                }
            } else if !inherited.method.modifiers.has(Modifiers::FINAL) {
                overridable.push(inherited);
            }
        }
        // Grouped by class in the order met, by name within one.
        let order = |list: &mut Vec<Inherited>| {
            let mut rank: HashMap<String, usize> = HashMap::new();
            for m in list.iter() {
                let next = rank.len();
                rank.entry(m.owner.clone()).or_insert(next);
            }
            list.sort_by(|a, b| {
                (rank[&a.owner], &a.method.name, a.method.parameters.len()).cmp(&(
                    rank[&b.owner],
                    &b.method.name,
                    b.method.parameters.len(),
                ))
            });
        };
        order(&mut overridable);
        order(&mut abstracts);
        (overridable, abstracts)
    }

    /// The edits that put `members` in the class and the `imports` in the file.
    fn insert(&self, members: &[Vec<Line>], imports: &[String]) -> Generated {
        let text = self.text();
        let class_indent = line_indent(text, usize::from(self.decl.text_range().start()));
        let (member_indent, unit) = self.indents(class_indent);
        let code = members
            .iter()
            .map(|lines| {
                lines
                    .iter()
                    .map(|(level, line)| format!("{member_indent}{}{line}", unit.repeat(*level)))
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .collect::<Vec<_>>()
            .join("\n\n");
        let (start, end, before, after) = self.place(class_indent, &member_indent);
        let insert = format!("{before}{code}{after}");
        let mut edits: Vec<GeneratedEdit> = import_edits(&self.reader.file.root, imports)
            .into_iter()
            .map(|e| GeneratedEdit {
                start: e.start,
                end: e.end,
                text: e.insert,
            })
            .collect();
        let shift: usize = edits
            .iter()
            .filter(|e| e.start <= start)
            .map(|e| e.text.len())
            .sum();
        let cursor = shift + start + before.len() + member_indent.len();
        edits.push(GeneratedEdit {
            start,
            end,
            text: insert,
        });
        edits.sort_by_key(|e| e.start);
        Generated {
            edits,
            cursor: Some(cursor),
            reason: None,
        }
    }

    /// The indent of the class's members, and one level of indent.
    fn indents(&self, class_indent: &str) -> (String, String) {
        let text = self.text();
        let tab = class_indent.contains('\t');
        let own = self.body.children().find_map(|member| {
            let start = usize::from(first_token_start(&member));
            let indent = line_indent(text, start);
            let line_start = text[..start].rfind('\n').map_or(0, |i| i + 1);
            (line_start + indent.len() == start).then_some(indent)
        });
        match own {
            Some(indent)
                if indent.len() > class_indent.len() && indent.starts_with(class_indent) =>
            {
                let unit = indent[class_indent.len()..].to_string();
                (indent.to_string(), unit)
            }
            _ => {
                // The file's first indented line says what one level is.
                let unit = text
                    .lines()
                    .find_map(|line| {
                        let indent =
                            &line[..line.len() - line.trim_start_matches([' ', '\t']).len()];
                        (!indent.is_empty() && !line.trim().is_empty()).then_some(indent)
                    })
                    .map(|indent| {
                        if indent.starts_with('\t') {
                            "\t"
                        } else {
                            indent
                        }
                    })
                    .filter(|indent| indent.len() <= 8)
                    .unwrap_or(if tab { "\t" } else { "    " })
                    .to_string();
                (format!("{class_indent}{unit}"), unit)
            }
        }
    }

    /// Where the code goes: the range it replaces and what goes before and after it.
    fn place(&self, class_indent: &str, member_indent: &str) -> (usize, usize, String, String) {
        let text = self.text();
        let offset = self.offset;
        let members: Vec<SyntaxNode> = self
            .body
            .children()
            .filter(|c| c.kind() != ENUM_CONSTANT)
            .collect();
        let end_of = |node: &SyntaxNode| {
            crate::trimmed(node).map_or(usize::from(node.text_range().end()), |r| {
                usize::from(r.end())
            })
        };
        let inside = members.iter().find(|m| {
            let range = m.text_range();
            usize::from(range.start()) < offset && offset < end_of(m)
        });
        // On a line of its own in the body: there.
        let body_range = self.body.text_range();
        if inside.is_none()
            && usize::from(body_range.start()) < offset
            && offset < usize::from(body_range.end())
        {
            let start = text[..offset].rfind('\n').map_or(0, |i| i + 1);
            let end = text[offset..].find('\n').map_or(text.len(), |i| offset + i);
            if text[start..end].trim().is_empty() && start > 0 {
                let previous = text[..start - 1].rsplit('\n').next().unwrap_or("").trim();
                let next = text[end..].trim_start_matches('\n');
                let next = next.split('\n').next().unwrap_or("").trim();
                let comment = previous.starts_with("//")
                    || previous.starts_with('*')
                    || previous.starts_with("/*");
                let before = if previous.is_empty() || previous.ends_with('{') || comment {
                    ""
                } else {
                    "\n"
                };
                let after = if next.is_empty()
                    || next.starts_with('}')
                    || text[end..].starts_with("\n\n")
                {
                    ""
                } else {
                    "\n"
                };
                return (start, end, before.to_string(), after.to_string());
            }
        }
        let after = inside.or_else(|| members.iter().rev().find(|m| end_of(m) <= offset));
        if let Some(member) = after {
            let at = end_of(member);
            return self.close_on_line(at, "\n\n".to_string(), class_indent);
        }
        // Before every member: after the enum's constants, or the body's `{`.
        let token_end = |kind| {
            self.body
                .children_with_tokens()
                .find(|t| t.kind() == kind)
                .map(|t| usize::from(t.text_range().end()))
        };
        let open = token_end(L_CURLY).unwrap_or(usize::from(self.body.text_range().start()));
        if self.body.kind() == ENUM_BODY {
            if let Some(semicolon) = token_end(SEMICOLON) {
                return self.close_on_line(semicolon, "\n\n".to_string(), class_indent);
            }
            let last = self
                .body
                .children_with_tokens()
                .filter(|t| matches!(t.kind(), ENUM_CONSTANT | COMMA))
                .last()
                .map(|t| usize::from(t.text_range().end()));
            return match last {
                Some(at) => self.close_on_line(at, ";\n\n".to_string(), class_indent),
                None => self.close_on_line(open, format!("\n{member_indent};\n\n"), class_indent),
            };
        }
        let close = self
            .body
            .children_with_tokens()
            .find(|t| t.kind() == R_CURLY)
            .map(|t| usize::from(t.text_range().start()));
        match close {
            Some(close) if text[open..close].trim().is_empty() => {
                (open, close, "\n".to_string(), format!("\n{class_indent}"))
            }
            _ => (open, open, "\n".to_string(), "\n".to_string()),
        }
    }

    /// Code put at `at` after `before`: when the class's `}` follows on the same line, it goes
    /// on a line of its own.
    fn close_on_line(
        &self,
        at: usize,
        before: String,
        class_indent: &str,
    ) -> (usize, usize, String, String) {
        let rest = &self.text()[at..];
        let line = rest.split('\n').next().unwrap_or("");
        if line.trim_start().starts_with('}') {
            let spaces = line.len() - line.trim_start().len();
            (at, at + spaces, before, format!("\n{class_indent}"))
        } else {
            (at, at, before, String::new())
        }
    }
}

/// Types written in the class: by simple name when the file sees it, else imported, else in
/// full.
pub(super) struct Names<'r, 'a> {
    reader: &'r Reader<'a>,
    /// Where the types are written.
    at: SyntaxNode,
    imports: BTreeSet<String>,
    /// The simple names this generation imports, and their classes.
    chosen: HashMap<String, String>,
}

impl<'r, 'a> Names<'r, 'a> {
    pub(super) fn new(reader: &'r Reader<'a>, at: &SyntaxNode) -> Self {
        Self {
            reader,
            at: at.clone(),
            imports: BTreeSet::new(),
            chosen: HashMap::new(),
        }
    }

    pub(super) fn imports(&self) -> Vec<String> {
        self.imports.iter().cloned().collect()
    }

    fn resolve(&self, simple: &str) -> Resolution {
        self.reader.resolve_name(simple, &self.at)
    }

    /// Class `binary` as the class's code writes it.
    fn class(&mut self, binary: &str) -> String {
        let simple = binary.rsplit(['.', '$']).next().unwrap_or(binary);
        if matches!(self.resolve(simple), Resolution::Class(found) if found == binary) {
            return simple.to_string();
        }
        let top_end = binary.find('$').unwrap_or(binary.len());
        let top = &binary[..top_end];
        let inner = binary[top_end..].replace('$', ".");
        let Some(dot) = top.rfind('.') else {
            return binary.replace('$', ".");
        };
        let top_simple = &top[dot + 1..];
        match self.resolve(top_simple) {
            Resolution::Class(found) if found == top => return format!("{top_simple}{inner}"),
            Resolution::NotFound => match self.chosen.get(top_simple) {
                Some(other) if other != top => {}
                _ => {
                    self.chosen.insert(top_simple.to_string(), top.to_string());
                    self.imports.insert(top.to_string());
                    return format!("{top_simple}{inner}");
                }
            },
            _ => {}
        }
        binary.replace('$', ".")
    }

    pub(super) fn ty(&mut self, ty: &TypeRef) -> String {
        match ty {
            TypeRef::Primitive(primitive) => primitive.keyword().to_string(),
            TypeRef::Class(class) => {
                let mut text = self.class(&class.name);
                if !class.arguments.is_empty() {
                    let arguments: Vec<String> = class
                        .arguments
                        .iter()
                        .map(|argument| match argument {
                            TypeArgument::Type(ty) => self.ty(ty),
                            TypeArgument::Any => "?".to_string(),
                            TypeArgument::Extends(ty) => format!("? extends {}", self.ty(ty)),
                            TypeArgument::Super(ty) => format!("? super {}", self.ty(ty)),
                        })
                        .collect();
                    text = format!("{text}<{}>", arguments.join(", "));
                }
                text
            }
            TypeRef::Variable(name) => name.clone(),
            TypeRef::Array(element) => format!("{}[]", self.ty(element)),
            TypeRef::Unknown => "Object".to_string(),
        }
    }

    /// A parameter's type, `T...` for the last of a varargs method.
    fn parameter(&mut self, ty: &TypeRef, varargs: bool) -> String {
        match (ty, varargs) {
            (TypeRef::Array(element), true) => format!("{}...", self.ty(element)),
            _ => self.ty(ty),
        }
    }
}

type Env = HashMap<String, TypeRef>;

/// The supertypes of a class whose type parameters are `env`: each with its own `env`.
fn supertypes<C: ClassPath + ?Sized>(
    classes: &C,
    info: &ClassInfo,
    env: &Env,
) -> Vec<(String, Env)> {
    info.superclass
        .iter()
        .chain(&info.interfaces)
        .filter_map(|ty| match substitute(ty, env) {
            TypeRef::Class(class) => {
                let env = env_of(classes, &class);
                Some((class.name, env))
            }
            _ => None,
        })
        .collect()
}

/// Class `class`'s type parameters mapped to its arguments, or to their erasure when raw.
fn env_of<C: ClassPath + ?Sized>(classes: &C, class: &ClassRef) -> Env {
    let Some(info) = classes.class(&class.name) else {
        return Env::new();
    };
    info.type_parameters
        .iter()
        .enumerate()
        .map(|(n, name)| {
            let ty = match class.arguments.get(n) {
                Some(TypeArgument::Type(ty) | TypeArgument::Extends(ty)) => ty.clone(),
                Some(TypeArgument::Super(_) | TypeArgument::Any) => object(),
                None => info
                    .type_parameter_bounds
                    .get(n)
                    .and_then(|bounds| bounds.first())
                    .map(erase)
                    .unwrap_or_else(object),
            };
            (name.clone(), ty)
        })
        .collect()
}

fn object() -> TypeRef {
    TypeRef::Class(ClassRef::named(OBJECT))
}

/// A type without its arguments.
fn erase(ty: &TypeRef) -> TypeRef {
    match ty {
        TypeRef::Class(class) => TypeRef::Class(ClassRef::named(&class.name)),
        TypeRef::Variable(_) | TypeRef::Unknown => object(),
        TypeRef::Array(element) => TypeRef::Array(Box::new(erase(element))),
        TypeRef::Primitive(_) => ty.clone(),
    }
}

/// `ty` with the type variables of `env` replaced.
fn substitute(ty: &TypeRef, env: &Env) -> TypeRef {
    match ty {
        TypeRef::Variable(name) => env.get(name).cloned().unwrap_or_else(|| ty.clone()),
        // A source writes a type variable as a class name.
        TypeRef::Class(class)
            if class.arguments.is_empty()
                && class.outer.is_none()
                && env.contains_key(&class.name) =>
        {
            env[&class.name].clone()
        }
        TypeRef::Class(class) => TypeRef::Class(ClassRef {
            name: class.name.clone(),
            arguments: class
                .arguments
                .iter()
                .map(|argument| match argument {
                    TypeArgument::Type(ty) => TypeArgument::Type(substitute(ty, env)),
                    TypeArgument::Any => TypeArgument::Any,
                    TypeArgument::Extends(ty) => TypeArgument::Extends(substitute(ty, env)),
                    TypeArgument::Super(ty) => TypeArgument::Super(substitute(ty, env)),
                })
                .collect(),
            outer: class.outer.clone(),
        }),
        TypeRef::Array(element) => TypeRef::Array(Box::new(substitute(element, env))),
        TypeRef::Primitive(_) | TypeRef::Unknown => ty.clone(),
    }
}

/// `method` with the type variables of `env` replaced, but for those it declares itself.
fn substitute_method(method: &MethodStub, env: &Env) -> MethodStub {
    let mut env = env.clone();
    for parameter in &method.type_parameters {
        env.remove(&parameter.name);
    }
    let mut found = method.clone();
    for parameter in &mut found.parameters {
        parameter.ty = substitute(&parameter.ty, &env);
    }
    found.return_type = substitute(&found.return_type, &env);
    for thrown in &mut found.throws {
        *thrown = substitute(thrown, &env);
    }
    for parameter in &mut found.type_parameters {
        for bound in &mut parameter.bounds {
            *bound = substitute(bound, &env);
        }
    }
    found
}

/// A method's name and erased parameter types: what overriding compares.
fn signature(method: &MethodStub) -> String {
    let parameters: Vec<String> = method
        .parameters
        .iter()
        .map(|p| erased_name(&p.ty))
        .collect();
    format!("{}({})", method.name, parameters.join(","))
}

fn erased_name(ty: &TypeRef) -> String {
    match ty {
        TypeRef::Primitive(p) => p.keyword().to_string(),
        TypeRef::Class(class) => class.name.clone(),
        TypeRef::Variable(_) | TypeRef::Unknown => OBJECT.to_string(),
        TypeRef::Array(element) => format!("{}[]", erased_name(element)),
    }
}

/// The id a method is chosen by.
fn method_id(owner: &str, method: &MethodStub) -> String {
    format!("{owner}#{}", signature(method))
}

/// `compareTo(Money): int`
fn method_label(method: &MethodStub) -> String {
    let parameters: Vec<String> = method.parameters.iter().map(|p| type_text(&p.ty)).collect();
    format!(
        "{}({}): {}",
        method.name,
        parameters.join(", "),
        type_text(&method.return_type)
    )
}

fn type_parameter(parameter: &TypeParameter, names: &mut Names<'_, '_>) -> String {
    if parameter.bounds.is_empty() {
        return parameter.name.clone();
    }
    let bounds: Vec<String> = parameter.bounds.iter().map(|b| names.ty(b)).collect();
    format!("{} extends {}", parameter.name, bounds.join(" & "))
}

fn default_value(ty: &TypeRef) -> &'static str {
    match ty {
        TypeRef::Primitive(Primitive::Boolean) => "false",
        TypeRef::Primitive(_) => "0",
        _ => "null",
    }
}

fn capitalize(name: &str) -> String {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

fn decapitalize(name: &str) -> String {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) => first.to_lowercase().chain(chars).collect(),
        None => String::new(),
    }
}

fn is_boolean(field: &Field) -> bool {
    matches!(field.ty, TypeRef::Primitive(Primitive::Boolean))
}

/// `isActive` for a `boolean` field named `active` or `isActive`.
fn is_prefixed(name: &str) -> bool {
    name.strip_prefix("is")
        .and_then(|rest| rest.chars().next())
        .is_some_and(char::is_uppercase)
}

/// `getName`, or `isActive` for a `boolean`.
fn getter_name(field: &Field) -> String {
    if is_boolean(field) {
        if is_prefixed(&field.name) {
            field.name.clone()
        } else {
            format!("is{}", capitalize(&field.name))
        }
    } else {
        format!("get{}", capitalize(&field.name))
    }
}

/// `setName`, and `setActive` for a `boolean` named `isActive`.
fn setter_name(field: &Field) -> String {
    let base = if is_boolean(field) && is_prefixed(&field.name) {
        &field.name[2..]
    } else {
        field.name.as_str()
    };
    format!("set{}", capitalize(base))
}

/// A parameter name for a value of type `ty` whose name is not known.
fn name_for(ty: &TypeRef) -> String {
    let name = match ty {
        TypeRef::Primitive(p) => p.keyword()[..1].to_string(),
        TypeRef::Class(class) => {
            let simple = class.name.rsplit(['.', '$']).next().unwrap_or("o");
            match simple {
                "Object" => "o".to_string(),
                "String" => "s".to_string(),
                _ => decapitalize(simple),
            }
        }
        TypeRef::Variable(name) => name.to_lowercase(),
        TypeRef::Array(element) => format!("{}s", name_for(element)),
        TypeRef::Unknown => "o".to_string(),
    };
    if is_keyword(&name) {
        format!("a{}", capitalize(&name))
    } else {
        name
    }
}

/// `name`, or with a number after it when it is taken; then taken.
fn unique(name: String, taken: &mut HashSet<String>) -> String {
    let mut found = name.clone();
    let mut n = 1;
    while taken.contains(&found) {
        found = format!("{name}{n}");
        n += 1;
    }
    taken.insert(found.clone());
    found
}

fn is_keyword(name: &str) -> bool {
    const KEYWORDS: &[&str] = &[
        "abstract",
        "assert",
        "boolean",
        "break",
        "byte",
        "case",
        "catch",
        "char",
        "class",
        "const",
        "continue",
        "default",
        "do",
        "double",
        "else",
        "enum",
        "extends",
        "final",
        "finally",
        "float",
        "for",
        "goto",
        "if",
        "implements",
        "import",
        "instanceof",
        "int",
        "interface",
        "long",
        "native",
        "new",
        "package",
        "private",
        "protected",
        "public",
        "return",
        "short",
        "static",
        "strictfp",
        "super",
        "switch",
        "synchronized",
        "this",
        "throw",
        "throws",
        "transient",
        "try",
        "void",
        "volatile",
        "while",
        "true",
        "false",
        "null",
    ];
    KEYWORDS.contains(&name)
}

/// The whitespace a line starts with, for the line holding byte `at`.
fn line_indent(text: &str, at: usize) -> &str {
    let start = text[..at.min(text.len())].rfind('\n').map_or(0, |i| i + 1);
    let rest = &text[start..];
    &rest[..rest.len() - rest.trim_start_matches([' ', '\t']).len()]
}

/// Where a node's first token that is not whitespace or a comment starts.
fn first_token_start(node: &SyntaxNode) -> TextSize {
    crate::trimmed(node).map_or(node.text_range().start(), |r| r.start())
}

#[cfg(test)]
#[path = "generate_test.rs"]
mod tests;
