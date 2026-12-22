//! The properties of the sources' classes, as MapStruct takes them, from the types the Java
//! plugin describes: fields, what getters read and setters write, and what builders and fluent
//! setters are named for.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;

use serde::Deserialize;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Annotation {
    pub name: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Variable {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: String,
    pub modifiers: Vec<String>,
    pub annotations: Vec<Annotation>,
    pub start: Option<usize>,
    pub end: Option<usize>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Method {
    pub name: String,
    pub modifiers: Vec<String>,
    pub return_type: String,
    pub parameters: Vec<Variable>,
    pub start: Option<usize>,
    pub end: Option<usize>,
}

/// A type of the sources, as the Java model describes it.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Type {
    pub name: String,
    pub path: PathBuf,
    pub supertypes: Vec<String>,
    pub fields: Vec<Variable>,
    pub methods: Vec<Method>,
}

/// Where something is declared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub path: PathBuf,
    pub start: usize,
    pub end: usize,
}

/// What a class has under a name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lookup {
    /// A property, the class it leads to and its declaration.
    Found {
        target: Option<String>,
        place: Option<Place>,
    },
    Missing,
    /// It, or a class above it, is not in the sources.
    Unknown,
}

/// The properties classes have.
pub trait Properties {
    fn property(&self, class: &str, name: &str) -> Lookup;
    /// The names of all known, declared order.
    fn names(&self, class: &str) -> Vec<String>;
}

/// The simple name of binary name `name`.
pub fn simple(name: &str) -> &str {
    name.rsplit(['.', '$']).next().unwrap_or(name)
}

/// The class of the type written `ty`.
pub fn class_of(ty: &str) -> String {
    ty.split('<').next().unwrap_or(ty).trim().to_string()
}

fn of_jdk(class: &str) -> bool {
    class.starts_with("java.") || !class.contains('.') && class.starts_with(char::is_lowercase)
}

/// Asks the Java plugin for the types with given names.
type Ask<'a> = dyn Fn(&str) -> Option<Type> + 'a;

/// The classes of the sources, each asked for once.
pub struct Classes<'a> {
    ask: Box<Ask<'a>>,
    known: RefCell<HashMap<String, Option<Type>>>,
}

impl std::fmt::Debug for Classes<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Classes")
            .field("known", &self.known)
            .finish_non_exhaustive()
    }
}

/// The property `method` reads or writes, and its type.
fn accessed(method: &Method) -> Option<(String, String)> {
    if method.modifiers.iter().any(|m| m == "static") {
        return None;
    }
    let after = |prefix: &str| {
        let mut chars = method.name.strip_prefix(prefix)?.chars();
        let first = chars.next().filter(|c| c.is_uppercase())?;
        Some(first.to_lowercase().chain(chars).collect::<String>())
    };
    match &method.parameters[..] {
        [] => after("get")
            .or_else(|| after("is"))
            .map(|name| (name, method.return_type.clone())),
        [value] => after("set")
            .or_else(|| {
                // A fluent setter answers its class.
                (method.return_type != "void" && method.name != "equals")
                    .then(|| method.name.clone())
            })
            .map(|name| (name, value.ty.clone())),
        _ => None,
    }
}

impl<'a> Classes<'a> {
    pub fn new(ask: impl Fn(&str) -> Option<Type> + 'a) -> Self {
        Self {
            ask: Box::new(ask),
            known: RefCell::default(),
        }
    }

    pub fn class(&self, name: &str) -> Option<Type> {
        if let Some(known) = self.known.borrow().get(name) {
            return known.clone();
        }
        let found = (self.ask)(name);
        self.known
            .borrow_mut()
            .insert(name.to_string(), found.clone());
        found
    }

    /// `class` and what is above it in the sources, and whether something above it is not.
    fn line(&self, class: &str) -> Option<(Vec<Type>, bool)> {
        let own = self.class(class)?;
        let mut all = vec![own.clone()];
        let mut partly = false;
        for above in own.supertypes.iter().filter(|s| !of_jdk(s)) {
            match self.class(above) {
                Some(ty) => all.push(ty),
                None => partly = true,
            }
        }
        Some((all, partly))
    }
}

impl Properties for Classes<'_> {
    fn property(&self, class: &str, name: &str) -> Lookup {
        // Such as a `Map`, whose keys may be names.
        if of_jdk(class) {
            return Lookup::Unknown;
        }
        let Some((line, partly)) = self.line(class) else {
            return Lookup::Unknown;
        };
        let place = |ty: &Type, start: Option<usize>, end: Option<usize>| {
            start.map(|start| Place {
                path: ty.path.clone(),
                start,
                end: end.unwrap_or(start),
            })
        };
        for ty in &line {
            if let Some(field) = ty
                .fields
                .iter()
                .find(|f| f.name == name && !f.modifiers.iter().any(|m| m == "static"))
            {
                return Lookup::Found {
                    target: Some(class_of(&field.ty)),
                    place: place(ty, field.start, field.end),
                };
            }
        }
        for ty in &line {
            for method in &ty.methods {
                if let Some((_, leads)) = accessed(method).filter(|(of, _)| of == name) {
                    return Lookup::Found {
                        target: Some(class_of(&leads)),
                        place: place(ty, method.start, method.end),
                    };
                }
            }
        }
        if partly {
            Lookup::Unknown
        } else {
            Lookup::Missing
        }
    }

    fn names(&self, class: &str) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for ty in self.line(class).map(|(line, _)| line).unwrap_or_default() {
            let fields = ty
                .fields
                .iter()
                .filter(|f| !f.modifiers.iter().any(|m| m == "static"))
                .map(|f| f.name.clone());
            // Accessors only: a method with one parameter need not be a fluent setter.
            let accessors = ty
                .methods
                .iter()
                .filter(|m| ["get", "is", "set"].iter().any(|p| m.name.starts_with(p)))
                .filter_map(accessed)
                .map(|(name, _)| name);
            for name in fields.chain(accessors) {
                if !names.contains(&name) {
                    names.push(name);
                }
            }
        }
        names
    }
}

#[cfg(test)]
#[path = "classes_test.rs"]
pub(crate) mod tests;
