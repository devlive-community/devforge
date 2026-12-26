//! What names stand for, and the types of expressions as far as declarations say.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::file::{Decl, File, Kind, TokenKind};

/// What everything that can be gone through is, and what that of a dictionary holds.
const EACH: &str = "System.Collections.Generic.IEnumerable";
const PAIR: &str = "global::System.Collections.Generic.KeyValuePair";
/// How far a type is followed through what gives it.
const DEPTH: usize = 12;

/// A declaration and the file it is in.
#[derive(Debug, Clone)]
pub struct Found {
    pub file: Arc<File>,
    pub index: usize,
}

impl Found {
    pub fn decl(&self) -> &Decl {
        &self.file.decls[self.index]
    }

    pub fn name(&self) -> &str {
        self.file.name(self.decl())
    }

    fn same(&self, other: &Self) -> bool {
        self.index == other.index && Arc::ptr_eq(&self.file, &other.file)
    }
}

/// The type of an expression: as written at `at` in `file`.
#[derive(Debug, Clone)]
pub struct Type {
    pub text: String,
    pub file: Arc<File>,
    pub at: usize,
    /// The expression names the type itself: what follows belongs to it, not to an object.
    pub named: bool,
}

/// The files a request is answered from; the one it is about is the first.
#[derive(Debug)]
pub struct World {
    pub files: Vec<Arc<File>>,
    /// The types and functions by their whole names; a type may be declared in parts.
    known: HashMap<String, Vec<Found>>,
    /// The namespaces whose types are known in every file.
    spaces: Vec<String>,
    /// What is called on objects of types it is not a member of.
    extensions: Vec<Found>,
}

fn whole(class: &Found) -> String {
    class.decl().full.clone()
}

/// `text` without what is around one type: `?Shop`, `Shop|null`, `Shop?`.
fn single(text: &str) -> &str {
    let mut depth = 0;
    let mut start = 0;
    let mut parts = Vec::new();
    for (at, c) in text.char_indices() {
        match c {
            '<' | '(' | '[' => depth += 1,
            '>' | ')' | ']' => depth -= 1,
            '|' | '&' if depth == 0 => {
                parts.push(&text[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    parts.push(&text[start..]);
    let parts = parts.into_iter().map(|part| {
        let part = part.trim().trim_start_matches(['?', '(']);
        part.trim_end_matches([')', '?']).trim()
    });
    let says = |part: &&str| !matches!(*part, "null" | "false" | "");
    parts.into_iter().find(says).unwrap_or_default()
}

/// The parts of `Map<K, V>` between the angle brackets.
fn arguments(text: &str) -> Vec<&str> {
    let Some((_, inner)) = text.split_once('<') else {
        return Vec::new();
    };
    let inner = inner.trim_end().strip_suffix('>').unwrap_or(inner);
    let mut depth = 0;
    let mut start = 0;
    let mut parts = Vec::new();
    for (at, c) in inner.char_indices() {
        match c {
            '<' | '(' | '[' => depth += 1,
            '>' | ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(inner[start..at].trim());
                start = at + 1;
            }
            _ => {}
        }
    }
    parts.push(inner[start..].trim());
    parts
}

/// The type of one of what a `text` holds: `Shop` of `Shop[]` and `List<Shop>`.
pub fn element(text: &str) -> Option<String> {
    let text = single(text);
    if let Some(held) = text.strip_suffix("[]") {
        return Some(held.to_string());
    }
    arguments(text).last().map(|held| (*held).to_string())
}

/// What waiting for a `text` gives.
fn awaited(text: &str) -> String {
    let text = single(text);
    let name = text.split('<').next().unwrap_or(text);
    match arguments(text).first() {
        Some(inner) if name.ends_with("Task") => (*inner).to_string(),
        _ => text.to_string(),
    }
}

/// The name of the class `text` says, without its arguments.
fn plain(text: &str) -> Option<&str> {
    let text = single(text);
    if text.ends_with(']') {
        return None;
    }
    let name = text.split('<').next().unwrap_or(text).trim();
    Some(name).filter(|name| !name.is_empty())
}

impl World {
    pub fn new(files: Vec<Arc<File>>) -> Self {
        let mut known: HashMap<String, Vec<Found>> = HashMap::new();
        let mut extensions = Vec::new();
        for file in &files {
            for (index, decl) in file.decls.iter().enumerate() {
                if decl.extends.is_some() {
                    let file = Arc::clone(file);
                    extensions.push(Found { file, index });
                }
                if decl.kind.is_type() || decl.kind == Kind::Function {
                    let file = Arc::clone(file);
                    let found = Found { file, index };
                    known.entry(decl.full.clone()).or_default().push(found);
                }
            }
        }
        Self {
            files,
            known,
            spaces: Vec::new(),
            extensions,
        }
    }

    /// With the namespaces whose types need no import.
    pub fn with_spaces(mut self, spaces: Vec<String>) -> Self {
        self.spaces = spaces;
        self
    }

    pub fn current(&self) -> &Arc<File> {
        &self.files[0]
    }

    /// The types and functions with their whole names.
    pub fn all(&self) -> impl Iterator<Item = &Found> {
        self.known.values().filter_map(|parts| parts.first())
    }

    fn named(&self, full: &str, types: bool) -> Option<&Found> {
        let parts = self.known.get(full)?;
        parts.iter().find(|f| f.decl().kind.is_type() == types)
    }

    /// The type or function `name` stands for at `at` of `file`.
    pub fn resolve(&self, file: &File, at: usize, name: &str, types: bool) -> Option<&Found> {
        let sign = file.dialect.separator;
        let mut aliases = file.dialect.aliases.iter();
        if let Some((_, full)) = aliases.find(|(alias, _)| types && *alias == name) {
            return self.named(full, true);
        }
        if let Some(absolute) = name.strip_prefix(sign).or(name.strip_prefix("global::")) {
            return self.named(absolute, types);
        }
        let (first, rest) = name
            .split_once(sign)
            .map_or((name, None), |(first, rest)| (first, Some(rest)));
        let aliased = |import: &&crate::Import| import.alias.as_deref() == Some(first);
        if let Some(import) = file.imports.iter().find(aliased) {
            let full = match rest {
                Some(rest) => format!("{}{sign}{rest}", import.full),
                None => import.full.clone(),
            };
            if let Some(found) = self.named(&full, types) {
                return Some(found);
            }
        }
        // In the types around, then in the namespaces around.
        let mut around = file.around(at, |decl| decl.kind.is_type());
        while let Some(index) = around {
            let decl = &file.decls[index];
            if let Some(found) = self.named(&format!("{}{sign}{name}", decl.full), types) {
                return Some(found);
            }
            around = decl.parent;
        }
        let mut scope = file.namespace(at);
        loop {
            let full = if scope.is_empty() {
                name.to_string()
            } else {
                format!("{scope}{sign}{name}")
            };
            if let Some(found) = self.named(&full, types) {
                return Some(found);
            }
            if scope.is_empty() {
                break;
            }
            scope = scope.rsplit_once(sign).map_or("", |(outer, _)| outer);
        }
        let mut all = file.imports.iter().filter(|import| import.alias.is_none());
        all.find_map(|import| self.named(&format!("{}{sign}{name}", import.full), types))
            .or_else(|| {
                let spaces = self.spaces.iter().filter(|_| !file.builtin);
                let mut names = spaces.map(|space| format!("{space}{sign}{name}"));
                names.find_map(|full| self.named(&full, types))
            })
    }

    /// The class `ty` is.
    pub fn class_of(&self, ty: &Type) -> Option<Found> {
        let dialect = ty.file.dialect;
        let array = single(&ty.text).ends_with(']').then_some("[]");
        let name = array.or_else(|| plain(&ty.text))?;
        if name == dialect.this || dialect.own.contains(&name) {
            let index = ty.file.around(ty.at, |decl| decl.kind.is_type())?;
            let file = Arc::clone(&ty.file);
            return Some(Found { file, index });
        }
        if name == dialect.base {
            let index = ty.file.around(ty.at, |decl| decl.kind.is_type())?;
            let own = &ty.file.decls[index];
            let mut bases = own.bases.iter();
            return bases
                .find_map(|base| self.resolve(&ty.file, own.span.start, plain(base)?, true))
                .cloned();
        }
        self.resolve(&ty.file, ty.at, name, true).cloned()
    }

    /// The members of `class` and of what it extends, its own first; one that is declared again
    /// is there once.
    pub fn members(&self, class: &Found) -> Vec<Found> {
        let mut names = HashSet::new();
        let mut members = Vec::new();
        for (place, next) in self.lineage(class).iter().enumerate() {
            for part in self.parts(next) {
                let own = part.file.decls.iter().enumerate();
                for (index, decl) in own.filter(|(_, d)| d.parent == Some(part.index)) {
                    let inherited = place > 0;
                    let name = part.file.name(decl);
                    if name.is_empty() || inherited && decl.hidden {
                        continue;
                    }
                    let as_name = decl.kind.is_called();
                    // One written several times for several arguments is one name.
                    if names.insert((name.to_string(), as_name)) || !inherited {
                        let file = Arc::clone(&part.file);
                        members.push(Found { file, index });
                    }
                }
            }
        }
        members
    }

    /// Where `class` is declared; in several places when in parts.
    fn parts(&self, class: &Found) -> Vec<Found> {
        let known = self.known.get(&class.decl().full);
        let parts = known.into_iter().flatten();
        let parts: Vec<Found> = parts
            .filter(|part| part.decl().kind.is_type())
            .cloned()
            .collect();
        if parts.is_empty() {
            vec![class.clone()]
        } else {
            parts
        }
    }

    /// `class` and all it extends, implements and uses, the nearest first.
    pub fn lineage(&self, class: &Found) -> Vec<Found> {
        let mut seen: Vec<Found> = Vec::new();
        let mut pending = std::collections::VecDeque::from([class.clone()]);
        while let Some(next) = pending.pop_front() {
            if seen.iter().any(|known| known.same(&next)) {
                continue;
            }
            for part in self.parts(&next) {
                let at = part.decl().span.start;
                for base in &part.decl().bases {
                    let found = plain(base).and_then(|b| self.resolve(&part.file, at, b, true));
                    pending.extend(found.cloned());
                }
            }
            seen.push(next);
        }
        seen
    }

    /// What is called on `on` without being a member of its type, where its namespace is known.
    pub fn extensions(&self, on: &Type) -> Vec<Found> {
        let Some(class) = self.class_of(on).filter(|_| !on.named) else {
            return Vec::new();
        };
        let mut fits: Vec<String> = self.lineage(&class).iter().map(whole).collect();
        if single(&on.text).ends_with(']') {
            fits.push(EACH.into());
        }
        let file = self.current();
        let known = |space: &str| {
            file.imports
                .iter()
                .any(|i| i.alias.is_none() && i.full == space)
                || self.spaces.iter().any(|known| known == space)
                || file.namespaces.iter().any(|(_, own)| {
                    own == space || own.starts_with(&format!("{space}{}", file.dialect.separator))
                })
        };
        let of = self.extensions.iter().filter(|found| {
            let decl = found.decl();
            let owner = decl
                .parent
                .map_or("", |parent| &found.file.decls[parent].full);
            let space = owner
                .rsplit_once(file.dialect.separator)
                .map_or("", |(s, _)| s);
            let Some(text) = decl
                .extends
                .clone()
                .filter(|_| space.is_empty() || known(space))
            else {
                return false;
            };
            // Of any type at all.
            if decl.generics.contains(&text) {
                return true;
            }
            let ty = Type {
                text,
                file: Arc::clone(&found.file),
                at: decl.span.start,
                named: false,
            };
            self.class_of(&ty)
                .is_some_and(|class| fits.contains(&whole(&class)))
        });
        of.cloned().collect()
    }

    /// The type of one of what a `ty` holds.
    pub fn held(&self, ty: &Type) -> Option<Type> {
        let text = single(&ty.text);
        let inner = arguments(text);
        let full = self.class_of(ty).map(|class| class.decl().full.clone());
        let pairs = inner.len() == 2 && full.is_some_and(|full| full.ends_with("Dictionary"));
        let text = if pairs {
            format!("{PAIR}<{}>", inner.join(", "))
        } else {
            element(text)?
        };
        Some(Type { text, ..ty.clone() })
    }

    /// `text`, written where `ty` is, so that it means the same everywhere.
    fn anywhere(&self, ty: &Type, text: &str) -> String {
        let mut out = String::new();
        let mut rest = text;
        let part = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | ':');
        while let Some(start) = rest.find(part) {
            out.push_str(&rest[..start]);
            rest = &rest[start..];
            let (name, after) = rest.split_at(rest.find(|c| !part(c)).unwrap_or(rest.len()));
            match self.resolve(&ty.file, ty.at, name, true) {
                Some(found) => out.push_str(&format!("global::{}", found.decl().full)),
                None => out.push_str(name),
            }
            rest = after;
        }
        out + rest
    }

    /// `given` with the types that stand for the names in it, where `member` was named on `on`.
    fn with_types(&self, on: &Type, member: &Found, given: Type, called: &[String]) -> Type {
        let decl = member.decl();
        let owner = decl.parent.map(|parent| &member.file.decls[parent]);
        let none = Vec::new();
        let names = owner.map_or(&none, |owner| &owner.generics);
        let mut known: Vec<(&str, String)> = Vec::new();
        if let Some(extended) = &decl.extends {
            let one = arguments(extended);
            if decl.generics.contains(extended) {
                known.push((extended, self.anywhere(on, &on.text)));
            } else if let ([name], Some(held)) = (one.as_slice(), self.held(on)) {
                known.push((name, self.anywhere(on, &held.text)));
            }
        } else {
            let types = arguments(single(&on.text));
            // What it inherits is written with the names of another type; one is one.
            if types.len() == names.len() {
                let types = types.into_iter().map(|ty| self.anywhere(on, ty));
                known.extend(names.iter().map(String::as_str).zip(types));
            }
        }
        if decl.generics.len() == called.len() {
            let types = called.iter().cloned();
            known.extend(decl.generics.iter().map(String::as_str).zip(types));
        }
        if known.is_empty() {
            return given;
        }
        let word = |c: char| c.is_alphanumeric() || c == '_';
        let mut text = String::new();
        let mut rest = given.text.as_str();
        while let Some(start) = rest.find(word) {
            text.push_str(&rest[..start]);
            rest = &rest[start..];
            let (name, after) = rest.split_at(rest.find(|c| !word(c)).unwrap_or(rest.len()));
            let known = known.iter().find(|(known, _)| *known == name);
            text.push_str(known.map_or(name, |(_, ty)| ty));
            rest = after;
        }
        text.push_str(rest);
        Type { text, ..given }
    }

    /// The types written in a call: `Order` of `Get<Order>()`, whose name is token `name`.
    fn written(&self, file: &Arc<File>, name: usize) -> Vec<String> {
        let Some(end) = Some(name + 1)
            .filter(|open| file.at(*open) == "<")
            .and_then(|open| file.generic(open))
        else {
            return Vec::new();
        };
        let text: String = (name..end).map(|at| file.at(at)).collect();
        let here = Type {
            text: String::new(),
            file: Arc::clone(file),
            at: file.span(name).start,
            named: false,
        };
        let types = arguments(&text).into_iter();
        types.map(|ty| self.anywhere(&here, ty)).collect()
    }

    pub fn member(&self, class: &Found, name: &str, called: bool) -> Option<Found> {
        let members = self.members(class);
        let named = |found: &&Found| found.name().trim_start_matches('$') == name;
        let fits = |found: &&Found| named(found) && found.decl().kind.is_called() == called;
        members
            .iter()
            .find(fits)
            .or_else(|| members.iter().find(named))
            .cloned()
    }

    /// The type a declaration gives.
    fn given(&self, found: &Found) -> Option<Type> {
        let decl = found.decl();
        let text = match decl.kind {
            Kind::Case => {
                let parent = &found.file.decls[decl.parent?];
                found.file.name(parent).to_string()
            }
            Kind::Constructor => found.file.dialect.own.first()?.to_string(),
            _ => decl.ty.clone()?,
        };
        let file = Arc::clone(&found.file);
        let at = decl.span.start;
        Some(Type {
            text,
            file,
            at,
            named: false,
        })
    }

    /// The type of the variable `name` at `offset`.
    pub fn local(&self, file: &Arc<File>, name: &str, offset: usize, depth: usize) -> Option<Type> {
        let known = file.locals.iter().filter(|local| {
            local.scope.touches(offset)
                && local.name.start <= offset
                && local.name.of(&file.text) == name
        });
        // The nearest before it that says something.
        let mut known: Vec<_> = known.collect();
        known.sort_by_key(|local| std::cmp::Reverse(local.name.start));
        known.into_iter().find_map(|local| {
            let mut ty = match (&local.ty, local.value) {
                (Some(text), _) => Type {
                    text: text.clone(),
                    file: Arc::clone(file),
                    at: local.name.start,
                    named: false,
                },
                (None, Some(value)) => self.type_of(file, value, depth + 1)?,
                (None, None) => return None,
            };
            if local.element {
                ty = self.held(&ty)?;
            }
            Some(ty)
        })
    }

    /// The type of the expression whose last token is `last`.
    pub fn type_of(&self, file: &Arc<File>, last: usize, depth: usize) -> Option<Type> {
        if depth > DEPTH {
            return None;
        }
        let dialect = file.dialect;
        let at = file.span(last).start;
        let here = |text: &str, named: bool| Type {
            text: text.to_string(),
            file: Arc::clone(file),
            at,
            named,
        };
        let word = file.at(last);
        match file.kind(last)? {
            TokenKind::Number => None,
            TokenKind::Text => Some(here("string", false)),
            TokenKind::Variable if word == dialect.this => Some(here(word, false)),
            TokenKind::Variable => match self.receiver(file, last) {
                Some(before) => self.of_member(file, before, last, false, depth),
                None => self.local(file, word, at, depth),
            },
            TokenKind::Word => self.of_word(file, last, false, depth),
            // `List<Order>`.
            TokenKind::Sign if word == ">" => {
                let name = self.called(file, last)?;
                self.of_word(file, name, false, depth)
            }
            TokenKind::Sign => {
                let pair = file.pairs[last].filter(|pair| *pair < last)?;
                let before = pair.checked_sub(1);
                match word {
                    ")" => {
                        if let Some(name) = before.and_then(|b| self.called(file, b)) {
                            return self.of_word(file, name, true, depth);
                        }
                        // In parentheses: a new object, or any expression.
                        self.type_of(file, last.checked_sub(1)?, depth + 1)
                    }
                    "}" => self.type_of(file, before?, depth + 1),
                    "]" => {
                        let ty = self.type_of(file, before?, depth + 1)?;
                        let text = element(&ty.text)?;
                        Some(Type { text, ..ty })
                    }
                    _ => None,
                }
            }
        }
    }

    /// The name before the arguments of a call, whose last token is `before`.
    fn called(&self, file: &File, before: usize) -> Option<usize> {
        let mut at = before;
        if file.at(at) == ">" {
            let mut depth = 0;
            loop {
                match file.at(at) {
                    ">" => depth += 1,
                    "<" => depth -= 1,
                    ";" | "{" | "}" => return None,
                    _ => {}
                }
                at = at.checked_sub(1)?;
                if depth == 0 {
                    break;
                }
            }
        }
        let named = file.is_word(at) && !file.dialect.keywords.contains(&file.at(at));
        let own = file.dialect.own.contains(&file.at(at)) || file.at(at) == file.dialect.base;
        (named || own).then_some(at)
    }

    /// The last token of what the member `name` belongs to.
    pub fn receiver(&self, file: &File, name: usize) -> Option<usize> {
        let sign = file.at(name.checked_sub(1)?);
        let dialect = file.dialect;
        let is = dialect.on_object.contains(&sign) || dialect.on_type.contains(&sign);
        is.then(|| name.checked_sub(2)).flatten()
    }

    /// What `name` is on `on`: a member, or what is called like one.
    pub fn on(&self, on: &Type, name: &str, called: bool) -> Option<Found> {
        let class = self.class_of(on)?;
        let name = name.trim_start_matches('$');
        self.member(&class, name, called).or_else(|| {
            let named = |found: &Found| found.name() == name;
            self.extensions(on).into_iter().find(named)
        })
    }

    fn of_member(
        &self,
        file: &Arc<File>,
        before: usize,
        name: usize,
        called: bool,
        depth: usize,
    ) -> Option<Type> {
        let on = self.type_of(file, before, depth + 1)?;
        let member = self.on(&on, file.at(name), called)?;
        let given = self.given(&member)?;
        let given = self.with_types(&on, &member, given, &self.written(file, name));
        let dialect = given.file.dialect;
        // `static` is what the call was made on.
        let own = plain(&given.text).is_some_and(|t| t == dialect.this || dialect.own.contains(&t));
        Some(if own {
            Type { named: false, ..on }
        } else {
            given
        })
    }

    /// What the name at `name` gives, or a call of it.
    fn of_word(&self, file: &Arc<File>, name: usize, called: bool, depth: usize) -> Option<Type> {
        let at = file.span(name).start;
        let here = |text: String, named: bool| Type {
            text,
            file: Arc::clone(file),
            at,
            named,
        };
        let whole_type = |start: usize| {
            let end = Some(name + 1).filter(|open| file.at(*open) == "<");
            let end = end.and_then(|open| file.generic(open)).unwrap_or(name + 1);
            (start..end).map(|at| file.at(at)).collect::<String>()
        };
        // The whole of a name with several parts, and what is before it.
        let mut start = name;
        while start >= 2 && file.at(start - 1) == file.dialect.separator && file.is_word(start - 2)
        {
            start -= 2;
        }
        let whole = || (start..=name).map(|at| file.at(at)).collect::<String>();
        let before = start.checked_sub(1).map_or("", |at| file.at(at));
        if matches!(before, "new" | "as") {
            return Some(here(whole_type(start), false));
        }
        let mut found = match self.receiver(file, name) {
            Some(receiver) => self
                .of_member(file, receiver, name, called, depth)
                .or_else(|| {
                    // A type by its whole name.
                    let whole = whole();
                    self.resolve(file, at, &whole, true)?;
                    Some(here(whole, true))
                }),
            None => self.of_bare(file, name, called, depth),
        }?;
        if before == "await" {
            found.text = awaited(&found.text);
        }
        Some(found)
    }

    fn of_bare(&self, file: &Arc<File>, name: usize, called: bool, depth: usize) -> Option<Type> {
        let dialect = file.dialect;
        let word = file.at(name);
        let at = file.span(name).start;
        let here = |named: bool| Type {
            text: word.to_string(),
            file: Arc::clone(file),
            at,
            named,
        };
        if word == dialect.this {
            return Some(here(false));
        }
        if dialect.own.contains(&word) || word == dialect.base {
            return Some(here(true));
        }
        if !called && let Some(ty) = self.local(file, word, at, depth) {
            return Some(ty);
        }
        if let Some(found) = self.bare(file, name, called)
            && !found.decl().kind.is_type()
        {
            return self.given(&found);
        }
        let known = self.resolve(file, at, word, true).is_some();
        (known || dialect.scalars.contains(&word)).then(|| here(true))
    }

    /// What a name with nothing before it stands for: a member of a type around, a function or
    /// a type.
    pub fn bare(&self, file: &Arc<File>, name: usize, called: bool) -> Option<Found> {
        let word = file.at(name);
        let at = file.span(name).start;
        if file.dialect.bare_members {
            let mut around = file.around(at, |decl| decl.kind.is_type());
            while let Some(index) = around {
                let file = Arc::clone(file);
                let class = Found { file, index };
                around = class.decl().parent;
                if let Some(member) = self.member(&class, word, called) {
                    return Some(member);
                }
            }
        }
        if called && let Some(function) = self.resolve(file, at, word, false) {
            return Some(function.clone());
        }
        self.resolve(file, at, word, true).cloned()
    }
}
