//! The item tree of a file: its declarations, bodies left out, in arenas addressed by ids.
//!
//! It is made from the file's source stub (`java-stubs`), so it reads names, types and
//! modifiers the way stubs do; what a broken file lacks is left out or an unknown type. Each
//! item keeps the [`AstId`] of its declaration instead of where it is in the text, so the tree
//! is equal for two texts that declare the same things, whatever their bodies.

use std::ops::Index;

use devforge_java_stubs::{
    Annotation, AnnotationValue, ExportsStub, FieldStub, FileStub, MethodStub, Modifiers,
    ParameterStub, RequiresStub, TypeKind, TypeParameter, TypeRef, TypeStub, source_stub,
};
use devforge_syntax::SyntaxNode;

use crate::ast_id::{AstId, AstIdMap};

macro_rules! id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(pub u32);

        impl $name {
            fn index(self) -> usize {
                usize::try_from(self.0).unwrap_or(usize::MAX)
            }
        }
    };
}

id!(
    /// A type of an item tree.
    TypeId
);
id!(
    /// A field of an item tree (an enum constant is one).
    FieldId
);
id!(
    /// A method or constructor of an item tree.
    MethodId
);
id!(
    /// A record component of an item tree.
    ComponentId
);

/// What a file declares.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ItemTree {
    /// Dotted; none for the unnamed package.
    pub package: Option<String>,
    pub package_annotations: Vec<Annotation>,
    pub imports: Vec<Import>,
    pub module: Option<Module>,
    /// The top-level types.
    pub top_level: Vec<TypeId>,
    types: Vec<TypeItem>,
    fields: Vec<FieldItem>,
    methods: Vec<MethodItem>,
    components: Vec<ComponentItem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Import {
    /// Dotted: `java.util.List`, `java.util` for `java.util.*`.
    pub name: String,
    pub is_static: bool,
    /// `import module m;`
    pub is_module: bool,
    pub on_demand: bool,
    pub ast: Option<AstId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Module {
    pub name: String,
    pub open: bool,
    pub annotations: Vec<Annotation>,
    pub requires: Vec<RequiresStub>,
    pub exports: Vec<ExportsStub>,
    pub opens: Vec<ExportsStub>,
    pub uses: Vec<String>,
    pub provides: Vec<(String, Vec<String>)>,
    pub ast: Option<AstId>,
}

/// A class, interface, enum, record or annotation type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeItem {
    pub kind: TypeKind,
    /// The simple name.
    pub name: String,
    pub modifiers: Modifiers,
    pub annotations: Vec<Annotation>,
    pub type_parameters: Vec<TypeParameter>,
    /// The superclass of a class, the superinterfaces of an interface.
    pub extends: Vec<TypeRef>,
    pub implements: Vec<TypeRef>,
    pub permits: Vec<TypeRef>,
    pub components: Vec<ComponentId>,
    pub fields: Vec<FieldId>,
    pub methods: Vec<MethodId>,
    /// Member types.
    pub types: Vec<TypeId>,
    /// The type it is a member of.
    pub outer: Option<TypeId>,
    /// None for the class a file's top-level methods and fields make.
    pub ast: Option<AstId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldItem {
    pub name: String,
    pub modifiers: Modifiers,
    pub annotations: Vec<Annotation>,
    pub ty: TypeRef,
    /// The initializer as Java source when it may be a constant.
    pub initializer: Option<String>,
    pub owner: TypeId,
    pub ast: Option<AstId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MethodItem {
    /// A constructor's is its class's, flagged [`Modifiers::CONSTRUCTOR`].
    pub name: String,
    pub modifiers: Modifiers,
    pub annotations: Vec<Annotation>,
    pub type_parameters: Vec<TypeParameter>,
    pub parameters: Vec<ParameterStub>,
    pub return_type: TypeRef,
    pub throws: Vec<TypeRef>,
    pub default_value: Option<AnnotationValue>,
    pub owner: TypeId,
    pub ast: Option<AstId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComponentItem {
    pub name: String,
    pub ty: TypeRef,
    pub annotations: Vec<Annotation>,
    pub owner: TypeId,
    pub ast: Option<AstId>,
}

impl ItemTree {
    /// The item tree of the source file whose syntax tree is `root`, named `file_stem`
    /// (`Main` for `Main.java`, the name of the class its top-level members make), with the
    /// map of its declarations.
    pub fn lower(root: &SyntaxNode, file_stem: &str) -> (Self, AstIdMap) {
        let map = AstIdMap::new(root);
        let tree = Self::from_stub(source_stub(root, file_stem), &map);
        (tree, map)
    }

    /// The item tree of Java source `text`.
    pub fn parse(text: &str, file_stem: &str) -> (Self, AstIdMap) {
        Self::lower(&devforge_java_parser::parse(text).syntax(), file_stem)
    }

    /// The item tree of a source stub, its items found in `map` by where their names start.
    pub fn from_stub(stub: FileStub, map: &AstIdMap) -> Self {
        let ast = |offset: Option<u32>| offset.and_then(|offset| map.by_name(offset));
        let mut tree = Self {
            package: stub.package,
            package_annotations: stub.package_annotations,
            imports: stub
                .imports
                .into_iter()
                .map(|import| Import {
                    name: import.name,
                    is_static: import.is_static,
                    is_module: import.is_module,
                    on_demand: import.on_demand,
                    ast: ast(import.offset),
                })
                .collect(),
            module: stub.module.map(|module| Module {
                name: module.name,
                open: module.open,
                annotations: module.annotations,
                requires: module.requires,
                exports: module.exports,
                opens: module.opens,
                uses: module.uses,
                provides: module.provides,
                ast: ast(module.offset),
            }),
            ..Self::default()
        };
        for ty in stub.types {
            let id = tree.add_type(ty, None, map);
            tree.top_level.push(id);
        }
        tree
    }

    fn add_type(&mut self, stub: TypeStub, outer: Option<TypeId>, map: &AstIdMap) -> TypeId {
        let ast = |offset: Option<u32>| offset.and_then(|offset| map.by_name(offset));
        let id = TypeId(u32::try_from(self.types.len()).unwrap_or(u32::MAX));
        self.types.push(TypeItem {
            kind: stub.kind,
            name: stub.name,
            modifiers: stub.modifiers,
            annotations: stub.annotations,
            type_parameters: stub.type_parameters,
            extends: stub.extends,
            implements: stub.implements,
            permits: stub.permits,
            components: Vec::new(),
            fields: Vec::new(),
            methods: Vec::new(),
            types: Vec::new(),
            outer,
            ast: ast(stub.offset),
        });
        let mut components = Vec::new();
        for component in stub.components {
            components.push(ComponentId(len(&self.components)));
            self.components.push(ComponentItem {
                name: component.name,
                ty: component.ty,
                annotations: component.annotations,
                owner: id,
                ast: ast(component.offset),
            });
        }
        let mut fields = Vec::new();
        for field in stub.fields {
            fields.push(FieldId(len(&self.fields)));
            let at = ast(field.offset);
            self.fields.push(field_item(field, id, at));
        }
        let mut methods = Vec::new();
        for method in stub.methods {
            methods.push(MethodId(len(&self.methods)));
            let at = ast(method.offset);
            self.methods.push(method_item(method, id, at));
        }
        let mut types = Vec::new();
        for member in stub.types {
            types.push(self.add_type(member, Some(id), map));
        }
        let item = &mut self.types[id.index()];
        item.components = components;
        item.fields = fields;
        item.methods = methods;
        item.types = types;
        id
    }

    /// Every type, top-level and member ones, each with its id.
    pub fn types(&self) -> impl Iterator<Item = (TypeId, &TypeItem)> {
        self.types
            .iter()
            .enumerate()
            .map(|(index, item)| (TypeId(u32::try_from(index).unwrap_or(u32::MAX)), item))
    }

    /// The name of type `id` among the file's types: `Outer.Inner`.
    pub fn qualified_name(&self, id: TypeId) -> String {
        let mut names = vec![self[id].name.as_str()];
        let mut at = self[id].outer;
        while let Some(outer) = at {
            names.push(self[outer].name.as_str());
            at = self[outer].outer;
        }
        names.reverse();
        names.join(".")
    }
}

fn len<T>(items: &[T]) -> u32 {
    u32::try_from(items.len()).unwrap_or(u32::MAX)
}

fn field_item(field: FieldStub, owner: TypeId, ast: Option<AstId>) -> FieldItem {
    FieldItem {
        name: field.name,
        modifiers: field.modifiers,
        annotations: field.annotations,
        ty: field.ty,
        initializer: field.initializer,
        owner,
        ast,
    }
}

fn method_item(method: MethodStub, owner: TypeId, ast: Option<AstId>) -> MethodItem {
    MethodItem {
        name: method.name,
        modifiers: method.modifiers,
        annotations: method.annotations,
        type_parameters: method.type_parameters,
        parameters: method.parameters,
        return_type: method.return_type,
        throws: method.throws,
        default_value: method.default_value,
        owner,
        ast,
    }
}

impl Index<TypeId> for ItemTree {
    type Output = TypeItem;
    fn index(&self, id: TypeId) -> &TypeItem {
        &self.types[id.index()]
    }
}

impl Index<FieldId> for ItemTree {
    type Output = FieldItem;
    fn index(&self, id: FieldId) -> &FieldItem {
        &self.fields[id.index()]
    }
}

impl Index<MethodId> for ItemTree {
    type Output = MethodItem;
    fn index(&self, id: MethodId) -> &MethodItem {
        &self.methods[id.index()]
    }
}

impl Index<ComponentId> for ItemTree {
    type Output = ComponentItem;
    fn index(&self, id: ComponentId) -> &ComponentItem {
        &self.components[id.index()]
    }
}

#[cfg(test)]
#[path = "item_tree_test.rs"]
mod tests;
