//! The members Lombok's annotations give a class, as Java declarations the Java plugin reads
//! into its model: accessors (`@Getter`, `@Setter`, `@Data`, `@Value`, `@With`, with
//! `@Accessors` and `lombok.config`), constructors (`@NoArgsConstructor`,
//! `@RequiredArgsConstructor`, `@AllArgsConstructor`), `toString`, `equals` and `hashCode`,
//! builders (`@Builder`, `@SuperBuilder`, with `@Singular`), loggers (`@Slf4j`, `@Log`, …) and
//! `@FieldNameConstants`. Bodies are empty: only signatures matter.
//!
//! An annotation counts when written by its full name or by its simple name with its class or
//! package imported. A member the class declares is not generated again.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::Deserialize;

use crate::config::Config;

/// What the Java plugin tells of a file.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Request {
    pub path: PathBuf,
    #[serde(default)]
    pub imports: Vec<String>,
    #[serde(default)]
    pub types: Vec<TypeView>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TypeView {
    /// Its name inside the file: `Outer.Inner`.
    pub name: String,
    pub kind: String,
    pub annotations: Vec<AnnotationView>,
    pub type_parameters: Vec<String>,
    pub fields: Vec<FieldView>,
    pub components: Vec<FieldView>,
    pub methods: Vec<MethodView>,
    pub types: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct FieldView {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: String,
    pub modifiers: Vec<String>,
    pub annotations: Vec<AnnotationView>,
    pub initialized: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct MethodView {
    pub name: String,
    pub parameters: Vec<String>,
    pub constructor: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct AnnotationView {
    pub name: String,
    pub arguments: BTreeMap<String, String>,
}

const LOMBOK: &str = "lombok";
const EXPERIMENTAL: &str = "lombok.experimental";

/// The loggers: annotation, logger type.
const LOGGERS: &[(&str, &str)] = &[
    ("lombok.extern.slf4j.Slf4j", "org.slf4j.Logger"),
    ("lombok.extern.slf4j.XSlf4j", "org.slf4j.ext.XLogger"),
    ("lombok.extern.java.Log", "java.util.logging.Logger"),
    ("lombok.extern.log4j.Log4j", "org.apache.log4j.Logger"),
    (
        "lombok.extern.log4j.Log4j2",
        "org.apache.logging.log4j.Logger",
    ),
    (
        "lombok.extern.apachecommons.CommonsLog",
        "org.apache.commons.logging.Log",
    ),
    (
        "lombok.extern.jbosslog.JBossLog",
        "org.jboss.logging.Logger",
    ),
    (
        "lombok.extern.flogger.Flogger",
        "com.google.common.flogger.FluentLogger",
    ),
];

/// The simple names of every annotation this plugin reads, for the extension's manifest.
pub const ANNOTATIONS: &[&str] = &[
    "Getter",
    "Setter",
    "Data",
    "Value",
    "With",
    "Wither",
    "ToString",
    "EqualsAndHashCode",
    "NoArgsConstructor",
    "RequiredArgsConstructor",
    "AllArgsConstructor",
    "Builder",
    "SuperBuilder",
    "FieldNameConstants",
    "Slf4j",
    "XSlf4j",
    "Log",
    "Log4j",
    "Log4j2",
    "CommonsLog",
    "JBossLog",
    "Flogger",
];

/// The names a file gives annotations.
struct Names<'a> {
    imports: &'a [String],
}

impl Names<'_> {
    /// Whether `written` names the annotation `qualified`.
    fn is(&self, written: &str, qualified: &str) -> bool {
        if written == qualified {
            return true;
        }
        let (package, simple) = qualified.rsplit_once('.').unwrap_or(("", qualified));
        written == simple
            && self
                .imports
                .iter()
                .any(|import| import == qualified || *import == format!("{package}.*"))
    }

    fn find<'b>(&self, list: &'b [AnnotationView], qualified: &str) -> Option<&'b AnnotationView> {
        list.iter().find(|a| self.is(&a.name, qualified))
    }
}

/// The text of a string argument: `"x"` → `x`.
fn unquote(text: &str) -> String {
    text.trim().trim_matches('"').to_string()
}

impl AnnotationView {
    fn argument(&self, key: &str) -> Option<&str> {
        self.arguments.get(key).map(String::as_str)
    }

    fn flag(&self, key: &str) -> Option<bool> {
        self.argument(key).map(|v| v.trim() == "true")
    }

    fn string(&self, key: &str) -> Option<String> {
        self.argument(key).map(unquote).filter(|v| !v.is_empty())
    }

    /// Strings of an array argument: `{"m", "_"}` or `"m"`.
    fn strings(&self, key: &str) -> Option<Vec<String>> {
        self.argument(key).map(|v| {
            v.trim()
                .trim_start_matches('{')
                .trim_end_matches('}')
                .split(',')
                .map(unquote)
                .filter(|s| !s.is_empty())
                .collect()
        })
    }

    /// The access level `key` names (`AccessLevel.PROTECTED`) as a modifier with its space;
    /// `None` for `NONE`.
    fn access(&self, key: &str) -> Option<&'static str> {
        let Some(level) = self.argument(key) else {
            return Some("public ");
        };
        let level = level.rsplit('.').next().unwrap_or(level).trim();
        match level {
            "NONE" => None,
            "PROTECTED" => Some("protected "),
            "PACKAGE" | "MODULE" => Some(""),
            "PRIVATE" => Some("private "),
            _ => Some("public "),
        }
    }
}

fn capitalized(name: &str) -> String {
    let mut chars = name.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// How accessors are named.
#[derive(Debug, Clone)]
struct Accessors {
    fluent: bool,
    chain: bool,
    prefix: Vec<String>,
    no_is_prefix: bool,
}

impl Accessors {
    fn new(config: &Config) -> Self {
        Self {
            fluent: config.fluent,
            chain: config.chain || config.fluent,
            prefix: config.prefix.clone(),
            no_is_prefix: config.no_is_prefix,
        }
    }

    /// Changed by an `@Accessors` on a type or field.
    fn with(&self, annotation: Option<&AnnotationView>) -> Self {
        let mut next = self.clone();
        if let Some(a) = annotation {
            if let Some(fluent) = a.flag("fluent") {
                next.fluent = fluent;
                next.chain = next.chain || fluent;
            }
            if let Some(chain) = a.flag("chain") {
                next.chain = chain;
            }
            if let Some(prefix) = a.strings("prefix") {
                next.prefix = prefix;
            }
        }
        next
    }

    /// The field's name without its prefix; `None` when prefixes are set and none fits.
    fn property(&self, field: &str) -> Option<String> {
        if self.prefix.is_empty() {
            return Some(field.to_string());
        }
        self.prefix.iter().find_map(|prefix| {
            let rest = field.strip_prefix(prefix.as_str())?;
            let first = rest.chars().next()?;
            let letter_ended = prefix.chars().last().is_some_and(char::is_alphabetic);
            if letter_ended && !first.is_uppercase() {
                return None;
            }
            let mut chars = rest.chars();
            Some(
                chars
                    .next()
                    .map(|c| c.to_lowercase().chain(chars).collect())
                    .unwrap_or_default(),
            )
        })
    }

    fn getter(&self, field: &FieldView) -> Option<String> {
        let property = self.property(&field.name)?;
        if self.fluent {
            return Some(property);
        }
        if field.ty == "boolean" && !self.no_is_prefix {
            let is_named = property.len() > 2
                && property.starts_with("is")
                && property[2..].starts_with(char::is_uppercase);
            return Some(if is_named {
                property
            } else {
                format!("is{}", capitalized(&property))
            });
        }
        Some(format!("get{}", capitalized(&property)))
    }

    fn setter(&self, field: &FieldView) -> Option<String> {
        let property = self.property(&field.name)?;
        if self.fluent {
            return Some(property);
        }
        let base = if field.ty == "boolean"
            && property.len() > 2
            && property.starts_with("is")
            && property[2..].starts_with(char::is_uppercase)
        {
            property[2..].to_string()
        } else {
            capitalized(&property)
        };
        Some(format!("set{base}"))
    }
}

impl FieldView {
    fn has(&self, modifier: &str) -> bool {
        self.modifiers.iter().any(|m| m == modifier)
    }
}

/// The members of one type, as Java declarations.
struct Writer<'a> {
    ty: &'a TypeView,
    names: &'a Names<'a>,
    out: Vec<String>,
    /// Methods declared or written so far: name and parameter count.
    methods: Vec<(String, usize)>,
    constructors: Vec<Vec<String>>,
}

impl<'a> Writer<'a> {
    fn new(ty: &'a TypeView, names: &'a Names<'a>) -> Self {
        Self {
            ty,
            names,
            out: Vec::new(),
            methods: ty
                .methods
                .iter()
                .filter(|m| !m.constructor)
                .map(|m| (m.name.clone(), m.parameters.len()))
                .collect(),
            constructors: ty
                .methods
                .iter()
                .filter(|m| m.constructor)
                .map(|m| m.parameters.clone())
                .collect(),
        }
    }

    fn simple(&self) -> &str {
        self.ty.name.rsplit('.').next().unwrap_or(&self.ty.name)
    }

    /// The type parameters' names: `T, U`.
    fn parameter_names(&self) -> Vec<String> {
        self.ty
            .type_parameters
            .iter()
            .map(|p| p.split_whitespace().next().unwrap_or(p).to_string())
            .collect()
    }

    /// The type itself as written in it: `Pair<A, B>`.
    fn self_type(&self) -> String {
        let names = self.parameter_names();
        if names.is_empty() {
            self.simple().to_string()
        } else {
            format!("{}<{}>", self.simple(), names.join(", "))
        }
    }

    /// `<T extends X> ` for a static generic method, or nothing.
    fn generic_declaration(&self) -> String {
        if self.ty.type_parameters.is_empty() {
            String::new()
        } else {
            format!("<{}> ", self.ty.type_parameters.join(", "))
        }
    }

    fn method(&mut self, name: &str, parameters: usize, declaration: String) {
        if self
            .methods
            .iter()
            .any(|(n, c)| n == name && *c == parameters)
        {
            return;
        }
        self.methods.push((name.to_string(), parameters));
        self.out.push(declaration);
    }

    fn constructor(&mut self, access: &str, fields: &[&FieldView]) {
        let types: Vec<String> = fields.iter().map(|f| f.ty.clone()).collect();
        if self.constructors.contains(&types) {
            return;
        }
        self.constructors.push(types);
        let parameters: Vec<String> = fields
            .iter()
            .map(|f| format!("{} {}", f.ty, f.name))
            .collect();
        self.out.push(format!(
            "{access}{}({}) {{}}",
            self.simple(),
            parameters.join(", ")
        ));
    }

    /// A constructor, or with `staticName` a private one and a static factory.
    fn constructor_from(&mut self, annotation: &AnnotationView, fields: &[&FieldView]) {
        let Some(access) = annotation.access("access") else {
            return;
        };
        match annotation.string("staticName") {
            Some(name) => {
                self.constructor("private ", fields);
                let parameters: Vec<String> = fields
                    .iter()
                    .map(|f| format!("{} {}", f.ty, f.name))
                    .collect();
                let declaration = format!(
                    "{access}static {}{} {name}({}) {{}}",
                    self.generic_declaration(),
                    self.self_type(),
                    parameters.join(", ")
                );
                self.method(&name, fields.len(), declaration);
            }
            None => self.constructor(access, fields),
        }
    }

    fn field(&mut self, declaration: String) {
        self.out.push(declaration);
    }

    fn lombok(&self, list: &'a [AnnotationView], name: &str) -> Option<&'a AnnotationView> {
        self.names.find(list, &format!("{LOMBOK}.{name}"))
    }

    fn experimental(&self, list: &'a [AnnotationView], name: &str) -> Option<&'a AnnotationView> {
        self.names.find(list, &format!("{EXPERIMENTAL}.{name}"))
    }
}

/// The fields Lombok works with: a record's components, else the instance fields not named
/// with `$`.
fn properties(ty: &TypeView) -> Vec<&FieldView> {
    if ty.kind == "record" {
        return ty.components.iter().collect();
    }
    ty.fields
        .iter()
        .filter(|f| !f.has("static") && !f.name.starts_with('$'))
        .collect()
}

/// The element types of a collection type as written: `List<String>` → `[String]`,
/// `Map<K, V>` → `[K, V]`.
fn element_types(ty: &str) -> Vec<String> {
    let Some(start) = ty.find('<') else {
        return Vec::new();
    };
    let inner = &ty[start + 1..ty.len().saturating_sub(1)];
    let mut parts = Vec::new();
    let (mut depth, mut from) = (0usize, 0usize);
    for (i, c) in inner.char_indices() {
        match c {
            '<' => depth += 1,
            '>' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                parts.push(inner[from..i].trim().to_string());
                from = i + 1;
            }
            _ => {}
        }
    }
    parts.push(inner[from..].trim().to_string());
    parts
        .into_iter()
        .map(|p| {
            p.strip_prefix("? extends ")
                .or_else(|| p.strip_prefix("? super "))
                .map_or(p.clone(), str::to_string)
        })
        .filter(|p| !p.is_empty())
        .collect()
}

fn write_type(ty: &TypeView, names: &Names<'_>, config: &Config) -> Option<String> {
    let mut w = Writer::new(ty, names);
    let annotations = &ty.annotations;
    let accessors = Accessors::new(config).with(w.experimental(annotations, "Accessors"));
    let data = w.lombok(annotations, "Data");
    let value = w.lombok(annotations, "Value");
    let fields = properties(ty);
    let record = ty.kind == "record";
    let self_type = w.self_type();

    // Loggers.
    for (annotation, logger) in LOGGERS {
        if names.find(annotations, annotation).is_some()
            && !ty.fields.iter().any(|f| f.name == config.log_field)
        {
            let is_static = if config.log_static { "static " } else { "" };
            w.field(format!(
                "private {is_static}final {logger} {};",
                config.log_field
            ));
        }
    }

    // Getters.
    let type_getter = w
        .lombok(annotations, "Getter")
        .map(|a| a.access("value"))
        .or_else(|| (data.is_some() || value.is_some()).then_some(Some("public ")));
    if !record {
        for field in &ty.fields {
            if field.name.starts_with('$') {
                continue;
            }
            let own = w.lombok(&field.annotations, "Getter");
            let access = match own {
                Some(a) => a.access("value"),
                None if field.has("static") => None,
                None => type_getter.flatten(),
            };
            let Some(access) = access else {
                continue;
            };
            let field_accessors = accessors.with(w.experimental(&field.annotations, "Accessors"));
            let Some(name) = field_accessors.getter(field) else {
                continue;
            };
            let is_static = if field.has("static") { "static " } else { "" };
            w.method(
                &name,
                0,
                format!("{access}{is_static}{} {name}() {{}}", field.ty),
            );
        }
    }

    // Setters.
    let type_setter = w
        .lombok(annotations, "Setter")
        .map(|a| a.access("value"))
        .or_else(|| data.is_some().then_some(Some("public ")));
    if !record && value.is_none() {
        for field in &ty.fields {
            if field.name.starts_with('$') || field.has("final") {
                continue;
            }
            let own = w.lombok(&field.annotations, "Setter");
            let access = match own {
                Some(a) => a.access("value"),
                None if field.has("static") => None,
                None => type_setter.flatten(),
            };
            let Some(access) = access else {
                continue;
            };
            let field_accessors = accessors.with(w.experimental(&field.annotations, "Accessors"));
            let Some(name) = field_accessors.setter(field) else {
                continue;
            };
            let is_static = if field.has("static") { "static " } else { "" };
            let returns = if field_accessors.chain && !field.has("static") {
                self_type.clone()
            } else {
                "void".to_string()
            };
            w.method(
                &name,
                1,
                format!(
                    "{access}{is_static}{returns} {name}({} {}) {{}}",
                    field.ty, field.name
                ),
            );
        }
    }

    // Withers.
    let type_with = w
        .lombok(annotations, "With")
        .or_else(|| w.experimental(annotations, "Wither"))
        .map(|a| a.access("value"));
    for field in &fields {
        let own = w
            .lombok(&field.annotations, "With")
            .or_else(|| w.experimental(&field.annotations, "Wither"));
        let access = match own {
            Some(a) => a.access("value"),
            None => type_with.flatten(),
        };
        let Some(access) = access else {
            continue;
        };
        let Some(property) = accessors.property(&field.name) else {
            continue;
        };
        let name = format!("with{}", capitalized(&property));
        w.method(
            &name,
            1,
            format!(
                "{access}{self_type} {name}({} {}) {{}}",
                field.ty, field.name
            ),
        );
    }

    // toString, equals and hashCode.
    if data.is_some() || value.is_some() || w.lombok(annotations, "ToString").is_some() {
        w.method("toString", 0, "public String toString() {}".to_string());
    }
    if data.is_some() || value.is_some() || w.lombok(annotations, "EqualsAndHashCode").is_some() {
        w.method(
            "equals",
            1,
            "public boolean equals(Object o) {}".to_string(),
        );
        w.method("hashCode", 0, "public int hashCode() {}".to_string());
        w.method(
            "canEqual",
            1,
            "protected boolean canEqual(Object other) {}".to_string(),
        );
    }

    // Constructors.
    let constructible = ty.kind == "class";
    let required: Vec<&FieldView> = fields
        .iter()
        .copied()
        .filter(|f| {
            (f.has("final") || value.is_some() || w.lombok(&f.annotations, "NonNull").is_some())
                && !f.initialized
        })
        .collect();
    let all: Vec<&FieldView> = fields
        .iter()
        .copied()
        .filter(|f| !(f.has("final") && f.initialized))
        .collect();
    let explicit = !ty.methods.iter().all(|m| !m.constructor);
    if constructible {
        if let Some(a) = w.lombok(annotations, "NoArgsConstructor") {
            w.constructor_from(a, &[]);
        }
        if let Some(a) = w.lombok(annotations, "RequiredArgsConstructor") {
            w.constructor_from(a, &required);
        }
        if let Some(a) = w.lombok(annotations, "AllArgsConstructor") {
            w.constructor_from(a, &all);
        }
        let named = [
            "NoArgsConstructor",
            "RequiredArgsConstructor",
            "AllArgsConstructor",
        ]
        .iter()
        .any(|n| w.lombok(annotations, n).is_some());
        // A builder makes its own constructor; @Data and @Value then make none.
        let builds = w.lombok(annotations, "Builder").is_some()
            || w.experimental(annotations, "SuperBuilder").is_some();
        if !explicit && !named && !builds {
            if let Some(a) = data {
                let synthetic = AnnotationView {
                    name: String::new(),
                    arguments: a
                        .string("staticConstructor")
                        .map(|n| BTreeMap::from([("staticName".to_string(), format!("\"{n}\""))]))
                        .unwrap_or_default(),
                };
                w.constructor_from(&synthetic, &required);
            } else if let Some(a) = value {
                let synthetic = AnnotationView {
                    name: String::new(),
                    arguments: a
                        .string("staticConstructor")
                        .map(|n| BTreeMap::from([("staticName".to_string(), format!("\"{n}\""))]))
                        .unwrap_or_default(),
                };
                w.constructor_from(&synthetic, &all);
            }
        }
    }

    // Builders.
    let builder = w
        .lombok(annotations, "Builder")
        .or_else(|| w.experimental(annotations, "SuperBuilder"));
    if let Some(builder) = builder
        && (constructible || record)
    {
        let class = builder
            .string("builderClassName")
            .unwrap_or_else(|| format!("{}Builder", w.simple()));
        let make = builder
            .string("builderMethodName")
            .unwrap_or_else(|| "builder".to_string());
        let build = builder
            .string("buildMethodName")
            .unwrap_or_else(|| "build".to_string());
        let prefix = builder.string("setterPrefix");
        let names = w.parameter_names();
        let builder_type = if names.is_empty() {
            class.clone()
        } else {
            format!("{class}<{}>", names.join(", "))
        };
        let generics = w.generic_declaration();
        w.method(
            &make,
            0,
            format!("public static {generics}{builder_type} {make}() {{}}"),
        );
        if builder.flag("toBuilder") == Some(true) {
            w.method(
                "toBuilder",
                0,
                format!("public {builder_type} toBuilder() {{}}"),
            );
        }
        let setter = |name: &str| match &prefix {
            Some(prefix) => format!("{prefix}{}", capitalized(name)),
            None => name.to_string(),
        };
        let mut inner = vec![format!("{class}() {{}}")];
        for field in &all {
            if let Some(singular) = w.lombok(&field.annotations, "Singular") {
                let single = singular.string("value").unwrap_or_else(|| {
                    field
                        .name
                        .strip_suffix('s')
                        .filter(|s| !s.is_empty())
                        .unwrap_or(&field.name)
                        .to_string()
                });
                let elements = element_types(&field.ty);
                let parameters = match elements.as_slice() {
                    [key, value] => format!("{key} {single}Key, {value} {single}Value"),
                    [element] => format!("{element} {single}"),
                    _ => format!("Object {single}"),
                };
                inner.push(format!(
                    "public {builder_type} {}({parameters}) {{}}",
                    setter(&single)
                ));
                inner.push(format!(
                    "public {builder_type} {}({} {}) {{}}",
                    setter(&field.name),
                    field.ty,
                    field.name
                ));
                inner.push(format!(
                    "public {builder_type} clear{}() {{}}",
                    capitalized(&field.name)
                ));
            } else {
                inner.push(format!(
                    "public {builder_type} {}({} {}) {{}}",
                    setter(&field.name),
                    field.ty,
                    field.name
                ));
            }
        }
        inner.push(format!("public {self_type} {build}() {{}}"));
        inner.push("public String toString() {}".to_string());
        if !ty.types.contains(&class) {
            let parameters = if ty.type_parameters.is_empty() {
                String::new()
            } else {
                format!("<{}>", ty.type_parameters.join(", "))
            };
            w.out.push(format!(
                "public static class {class}{parameters} {{\n{}\n}}",
                inner.join("\n")
            ));
        }
        if constructible && !explicit {
            w.constructor("", &all);
        }
    }

    // Field name constants.
    if let Some(constants) = w.experimental(annotations, "FieldNameConstants") {
        let inner = constants
            .string("innerTypeName")
            .unwrap_or_else(|| "Fields".to_string());
        if !ty.types.contains(&inner) {
            let lines: Vec<String> = fields
                .iter()
                .map(|f| format!("public static final String {} = \"{}\";", f.name, f.name))
                .collect();
            w.out.push(format!(
                "public static final class {inner} {{\n{}\n}}",
                lines.join("\n")
            ));
        }
    }

    (!w.out.is_empty()).then(|| w.out.join("\n"))
}

/// The members each type of `request` has from Lombok: `(type name, declarations)`.
pub fn members(request: &Request, config: &Config) -> Vec<(String, String)> {
    let names = Names {
        imports: &request.imports,
    };
    request
        .types
        .iter()
        .filter_map(|ty| write_type(ty, &names, config).map(|members| (ty.name.clone(), members)))
        .collect()
}

#[cfg(test)]
#[path = "members_test.rs"]
mod tests;
