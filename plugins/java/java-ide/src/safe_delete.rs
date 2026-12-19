//! Safe delete: a class, method, field, variable or parameter, after looking for its usages.
//!
//! Each usage outside what is deleted is a warning: the deletion goes ahead only once the user
//! has looked them over. A parameter is deleted through its method's signature, so that each
//! call loses its argument; a class alone in its file takes the file with it.

use devforge_java_syntax::kinds::{
    ANNOTATION_TYPE_DECL, CLASS_DECL, ENUM_DECL, INTERFACE_DECL, LOCAL_VAR_DECL, METHOD_DECL,
    PARAM, PARAM_LIST, RECORD_DECL, VARIABLE_DECLARATOR,
};
use devforge_syntax::SyntaxNode;

use super::inline::{Edits, conflict};
use super::rename::Renamed;
use super::signature::signature_of;
use super::{NewParameter, NewSignature, Place, Project, Rename, SourceFile, ident_at};

/// What a safe delete at an offset deletes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Deleting {
    Target {
        /// `class`, `method`, `field`, `variable` or `parameter`.
        kind: &'static str,
        name: String,
        /// How many usages there are outside what is deleted.
        usages: usize,
    },
    /// Why it cannot: a message key of the plugin.
    Problem(&'static str),
    Nothing,
}

/// What is deleted, and the node that declares it.
struct Deleted {
    kind: &'static str,
    name: String,
    declaration: Place,
    node: SyntaxNode,
    renamed: Renamed,
}

const TYPE_DECLS: [devforge_syntax::SyntaxKind; 5] = [
    CLASS_DECL,
    INTERFACE_DECL,
    ENUM_DECL,
    RECORD_DECL,
    ANNOTATION_TYPE_DECL,
];

impl Project {
    /// What deleting the name at `offset` (bytes) of `file` deletes, and how often it is used.
    pub fn prepare_safe_delete(&self, file: &SourceFile, offset: usize) -> Deleting {
        self.as_of(file, |project| match project.deleted(file, offset) {
            Ok(Some(deleted)) => Deleting::Target {
                kind: deleted.kind,
                name: deleted.name.clone(),
                usages: project.usages_outside(&deleted).len(),
            },
            Ok(None) => Deleting::Nothing,
            Err(problem) => Deleting::Problem(problem),
        })
    }

    /// The edits that delete the name at `offset`, each usage left a warning.
    pub fn safe_delete(&self, file: &SourceFile, offset: usize) -> Result<Rename, &'static str> {
        self.as_of(file, |project| {
            let deleted = project
                .deleted(file, offset)?
                .ok_or("java.safeDelete.nothing")?;
            let source = project
                .file(&deleted.declaration.path)
                .ok_or("java.safeDelete.nothing")?;
            let usages = project.usages_outside(&deleted);
            let mut out = if deleted.kind == "parameter" {
                project.without_parameter(&deleted)?
            } else {
                let mut edits = Edits::default();
                let alone = deleted.kind == "class"
                    && deleted.node.parent().is_some_and(|p| p.parent().is_none())
                    && source
                        .root
                        .children()
                        .filter(|c| TYPE_DECLS.contains(&c.kind()))
                        .count()
                        == 1;
                if !alone {
                    edits.remove_declaration(source, &deleted.node);
                }
                let mut out = edits.finish();
                if alone {
                    out.deleted.push(source.path.clone());
                }
                out
            };
            out.conflicts
                .retain(|c| c.key != "java.signature.removed-used");
            for usage in usages {
                out.conflicts.push(conflict(
                    "warning",
                    "java.safeDelete.used",
                    vec![("name", deleted.name.clone())],
                    Some(usage),
                ));
            }
            if let Renamed::Method(owner, at) = &deleted.renamed
                && let Ok(family) = self.method_family(owner, *at)
                && family.len() > 1
            {
                out.conflicts.push(conflict(
                    "warning",
                    "java.safeDelete.overrides",
                    vec![("name", deleted.name.clone())],
                    None,
                ));
            }
            Ok(out)
        })
    }

    /// What the name at `offset` declares or stands for, if it may be deleted.
    fn deleted(&self, file: &SourceFile, offset: usize) -> Result<Option<Deleted>, &'static str> {
        let Some((renamed, declaration)) = self.renamed(file, offset).map_err(|problem| {
            if problem == "java.rename.not-in-sources" {
                "java.safeDelete.not-in-sources"
            } else {
                problem
            }
        })?
        else {
            return Ok(None);
        };
        let source = self
            .file(&declaration.path)
            .ok_or("java.safeDelete.not-in-sources")?;
        let ident = ident_at(&source.root, declaration.start).ok_or("java.safeDelete.nothing")?;
        let name = ident.text().to_string();
        let named = ident.parent().parent().ok_or("java.safeDelete.nothing")?;
        let (kind, node) = match &renamed {
            Renamed::Class(_) if TYPE_DECLS.contains(&named.kind()) => ("class", named),
            Renamed::Method(..) if named.kind() == METHOD_DECL => ("method", named),
            Renamed::Field(_) if named.kind() == VARIABLE_DECLARATOR => ("field", named),
            Renamed::Local if named.kind() == VARIABLE_DECLARATOR => {
                let local = named.parent().is_some_and(|p| p.kind() == LOCAL_VAR_DECL);
                if !local {
                    return Err("java.safeDelete.cannot");
                }
                ("variable", named)
            }
            Renamed::Local if named.kind() == PARAM => {
                let method = named
                    .parent()
                    .filter(|p| p.kind() == PARAM_LIST)
                    .and_then(|p| p.parent())
                    .filter(|m| m.kind() == METHOD_DECL);
                if method.is_none() {
                    return Err("java.safeDelete.cannot");
                }
                ("parameter", named)
            }
            Renamed::Class(_) if named.kind() == devforge_java_syntax::kinds::CONSTRUCTOR_DECL => {
                return Err("java.safeDelete.constructor");
            }
            _ => return Err("java.safeDelete.cannot"),
        };
        Ok(Some(Deleted {
            kind,
            name,
            declaration,
            node,
            renamed,
        }))
    }

    /// The usages of `deleted` that are not inside it.
    fn usages_outside(&self, deleted: &Deleted) -> Vec<Place> {
        let Some(source) = self.file(&deleted.declaration.path) else {
            return Vec::new();
        };
        let range = deleted.node.text_range();
        // A parameter's usages are in its method's body: those count.
        let inside = |place: &Place| {
            place.path == deleted.declaration.path
                && usize::from(range.start()) <= place.start
                && place.end <= usize::from(range.end())
        };
        let mut found: Vec<Place> = self
            .usages_in(source, deleted.declaration.start)
            .into_iter()
            .filter(|place| !inside(place))
            .collect();
        if let Renamed::Method(owner, at) = &deleted.renamed
            && let Ok(family) = self.method_family(owner, *at)
        {
            // Declarations of the methods it overrides or that override it are not usages.
            let declared: Vec<Place> = family
                .iter()
                .filter_map(|(owner, method)| self.method_place(owner, method))
                .collect();
            found.retain(|place| !declared.contains(place));
        }
        found.sort_by(|a, b| (&a.path, a.start).cmp(&(&b.path, b.start)));
        found.dedup();
        found
    }

    /// A parameter deleted as its method's signature changes: each call loses its argument.
    fn without_parameter(&self, deleted: &Deleted) -> Result<Rename, &'static str> {
        let method = deleted
            .node
            .parent()
            .and_then(|list| list.parent())
            .ok_or("java.safeDelete.cannot")?;
        let index = deleted
            .node
            .parent()
            .into_iter()
            .flat_map(|list| {
                list.children()
                    .filter(|p| p.kind() == PARAM)
                    .collect::<Vec<_>>()
            })
            .position(|p| p == deleted.node)
            .ok_or("java.safeDelete.cannot")?;
        let signature = signature_of(&method, 1);
        let new = NewSignature {
            name: signature.name.clone(),
            return_type: signature.return_type.clone(),
            parameters: signature
                .parameters
                .iter()
                .enumerate()
                .filter(|(at, _)| *at != index)
                .map(|(at, p)| NewParameter {
                    name: p.name.clone(),
                    type_name: p.type_name.clone(),
                    from: Some(at),
                    default: String::new(),
                })
                .collect(),
        };
        let name = method
            .children()
            .find(|c| c.kind() == devforge_java_syntax::kinds::NAME)
            .ok_or("java.safeDelete.cannot")?;
        let source = self
            .file(&deleted.declaration.path)
            .ok_or("java.safeDelete.cannot")?;
        self.change_signature(source, usize::from(name.text_range().start()), &new)
    }
}

#[cfg(test)]
#[path = "safe_delete_test.rs"]
mod tests;
