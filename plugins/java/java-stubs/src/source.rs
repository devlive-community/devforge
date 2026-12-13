//! Stubs of source files, from their syntax trees. Names stay as written; what a broken file
//! lacks is left out or [`TypeRef::Unknown`]. Bodies, local and anonymous classes are not part
//! of a stub.

use devforge_java_syntax::kinds::*;
use devforge_java_syntax::nodes::{self, Expr, Member, ModuleDirective, TopLevelItem};
use devforge_syntax::{AstNode, SyntaxKind, SyntaxNode, SyntaxToken};

use crate::model::*;

/// The stub of a parsed Java file. `file_stem` names the class a file of top-level methods and
/// fields declares implicitly (`Main` for `Main.java`).
pub fn source_stub(root: &SyntaxNode, file_stem: &str) -> FileStub {
    let mut stub = FileStub::default();
    let Some(file) = nodes::SourceFile::cast(root.clone()) else {
        return stub;
    };
    if let Some(package) = file.package_decl() {
        stub.package = package.qualified_name().map(|n| qualified(&n));
        stub.package_annotations = annotations(package.modifiers());
    }
    for import in file.import_decls() {
        let Some(name) = import.qualified_name() else {
            continue;
        };
        stub.imports.push(ImportStub {
            name: qualified(&name),
            is_static: import.static_kw_token().is_some(),
            is_module: import.module_kw_token().is_some(),
            on_demand: import.star_token().is_some(),
            offset: Some(start(name.syntax())),
        });
    }
    let mut implicit = TypeStub::new(TypeKind::Class, file_stem);
    implicit.modifiers = Modifiers(Modifiers::FINAL);
    for item in file.top_level_items() {
        match item {
            TopLevelItem::ModuleDecl(module) => stub.module = Some(module_stub(&module)),
            TopLevelItem::MethodDecl(method) => implicit.methods.push(method_stub(&method)),
            TopLevelItem::FieldDecl(field) => fields(&field, false, &mut implicit.fields),
            TopLevelItem::ClassDecl(n) => stub.types.extend(type_stub(n.syntax())),
            TopLevelItem::InterfaceDecl(n) => stub.types.extend(type_stub(n.syntax())),
            TopLevelItem::EnumDecl(n) => stub.types.extend(type_stub(n.syntax())),
            TopLevelItem::RecordDecl(n) => stub.types.extend(type_stub(n.syntax())),
            TopLevelItem::AnnotationTypeDecl(n) => stub.types.extend(type_stub(n.syntax())),
            TopLevelItem::EmptyDecl(_) => {}
        }
    }
    if !implicit.methods.is_empty() || !implicit.fields.is_empty() {
        // Its members are its own; the types beside them are its member types.
        implicit.types = std::mem::take(&mut stub.types);
        stub.types.push(implicit);
    }
    stub
}

fn start(node: &SyntaxNode) -> u32 {
    node.descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| !is_trivia(t.kind()))
        .map_or_else(
            || node.text_range().start().raw(),
            |t| t.text_range().start().raw(),
        )
}

fn is_trivia(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        WHITESPACE | LINE_COMMENT | BLOCK_COMMENT | DOC_COMMENT
    )
}

fn name_of(name: Option<nodes::Name>) -> Option<(String, u32)> {
    let token = name?.ident_token()?;
    Some((token.text().to_string(), token.text_range().start().raw()))
}

fn qualified(name: &nodes::QualifiedName) -> String {
    let parts: Vec<String> = name
        .names()
        .filter_map(|n| n.ident_token())
        .map(|t| t.text().to_string())
        .collect();
    parts.join(".")
}

/// The text of `node` on one line without comments: a space only between two words.
fn compact(node: &SyntaxNode) -> String {
    let mut text = String::new();
    let mut last: Option<char> = None;
    for token in node
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| !is_trivia(t.kind()))
    {
        let token = token.text();
        let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '$');
        if word(last) && word(token.chars().next()) {
            text.push(' ');
        }
        text.push_str(token);
        last = token.chars().last();
    }
    text
}

fn has_token(node: &SyntaxNode, kind: SyntaxKind) -> bool {
    node.children_with_tokens().any(|e| e.kind() == kind)
}

fn modifiers(node: &SyntaxNode, list: Option<&nodes::Modifiers>) -> Modifiers {
    let mut found = 0;
    if let Some(list) = list {
        let flags: [(Option<SyntaxToken>, u32); 14] = [
            (list.public_kw_token(), Modifiers::PUBLIC),
            (list.protected_kw_token(), Modifiers::PROTECTED),
            (list.private_kw_token(), Modifiers::PRIVATE),
            (list.static_kw_token(), Modifiers::STATIC),
            (list.final_kw_token(), Modifiers::FINAL),
            (list.abstract_kw_token(), Modifiers::ABSTRACT),
            (list.sealed_kw_token(), Modifiers::SEALED),
            (list.non_sealed_kw_token(), Modifiers::NON_SEALED),
            (list.strictfp_kw_token(), Modifiers::STRICTFP),
            (list.default_kw_token(), Modifiers::DEFAULT),
            (list.synchronized_kw_token(), Modifiers::SYNCHRONIZED),
            (list.native_kw_token(), Modifiers::NATIVE),
            (list.transient_kw_token(), Modifiers::TRANSIENT),
            (list.volatile_kw_token(), Modifiers::VOLATILE),
        ];
        for (token, flag) in flags {
            if token.is_some() {
                found |= flag;
            }
        }
        let deprecated = list.annotations().any(|a| {
            a.qualified_name().is_some_and(|n| {
                matches!(
                    qualified(&n).as_str(),
                    "Deprecated" | "java.lang.Deprecated"
                )
            })
        });
        if deprecated {
            found |= Modifiers::DEPRECATED;
        }
    }
    let javadoc_deprecated = node
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .any(|t| t.kind() == DOC_COMMENT && t.text().contains("@deprecated"));
    if javadoc_deprecated {
        found |= Modifiers::DEPRECATED;
    }
    Modifiers(found)
}

fn annotations(list: Option<nodes::Modifiers>) -> Vec<Annotation> {
    list.map(|list| list.annotations().filter_map(|a| annotation(&a)).collect())
        .unwrap_or_default()
}

fn annotation(node: &nodes::Annotation) -> Option<Annotation> {
    let name = qualified(&node.qualified_name()?);
    let mut arguments = Vec::new();
    if let Some(args) = node.annotation_args() {
        for arg in args.annotation_args() {
            let name = name_of(arg.name()).map_or_else(|| "value".to_string(), |(n, _)| n);
            if let Some(value) = arg.element_value() {
                arguments.push((name, element_value(&value)));
            }
        }
    }
    Some(Annotation { name, arguments })
}

fn element_value(value: &nodes::ElementValue) -> AnnotationValue {
    match value {
        nodes::ElementValue::Annotation(a) => match annotation(a) {
            Some(a) => AnnotationValue::Annotation(a),
            None => AnnotationValue::Expression(compact(a.syntax())),
        },
        nodes::ElementValue::ElementArray(array) => {
            AnnotationValue::Array(array.element_values().map(|v| element_value(&v)).collect())
        }
        nodes::ElementValue::Expr(expr) => expr_value(expr),
    }
}

fn expr_value(expr: &Expr) -> AnnotationValue {
    match expr {
        Expr::Literal(literal) => AnnotationValue::Literal(compact(literal.syntax())),
        Expr::PrefixExpr(prefix)
            if prefix.op().is_some_and(|op| op.kind() == MINUS)
                && matches!(prefix.expr(), Some(Expr::Literal(_))) =>
        {
            AnnotationValue::Literal(compact(prefix.syntax()))
        }
        Expr::ClassLiteral(class) => AnnotationValue::Class(type_ref(class.r#type())),
        other => AnnotationValue::Expression(compact(other.syntax())),
    }
}

/// The type a syntax node writes, names as written; [`TypeRef::Unknown`] for none.
pub fn type_ref(ty: Option<nodes::Type>) -> TypeRef {
    match ty {
        Some(nodes::Type::PrimitiveType(p)) => {
            primitive(&p).map_or(TypeRef::Unknown, TypeRef::Primitive)
        }
        Some(nodes::Type::ClassType(c)) => class_ref(&c).map_or(TypeRef::Unknown, TypeRef::Class),
        Some(nodes::Type::ArrayType(a)) => TypeRef::Array(Box::new(type_ref(a.r#type()))),
        None => TypeRef::Unknown,
    }
}

fn primitive(ty: &nodes::PrimitiveType) -> Option<Primitive> {
    ty.syntax().children_with_tokens().find_map(|e| {
        Some(match e.kind() {
            BOOLEAN_KW => Primitive::Boolean,
            BYTE_KW => Primitive::Byte,
            SHORT_KW => Primitive::Short,
            CHAR_KW => Primitive::Char,
            INT_KW => Primitive::Int,
            LONG_KW => Primitive::Long,
            FLOAT_KW => Primitive::Float,
            DOUBLE_KW => Primitive::Double,
            VOID_KW => Primitive::Void,
            _ => return None,
        })
    })
}

/// `a.b.C<X>.D<Y>`: the parts without type arguments join the name, and a part with them
/// becomes the outer type of what follows.
fn class_ref(ty: &nodes::ClassType) -> Option<ClassRef> {
    let mut segments = Vec::new();
    let mut current = Some(ty.clone());
    while let Some(segment) = current {
        current = segment.qualifier();
        segments.push(segment);
        if segments.len() > 256 {
            return None;
        }
    }
    segments.reverse();
    let count = segments.len();
    let mut outer: Option<Box<ClassRef>> = None;
    let mut name = String::new();
    for (i, segment) in segments.iter().enumerate() {
        let (part, _) = name_of(segment.name())?;
        if !name.is_empty() {
            name.push('.');
        }
        name.push_str(&part);
        let arguments: Vec<TypeArgument> = segment
            .type_args()
            .map(|args| args.type_args().map(|a| type_argument(&a)).collect())
            .unwrap_or_default();
        if i + 1 == count {
            return Some(ClassRef {
                name,
                arguments,
                outer,
            });
        }
        if !arguments.is_empty() {
            outer = Some(Box::new(ClassRef {
                name: std::mem::take(&mut name),
                arguments,
                outer: outer.take(),
            }));
        }
    }
    None
}

fn type_argument(arg: &nodes::TypeArg) -> TypeArgument {
    match arg {
        nodes::TypeArg::Type(ty) => TypeArgument::Type(type_ref(Some(ty.clone()))),
        nodes::TypeArg::WildcardType(wildcard) => match wildcard.wildcard_bound() {
            None => TypeArgument::Any,
            Some(bound) if bound.super_kw_token().is_some() => {
                TypeArgument::Super(type_ref(bound.r#type()))
            }
            Some(bound) => TypeArgument::Extends(type_ref(bound.r#type())),
        },
    }
}

/// `ty` with `dims` more array dimensions.
fn with_dims(mut ty: TypeRef, dims: usize) -> TypeRef {
    for _ in 0..dims {
        ty = TypeRef::Array(Box::new(ty));
    }
    ty
}

fn type_parameters(params: Option<nodes::TypeParams>) -> Vec<TypeParameter> {
    let Some(params) = params else {
        return Vec::new();
    };
    params
        .type_params()
        .filter_map(|param| {
            let (name, _) = name_of(param.name())?;
            Some(TypeParameter {
                name,
                bounds: param
                    .type_bound()
                    .map(|b| b.types().map(|t| type_ref(Some(t))).collect())
                    .unwrap_or_default(),
                annotations: annotations(param.modifiers()),
            })
        })
        .collect()
}

fn types(types: impl Iterator<Item = nodes::Type>) -> Vec<TypeRef> {
    types.map(|t| type_ref(Some(t))).collect()
}

fn type_stub(node: &SyntaxNode) -> Option<TypeStub> {
    let (kind, list, name, params) = match node.kind() {
        CLASS_DECL => {
            let n = nodes::ClassDecl::cast(node.clone())?;
            (TypeKind::Class, n.modifiers(), n.name(), n.type_params())
        }
        INTERFACE_DECL => {
            let n = nodes::InterfaceDecl::cast(node.clone())?;
            (
                TypeKind::Interface,
                n.modifiers(),
                n.name(),
                n.type_params(),
            )
        }
        ENUM_DECL => {
            let n = nodes::EnumDecl::cast(node.clone())?;
            (TypeKind::Enum, n.modifiers(), n.name(), None)
        }
        RECORD_DECL => {
            let n = nodes::RecordDecl::cast(node.clone())?;
            (TypeKind::Record, n.modifiers(), n.name(), n.type_params())
        }
        ANNOTATION_TYPE_DECL => {
            let n = nodes::AnnotationTypeDecl::cast(node.clone())?;
            (TypeKind::Annotation, n.modifiers(), n.name(), None)
        }
        _ => return None,
    };
    let (name, offset) = name_of(name)?;
    let mut stub = TypeStub::new(kind, name);
    stub.offset = Some(offset);
    stub.modifiers = modifiers(node, list.as_ref());
    stub.annotations = annotations(list);
    stub.type_parameters = type_parameters(params);
    for child in node.children() {
        match child.kind() {
            EXTENDS_CLAUSE => {
                if let Some(c) = nodes::ExtendsClause::cast(child) {
                    stub.extends = types(c.types());
                }
            }
            IMPLEMENTS_CLAUSE => {
                if let Some(c) = nodes::ImplementsClause::cast(child) {
                    stub.implements = types(c.types());
                }
            }
            PERMITS_CLAUSE => {
                if let Some(c) = nodes::PermitsClause::cast(child) {
                    stub.permits = types(c.types());
                }
            }
            RECORD_HEADER => {
                if let Some(header) = nodes::RecordHeader::cast(child) {
                    record_components(&header, &mut stub);
                }
            }
            CLASS_BODY => {
                if let Some(body) = nodes::ClassBody::cast(child) {
                    members(body.members(), &mut stub);
                }
            }
            ENUM_BODY => {
                if let Some(body) = nodes::EnumBody::cast(child) {
                    for constant in body.enum_constants() {
                        let Some((name, offset)) = name_of(constant.name()) else {
                            continue;
                        };
                        let list = constant.modifiers();
                        stub.fields.push(FieldStub {
                            name,
                            modifiers: modifiers(constant.syntax(), list.as_ref())
                                .with(Modifiers::ENUM_CONSTANT),
                            annotations: annotations(list),
                            ty: TypeRef::Class(ClassRef::named(stub.name.clone())),
                            initializer: None,
                            offset: Some(offset),
                        });
                    }
                    members(body.members(), &mut stub);
                }
            }
            _ => {}
        }
    }
    Some(stub)
}

fn record_components(header: &nodes::RecordHeader, stub: &mut TypeStub) {
    for component in header.record_components() {
        let Some((name, offset)) = name_of(component.name()) else {
            continue;
        };
        let mut ty = type_ref(component.r#type());
        if component.dot3_token().is_some() {
            ty = TypeRef::Array(Box::new(ty));
            stub.modifiers = stub.modifiers.with(Modifiers::VARARGS);
        }
        stub.components.push(ComponentStub {
            name,
            ty,
            annotations: annotations(component.modifiers()),
            offset: Some(offset),
        });
    }
}

fn members(members: impl Iterator<Item = Member>, stub: &mut TypeStub) {
    // The fields of an interface or annotation type are constants.
    let constants = matches!(stub.kind, TypeKind::Interface | TypeKind::Annotation);
    for member in members {
        match member {
            Member::FieldDecl(field) => fields(&field, constants, &mut stub.fields),
            Member::MethodDecl(method) => stub.methods.push(method_stub(&method)),
            Member::ConstructorDecl(constructor) => {
                let Some((name, offset)) = name_of(constructor.name()) else {
                    continue;
                };
                let list = constructor.modifiers();
                stub.methods.push(MethodStub {
                    name,
                    modifiers: modifiers(constructor.syntax(), list.as_ref())
                        .with(Modifiers::CONSTRUCTOR),
                    annotations: annotations(list),
                    type_parameters: type_parameters(constructor.type_params()),
                    parameters: Vec::new(),
                    return_type: TypeRef::Primitive(Primitive::Void),
                    throws: constructor
                        .throws_clause()
                        .map(|t| types(t.types()))
                        .unwrap_or_default(),
                    default_value: None,
                    offset: Some(offset),
                });
                if let Some(method) = stub.methods.last_mut() {
                    parameters(constructor.param_list(), method);
                }
            }
            Member::CompactConstructorDecl(constructor) => {
                let Some((name, offset)) = name_of(constructor.name()) else {
                    continue;
                };
                let list = constructor.modifiers();
                let parameters = stub
                    .components
                    .iter()
                    .map(|c| ParameterStub {
                        name: Some(c.name.clone()),
                        ty: c.ty.clone(),
                        modifiers: Modifiers::default(),
                        annotations: Vec::new(),
                    })
                    .collect();
                let varargs = stub.modifiers.0 & Modifiers::VARARGS;
                stub.methods.push(MethodStub {
                    name,
                    modifiers: Modifiers(
                        modifiers(constructor.syntax(), list.as_ref()).0
                            | Modifiers::CONSTRUCTOR
                            | varargs,
                    ),
                    annotations: annotations(list),
                    type_parameters: Vec::new(),
                    parameters,
                    return_type: TypeRef::Primitive(Primitive::Void),
                    throws: Vec::new(),
                    default_value: None,
                    offset: Some(offset),
                });
            }
            Member::ClassDecl(n) => stub.types.extend(type_stub(n.syntax())),
            Member::InterfaceDecl(n) => stub.types.extend(type_stub(n.syntax())),
            Member::EnumDecl(n) => stub.types.extend(type_stub(n.syntax())),
            Member::RecordDecl(n) => stub.types.extend(type_stub(n.syntax())),
            Member::AnnotationTypeDecl(n) => stub.types.extend(type_stub(n.syntax())),
            Member::InitializerBlock(_) | Member::EmptyDecl(_) => {}
        }
    }
}

fn fields(field: &nodes::FieldDecl, constants: bool, out: &mut Vec<FieldStub>) {
    let list = field.modifiers();
    let modifiers = modifiers(field.syntax(), list.as_ref());
    let annotations = annotations(list);
    let ty = type_ref(field.r#type());
    let constant = constants || modifiers.has(Modifiers::FINAL);
    for declarator in field.variable_declarators() {
        let Some((name, offset)) = name_of(declarator.name()) else {
            continue;
        };
        let initializer = match declarator.variable_init() {
            Some(nodes::VariableInit::Expr(expr)) if constant && constant_shaped(expr.syntax()) => {
                Some(compact(expr.syntax()))
            }
            _ => None,
        };
        out.push(FieldStub {
            name,
            modifiers,
            annotations: annotations.clone(),
            ty: with_dims(ty.clone(), declarator.dims().count()),
            initializer,
            offset: Some(offset),
        });
    }
}

/// Whether an expression may be a constant: literals and names put together with operators,
/// parentheses and casts, nothing that calls or creates.
fn constant_shaped(expr: &SyntaxNode) -> bool {
    expr.descendants().all(|n| {
        matches!(
            n.kind(),
            LITERAL
                | NAME_EXPR
                | NAME
                | FIELD_ACCESS
                | PAREN_EXPR
                | PREFIX_EXPR
                | BINARY_EXPR
                | CONDITIONAL_EXPR
                | CAST_EXPR
                | PRIMITIVE_TYPE
                | CLASS_TYPE
        )
    })
}

fn method_stub(method: &nodes::MethodDecl) -> MethodStub {
    let list = method.modifiers();
    let (name, offset) = name_of(method.name()).unwrap_or_default();
    let mut stub = MethodStub {
        name,
        modifiers: modifiers(method.syntax(), list.as_ref()),
        annotations: annotations(list),
        type_parameters: type_parameters(method.type_params()),
        parameters: Vec::new(),
        return_type: with_dims(type_ref(method.r#type()), method.dims().count()),
        throws: method
            .throws_clause()
            .map(|t| types(t.types()))
            .unwrap_or_default(),
        default_value: method
            .default_value()
            .and_then(|d| d.element_value())
            .map(|v| element_value(&v)),
        offset: Some(offset),
    };
    parameters(method.param_list(), &mut stub);
    stub
}

fn parameters(list: Option<nodes::ParamList>, method: &mut MethodStub) {
    let Some(list) = list else {
        return;
    };
    for param in list.params() {
        let mut ty = with_dims(type_ref(param.r#type()), param.dims().count());
        if param.dot3_token().is_some() {
            ty = TypeRef::Array(Box::new(ty));
            method.modifiers = method.modifiers.with(Modifiers::VARARGS);
        }
        let modifiers_list = param.modifiers();
        method.parameters.push(ParameterStub {
            name: name_of(param.name()).map(|(n, _)| n),
            ty,
            modifiers: modifiers(param.syntax(), modifiers_list.as_ref()),
            annotations: annotations(modifiers_list),
        });
    }
}

fn module_stub(module: &nodes::ModuleDecl) -> ModuleStub {
    let name = module.qualified_name();
    let mut stub = ModuleStub {
        name: name.as_ref().map(qualified).unwrap_or_default(),
        open: module.open_kw_token().is_some(),
        annotations: annotations(module.modifiers()),
        requires: Vec::new(),
        exports: Vec::new(),
        opens: Vec::new(),
        uses: Vec::new(),
        provides: Vec::new(),
        offset: name.map(|n| start(n.syntax())),
    };
    for directive in module.module_directives() {
        match directive {
            ModuleDirective::RequiresDirective(d) => {
                if let Some(name) = d.qualified_name() {
                    stub.requires.push(RequiresStub {
                        module: qualified(&name),
                        transitive: has_token(d.syntax(), TRANSITIVE_KW),
                        is_static: has_token(d.syntax(), STATIC_KW),
                    });
                }
            }
            ModuleDirective::ExportsDirective(d) => {
                let mut names = d.qualified_names().map(|n| qualified(&n));
                if let Some(package) = names.next() {
                    stub.exports.push(ExportsStub {
                        package,
                        to: names.collect(),
                    });
                }
            }
            ModuleDirective::OpensDirective(d) => {
                let mut names = d.qualified_names().map(|n| qualified(&n));
                if let Some(package) = names.next() {
                    stub.opens.push(ExportsStub {
                        package,
                        to: names.collect(),
                    });
                }
            }
            ModuleDirective::UsesDirective(d) => {
                stub.uses.extend(d.qualified_name().map(|n| qualified(&n)));
            }
            ModuleDirective::ProvidesDirective(d) => {
                let mut names = d.qualified_names().map(|n| qualified(&n));
                if let Some(service) = names.next() {
                    stub.provides.push((service, names.collect()));
                }
            }
        }
    }
    stub
}

#[cfg(test)]
#[path = "source_test.rs"]
mod tests;
