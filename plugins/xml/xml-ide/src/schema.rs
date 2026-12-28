//! XML schemas (XSD): which elements, attributes and values a document may have where. Only what
//! the project's own files declare is known; where a schema leads elsewhere, anything goes.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use crate::tree::{self, Element};

/// The namespace of schemas themselves.
pub const XS: &str = "http://www.w3.org/2001/XMLSchema";
/// How deep types and groups may refer to each other.
const DEPTH: usize = 24;

/// One schema file.
#[derive(Debug)]
pub struct File {
    pub path: PathBuf,
    root: Option<Element>,
}

impl File {
    pub fn new(path: &Path, text: &str) -> Self {
        let root = tree::parse(text).filter(|root| root.uri == XS && root.name == "schema");
        Self {
            path: path.to_path_buf(),
            root,
        }
    }

    fn target(&self) -> &str {
        let root = self.root.as_ref();
        root.and_then(|root| root.attribute("targetNamespace"))
            .unwrap_or("")
    }
}

/// A declaration: its element in a schema file, and the namespace what it declares is of.
#[derive(Debug, Clone, Copy)]
pub struct Def<'a> {
    pub file: &'a File,
    pub node: &'a Element,
    target: &'a str,
}

impl<'a> Def<'a> {
    fn at(self, node: &'a Element) -> Self {
        Self { node, ..self }
    }

    fn children(self, name: &'static str) -> impl Iterator<Item = Self> {
        let all = self.node.children.iter();
        all.filter(move |c| c.uri == XS && c.name == name)
            .map(move |c| self.at(c))
    }

    fn child(self, name: &'static str) -> Option<Self> {
        self.children(name).next()
    }

    /// The name `written` in the schema stands for.
    fn resolve(self, written: &str) -> Name {
        let uri = tree::namespace(&self.node.scope, written);
        // A schema without a namespace takes that of the one that includes it.
        let uri = if uri.is_empty() && self.file.target().is_empty() {
            self.target
        } else {
            uri
        };
        (uri.to_string(), tree::split(written).1.to_string())
    }

    /// What its documentation says.
    pub fn about(self) -> String {
        let said = self.child("annotation").into_iter();
        let said: Vec<String> = said
            .flat_map(|a| a.children("documentation"))
            .map(|d| d.node.text.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|text| !text.is_empty())
            .collect();
        said.join("\n\n")
    }
}

/// A namespace and a name of it.
pub type Name = (String, String);

/// What may be written once or more.
#[derive(Debug, Clone)]
pub struct Particle<'a> {
    pub min: usize,
    pub max: usize,
    pub part: Part<'a>,
}

#[derive(Debug, Clone)]
pub enum Part<'a> {
    Element(Name, Def<'a>),
    Sequence(Vec<Particle<'a>>),
    Choice(Vec<Particle<'a>>),
    All(Vec<Particle<'a>>),
    /// An element of any name, of the namespaces given.
    Any(Wild),
}

/// The namespaces an element of any name may be of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wild {
    All,
    AllBut(String),
    Only(Vec<String>),
}

impl Wild {
    fn of(def: Def<'_>) -> Self {
        match def.node.attribute("namespace").map(str::trim) {
            None | Some("" | "##any") => Self::All,
            Some("##other") => Self::AllBut(def.target.to_string()),
            Some(listed) => {
                let listed = listed.split_whitespace().map(|one| match one {
                    "##targetNamespace" => def.target.to_string(),
                    "##local" => String::new(),
                    uri => uri.to_string(),
                });
                Self::Only(listed.collect())
            }
        }
    }

    pub fn accepts(&self, uri: &str) -> bool {
        match self {
            Self::All => true,
            // What is of no namespace is not of another.
            Self::AllBut(own) => own != uri && !uri.is_empty(),
            Self::Only(listed) => listed.iter().any(|one| one == uri),
        }
    }
}

/// The kinds of text that are told apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kind {
    #[default]
    Any,
    Boolean,
    Integer,
    Number,
}

/// What a text may be.
#[derive(Debug, Clone, Default)]
pub struct Simple<'a> {
    pub kind: Kind,
    /// The only values, when they are listed.
    pub values: Vec<(String, Def<'a>)>,
}

impl Simple<'_> {
    pub fn accepts(&self, value: &str) -> bool {
        let value = value.trim();
        // Filled in by a build, or by a framework.
        if value.contains("${") || value.contains("#{") {
            return true;
        }
        if !self.values.is_empty() {
            return self.values.iter().any(|(one, _)| one == value);
        }
        match self.kind {
            Kind::Any => true,
            Kind::Boolean => matches!(value, "true" | "false" | "0" | "1"),
            Kind::Integer => {
                let digits = value.strip_prefix(['+', '-']).unwrap_or(value);
                !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
            }
            Kind::Number => {
                matches!(value, "INF" | "-INF" | "NaN")
                    || (value.bytes().any(|b| b.is_ascii_digit()) && value.parse::<f64>().is_ok())
            }
        }
    }

    /// The values to offer.
    pub fn offered(&self) -> Vec<&str> {
        match self.kind {
            _ if !self.values.is_empty() => self.values.iter().map(|(v, _)| v.as_str()).collect(),
            Kind::Boolean => vec!["true", "false"],
            _ => Vec::new(),
        }
    }
}

/// An attribute an element may have.
#[derive(Debug, Clone)]
pub struct Attribute<'a> {
    pub name: Name,
    pub required: bool,
    pub simple: Simple<'a>,
    pub def: Def<'a>,
}

/// What an element may have.
#[derive(Debug, Clone, Default)]
pub struct Shape<'a> {
    pub content: Option<Particle<'a>>,
    pub mixed: bool,
    /// Nothing is known of it: anything goes.
    pub open: bool,
    /// What its text is, when it holds no elements.
    pub text: Option<Simple<'a>>,
    pub attributes: Vec<Attribute<'a>>,
    pub any_attribute: bool,
}

impl Shape<'_> {
    fn open() -> Self {
        Self {
            open: true,
            ..Self::default()
        }
    }

    /// Whether anything can stand between its tags.
    pub fn holds(&self) -> bool {
        self.open || self.mixed || self.text.is_some() || self.content.is_some()
    }
}

/// The schemas a document goes by.
#[derive(Debug, Default)]
pub struct Schema<'a> {
    elements: HashMap<Name, Def<'a>>,
    types: HashMap<Name, Def<'a>>,
    groups: HashMap<Name, Def<'a>>,
    attributes: HashMap<Name, Def<'a>>,
    attribute_groups: HashMap<Name, Def<'a>>,
    /// The elements that may stand for another.
    members: HashMap<Name, Vec<Name>>,
    shapes: RefCell<HashMap<*const Element, Rc<Shape<'a>>>>,
}

fn joined(from: &Path, location: &str) -> Option<PathBuf> {
    let mut found = from.parent()?.to_path_buf();
    for part in Path::new(location).components() {
        match part {
            Component::ParentDir => {
                found.pop();
            }
            Component::CurDir => {}
            other => found.push(other),
        }
    }
    Some(found)
}

/// The file `location` names in the file `from`, else the only one with its name.
fn located<'a>(files: &'a [Arc<File>], from: &Path, location: &str) -> Option<&'a File> {
    let path = joined(from, location);
    if let Some(found) = files.iter().find(|f| Some(&f.path) == path.as_ref()) {
        return Some(found);
    }
    let name = location
        .rsplit(['/', '\\'])
        .next()
        .filter(|n| !n.is_empty())?;
    let mut same = files.iter().filter(|f| f.path.ends_with(name));
    same.next()
        .filter(|_| same.next().is_none())
        .map(Arc::as_ref)
}

impl<'a> Schema<'a> {
    /// The schemas among `files` for the document at `path` whose root element has `attributes`
    /// (name and value) and whose elements are of the namespaces `uris`; none when it names
    /// none of them.
    pub fn of(
        files: &'a [Arc<File>],
        path: &Path,
        attributes: &[(&str, &str)],
        uris: &BTreeSet<&str>,
    ) -> Option<Self> {
        let given = |wanted: &str| {
            let found = attributes.iter().find(|(n, _)| tree::split(n).1 == wanted);
            found.map_or("", |(_, value)| *value)
        };
        let mut pending: Vec<(&'a File, &'a str)> = Vec::new();
        let mut from = |file: Option<&'a File>| pending.extend(file.map(|f| (f, f.target())));
        from(located(
            files,
            path,
            given("noNamespaceSchemaLocation").trim(),
        ));
        let pairs: Vec<&str> = given("schemaLocation").split_whitespace().collect();
        let mut placed = HashSet::new();
        for [uri, location] in pairs.as_chunks::<2>().0 {
            if let Some(file) = located(files, path, location).filter(|f| f.target() == *uri) {
                placed.insert(*uri);
                from(Some(file));
            }
        }
        for uri in uris
            .iter()
            .filter(|u| !u.is_empty() && !placed.contains(*u))
        {
            let of = |f: &&Arc<File>| f.root.is_some() && f.target() == *uri;
            files.iter().filter(of).for_each(|f| from(Some(f)));
        }
        Self::gather(files, pending)
    }

    /// The schema in the file at `path` with those it refers to.
    pub fn of_file(files: &'a [Arc<File>], path: &Path) -> Option<Self> {
        let file = files.iter().find(|f| f.path == path)?;
        Self::gather(files, vec![(file, file.target())])
    }

    fn gather(files: &'a [Arc<File>], mut pending: Vec<(&'a File, &'a str)>) -> Option<Self> {
        let mut schema = Self::default();
        let mut seen = HashSet::new();
        while let Some((file, target)) = pending.pop() {
            let Some(root) = &file.root else {
                continue;
            };
            if !seen.insert((file.path.as_path(), target)) {
                continue;
            }
            let def = Def {
                file,
                node: root,
                target,
            };
            for node in root.children.iter().filter(|c| c.uri == XS) {
                let location = node.attribute("schemaLocation");
                match node.name.as_str() {
                    "include" | "redefine" => {
                        let to = location.and_then(|l| located(files, &file.path, l));
                        pending.extend(to.map(|to| (to, target)));
                    }
                    "import" => {
                        let uri = node.attribute("namespace").unwrap_or("");
                        let to = location.and_then(|l| located(files, &file.path, l));
                        let of = |f: &&Arc<File>| f.root.is_some() && f.target() == uri;
                        let to = to.or_else(|| files.iter().find(of).map(Arc::as_ref));
                        pending.extend(to.map(|to| (to, to.target())));
                    }
                    _ => schema.declare(def.at(node)),
                }
            }
        }
        (!seen.is_empty()).then_some(schema)
    }

    fn declare(&mut self, def: Def<'a>) {
        let Some(name) = def.node.attribute("name") else {
            return;
        };
        let name = (def.target.to_string(), name.to_string());
        let all = match def.node.name.as_str() {
            "element" => {
                for head in def.node.attribute("substitutionGroup").into_iter() {
                    for head in head.split_whitespace() {
                        let members = self.members.entry(def.resolve(head)).or_default();
                        members.push(name.clone());
                    }
                }
                &mut self.elements
            }
            "complexType" | "simpleType" => &mut self.types,
            "group" => &mut self.groups,
            "attribute" => &mut self.attributes,
            "attributeGroup" => &mut self.attribute_groups,
            _ => return,
        };
        all.entry(name).or_insert(def);
    }

    /// The declaration of a root element.
    pub fn element(&self, name: &Name) -> Option<Def<'a>> {
        self.elements.get(name).copied()
    }

    /// What is declared as `name` for everyone: a `type`, an `element`, a `group`, an
    /// `attribute` or an `attributeGroup`.
    pub fn named(&self, kind: &str, name: &Name) -> Option<Def<'a>> {
        let all = match kind {
            "type" => &self.types,
            "element" => &self.elements,
            "group" => &self.groups,
            "attribute" => &self.attributes,
            "attributeGroup" => &self.attribute_groups,
            _ => return None,
        };
        all.get(name).copied()
    }

    /// The elements declared for everyone, by name.
    pub fn globals(&self) -> Vec<(Name, Def<'a>)> {
        let all = self.elements.iter();
        let all = all.filter(|(_, def)| def.node.attribute("abstract") != Some("true"));
        let mut all: Vec<_> = all.map(|(name, def)| (name.clone(), *def)).collect();
        all.sort_by(|(a, _), (b, _)| a.cmp(b));
        all
    }

    /// The declaration of the type of `def`.
    pub fn type_of(&self, def: Def<'a>) -> Option<Def<'a>> {
        let name = def.node.attribute("type")?;
        self.types.get(&def.resolve(name)).copied()
    }

    /// The elements that can be written where `name` is asked for.
    pub fn standing_for(&self, name: &Name, def: Def<'a>) -> Vec<(Name, Def<'a>)> {
        let mut found: Vec<(Name, Def<'a>)> = vec![(name.clone(), def)];
        // Only elements every document can name have others that stand for them.
        let global = self.elements.get(name);
        if global.is_some_and(|global| std::ptr::eq(global.node, def.node)) {
            let mut at = 0;
            while let Some((head, _)) = found.get(at) {
                for member in self.members.get(head).cloned().unwrap_or_default() {
                    if let (Some(def), false) = (
                        self.element(&member),
                        found.iter().any(|(known, _)| *known == member),
                    ) {
                        found.push((member, def));
                    }
                }
                at += 1;
            }
        }
        found.retain(|(_, def)| def.node.attribute("abstract") != Some("true"));
        found
    }

    /// The declaration of the child `name` of an element with `shape`.
    pub fn child(&self, shape: &Shape<'a>, name: &Name) -> Option<Def<'a>> {
        fn find<'a>(schema: &Schema<'a>, p: &Particle<'a>, name: &Name) -> Option<Def<'a>> {
            match &p.part {
                Part::Element(own, def) if own == name => Some(*def),
                Part::Element(own, def) => {
                    let all = schema.standing_for(own, *def).into_iter();
                    all.filter(|(one, _)| one == name).map(|(_, d)| d).next()
                }
                Part::Sequence(all) | Part::Choice(all) | Part::All(all) => {
                    all.iter().find_map(|p| find(schema, p, name))
                }
                Part::Any(_) => schema.element(name),
            }
        }
        match &shape.content {
            Some(content) => find(self, content, name),
            None => shape.open.then(|| self.element(name)).flatten(),
        }
    }

    /// What the element `def` declares may have.
    pub fn shape(&self, def: Def<'a>) -> Rc<Shape<'a>> {
        let key = std::ptr::from_ref(def.node);
        if let Some(known) = self.shapes.borrow().get(&key) {
            return Rc::clone(known);
        }
        let shape = Rc::new(self.shape_of(def, 0));
        self.shapes.borrow_mut().insert(key, Rc::clone(&shape));
        shape
    }

    /// What an element that names its type itself (`xsi:type`) may have.
    pub fn shape_of_type(&self, name: &Name) -> Option<Shape<'a>> {
        self.types.contains_key(name).then(|| self.typed(name, 0))
    }

    fn shape_of(&self, def: Def<'a>, depth: usize) -> Shape<'a> {
        if depth > DEPTH {
            return Shape::open();
        }
        if let Some(name) = def.node.attribute("type") {
            return self.typed(&def.resolve(name), depth);
        }
        if let Some(complex) = def.child("complexType") {
            return self.complex(complex, depth);
        }
        if let Some(simple) = def.child("simpleType") {
            return Shape {
                text: Some(self.simple(simple, depth)),
                ..Shape::default()
            };
        }
        // It is of the type of what it stands for.
        let head = def.node.attribute("substitutionGroup");
        let head = head.and_then(|name| self.element(&def.resolve(name)));
        head.map_or_else(Shape::open, |head| self.shape_of(head, depth + 1))
    }

    fn typed(&self, name: &Name, depth: usize) -> Shape<'a> {
        if name.0 == XS && name.1 != "anyType" {
            return Shape {
                text: Some(built_in(&name.1)),
                ..Shape::default()
            };
        }
        match self.types.get(name) {
            _ if depth > DEPTH => Shape::open(),
            Some(def) if def.node.name == "complexType" => self.complex(*def, depth + 1),
            Some(def) => Shape {
                text: Some(self.simple(*def, depth + 1)),
                ..Shape::default()
            },
            None => Shape::open(),
        }
    }

    fn complex(&self, def: Def<'a>, depth: usize) -> Shape<'a> {
        let mixed = |def: Def<'_>| def.node.attribute("mixed") == Some("true");
        let derived = |content: Def<'a>| {
            let extended = content.child("extension").map(|d| (d, true));
            extended.or_else(|| content.child("restriction").map(|d| (d, false)))
        };
        let content = def.child("complexContent").or(def.child("simpleContent"));
        let Some(content) = content else {
            let mut shape = Shape {
                content: self.content(def, depth),
                mixed: mixed(def),
                ..Shape::default()
            };
            self.attributes(def, &mut shape, depth);
            return shape;
        };
        let Some((own, extended)) = derived(content) else {
            return Shape::open();
        };
        let base = own.node.attribute("base").unwrap_or_default();
        let base = own.resolve(base);
        // Deriving from anything says nothing by itself.
        let anything = base.0 == XS && base.1 == "anyType";
        let mut shape = if anything {
            Shape::default()
        } else {
            self.typed(&base, depth + 1)
        };
        if shape.open {
            return shape;
        }
        if content.node.name == "simpleContent" {
            if !extended && own.child("enumeration").is_some() {
                shape.text = Some(self.restricted(own, depth));
            }
        } else {
            let added = self.content(own, depth);
            shape.mixed |= mixed(def) || mixed(content);
            shape.content = match (shape.content.take(), added) {
                (Some(base), Some(added)) if extended => {
                    Some(once(Part::Sequence(vec![base, added])))
                }
                (Some(base), None) if extended => Some(base),
                (_, added) => added,
            };
        }
        self.attributes(own, &mut shape, depth);
        shape
    }

    /// The elements the type, group or derivation `def` holds.
    fn content(&self, def: Def<'a>, depth: usize) -> Option<Particle<'a>> {
        let all = def.node.children.iter().filter(|c| c.uri == XS);
        all.map(|c| def.at(c))
            .find(|c| {
                matches!(
                    c.node.name.as_str(),
                    "sequence" | "choice" | "all" | "group"
                )
            })
            .map(|c| self.particle(c, depth + 1))
    }

    fn particle(&self, def: Def<'a>, depth: usize) -> Particle<'a> {
        let times = |name: &str| match def.node.attribute(name) {
            Some("unbounded") => usize::MAX,
            given => given.and_then(|n| n.parse().ok()).unwrap_or(1),
        };
        let (min, max) = (times("minOccurs"), times("maxOccurs"));
        let inside = || {
            let kinds = ["element", "group", "choice", "sequence", "all", "any"];
            let all = def.node.children.iter().filter(|c| c.uri == XS);
            all.filter(|c| kinds.contains(&c.name.as_str()))
                .map(|c| self.particle(def.at(c), depth + 1))
                .collect()
        };
        let unknown = Particle {
            min: 0,
            max: usize::MAX,
            part: Part::Any(Wild::All),
        };
        let part = match def.node.name.as_str() {
            _ if depth > DEPTH => return unknown,
            "element" => match def.node.attribute("ref") {
                Some(written) => {
                    let name = def.resolve(written);
                    match self.element(&name) {
                        Some(element) => Part::Element(name, element),
                        None => Part::Any(Wild::All),
                    }
                }
                None => {
                    let name = def.node.attribute("name").unwrap_or_default();
                    Part::Element(own_name(def, name, "elementFormDefault"), def)
                }
            },
            "sequence" => Part::Sequence(inside()),
            "choice" => Part::Choice(inside()),
            "all" => Part::All(inside()),
            "group" => {
                let name = def.node.attribute("ref").unwrap_or_default();
                let group = self.groups.get(&def.resolve(name));
                match group.map(|group| self.content(*group, depth + 1)) {
                    Some(Some(content)) => Part::Sequence(vec![content]),
                    Some(None) => Part::Sequence(Vec::new()),
                    None => return unknown,
                }
            }
            _ => Part::Any(Wild::of(def)),
        };
        Particle { min, max, part }
    }

    /// Adds to `shape` the attributes `def` gives, in place of those of the same name.
    fn attributes(&self, def: Def<'a>, shape: &mut Shape<'a>, depth: usize) {
        for node in def.node.children.iter().filter(|c| c.uri == XS) {
            let own = def.at(node);
            match node.name.as_str() {
                "anyAttribute" => shape.any_attribute = true,
                "attributeGroup" => {
                    let name = own.resolve(node.attribute("ref").unwrap_or_default());
                    match self.attribute_groups.get(&name) {
                        Some(group) if depth <= DEPTH => self.attributes(*group, shape, depth + 1),
                        _ => shape.any_attribute = true,
                    }
                }
                "attribute" => {
                    let (name, def) = match node.attribute("ref") {
                        Some(written) => {
                            let name = own.resolve(written);
                            let def = self.attributes.get(&name).copied().unwrap_or(own);
                            (name, def)
                        }
                        None => {
                            let name = node.attribute("name").unwrap_or_default();
                            (own_name(own, name, "attributeFormDefault"), own)
                        }
                    };
                    shape.attributes.retain(|known| known.name != name);
                    if node.attribute("use") != Some("prohibited") {
                        shape.attributes.push(Attribute {
                            name,
                            required: node.attribute("use") == Some("required"),
                            simple: self.simple_type(def, depth),
                            def,
                        });
                    }
                }
                _ => {}
            }
        }
    }

    /// The text of an attribute.
    fn simple_type(&self, def: Def<'a>, depth: usize) -> Simple<'a> {
        match def.node.attribute("type") {
            Some(name) => self.simple_named(&def.resolve(name), depth),
            None => def
                .child("simpleType")
                .map(|simple| self.simple(simple, depth + 1))
                .unwrap_or_default(),
        }
    }

    fn simple_named(&self, name: &Name, depth: usize) -> Simple<'a> {
        match self.types.get(name) {
            _ if name.0 == XS => built_in(&name.1),
            Some(def) if depth <= DEPTH => self.simple(*def, depth + 1),
            _ => Simple::default(),
        }
    }

    fn simple(&self, def: Def<'a>, depth: usize) -> Simple<'a> {
        if depth > DEPTH {
            return Simple::default();
        }
        if let Some(own) = def.child("restriction") {
            return self.restricted(own, depth);
        }
        let Some(union) = def.child("union") else {
            return Simple::default();
        };
        let named = union.node.attribute("memberTypes").unwrap_or_default();
        let named = named.split_whitespace();
        let named = named.map(|name| self.simple_named(&union.resolve(name), depth + 1));
        let own = union.children("simpleType");
        let members: Vec<_> = named
            .chain(own.map(|def| self.simple(def, depth + 1)))
            .collect();
        // What one member leaves open, all do.
        if members.iter().any(|one| one.values.is_empty()) {
            return Simple::default();
        }
        Simple {
            kind: Kind::Any,
            values: members.into_iter().flat_map(|one| one.values).collect(),
        }
    }

    fn restricted(&self, own: Def<'a>, depth: usize) -> Simple<'a> {
        let values: Vec<(String, Def<'a>)> = own
            .children("enumeration")
            .filter_map(|one| Some((one.node.attribute("value")?.trim().to_string(), one)))
            .collect();
        let mut base = match (own.node.attribute("base"), own.child("simpleType")) {
            (Some(name), _) => self.simple_named(&own.resolve(name), depth + 1),
            (None, Some(def)) => self.simple(def, depth + 1),
            (None, None) => Simple::default(),
        };
        if !values.is_empty() {
            base.values = values;
        }
        base
    }
}

fn once(part: Part<'_>) -> Particle<'_> {
    Particle {
        min: 1,
        max: 1,
        part,
    }
}

/// The name of what is declared inside a type: of the schema's namespace only when it says so.
fn own_name(def: Def<'_>, name: &str, default: &str) -> Name {
    let root = def.file.root.as_ref();
    let form = def.node.attribute("form");
    let form = form.or_else(|| root.and_then(|root| root.attribute(default)));
    let uri = if form == Some("qualified") {
        def.target
    } else {
        ""
    };
    (uri.to_string(), name.to_string())
}

fn built_in<'a>(name: &str) -> Simple<'a> {
    let kind = match name {
        "boolean" => Kind::Boolean,
        "decimal" | "float" | "double" => Kind::Number,
        "integer" | "long" | "int" | "short" | "byte" | "nonNegativeInteger"
        | "positiveInteger" | "nonPositiveInteger" | "negativeInteger" | "unsignedLong"
        | "unsignedInt" | "unsignedShort" | "unsignedByte" => Kind::Integer,
        _ => Kind::Any,
    };
    Simple {
        kind,
        values: Vec::new(),
    }
}
