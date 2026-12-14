//! The body of a method, constructor, initializer or field: its statements, expressions and
//! patterns in arenas addressed by ids, for name resolution, typing and flow analysis.
//!
//! Lowering keeps what the code means and drops how it is spelled: parentheses go (the
//! parenthesized expression stands for them), a local variable declaration of several
//! variables is one statement listing them, `var` is a type left to infer. What a broken body
//! lacks is [`Expr::Missing`], [`Stmt::Missing`] or [`Pat::Missing`], so the rest still
//! lowers. Classes declared in a body (local and anonymous ones) are noted, their members
//! left to the item trees of later steps. Where each id comes from is in the
//! [`BodySourceMap`], kept apart so the body compares equal for equal code.

use std::collections::HashMap;
use std::ops::Index;

use devforge_java_stubs::{ClassRef, TypeRef, type_ref};
use devforge_java_syntax::kinds::*;
use devforge_java_syntax::nodes::{
    self, CaseLabel, Expr as AstExpr, Pattern, Resource, Stmt as AstStmt,
};
use devforge_syntax::{AstNode, SyntaxKind, SyntaxNode, TextRange};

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
    /// An expression of a body.
    ExprId
);
id!(
    /// A statement of a body.
    StmtId
);
id!(
    /// A pattern of a body: what binds a variable, or tests a value's shape.
    PatId
);

/// A literal's kind; its text stays as written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LiteralKind {
    Int,
    Long,
    Float,
    Double,
    Char,
    String,
    TextBlock,
    True,
    False,
    Null,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Expr {
    /// What a broken body lacks.
    Missing,
    Literal {
        kind: LiteralKind,
        text: String,
    },
    /// A simple name: a local, a field, a type or a package, for name resolution to tell.
    Name(String),
    /// `this`, or `Outer.this`.
    This {
        qualifier: Option<ExprId>,
    },
    /// `super`, or `Outer.super` / `Interface.super`.
    Super {
        qualifier: Option<ExprId>,
    },
    /// `receiver.name`: a field, or a qualified name.
    Field {
        receiver: ExprId,
        name: String,
    },
    Call {
        receiver: Option<ExprId>,
        type_args: Vec<TypeRef>,
        name: String,
        args: Vec<ExprId>,
    },
    /// `this(...)` or `super(...)` in a constructor.
    ConstructorCall {
        qualifier: Option<ExprId>,
        is_super: bool,
        args: Vec<ExprId>,
    },
    /// `new T(...)`, with a class body for an anonymous class.
    New {
        outer: Option<ExprId>,
        ty: TypeRef,
        args: Vec<ExprId>,
        anonymous: bool,
    },
    /// `new T[n][]`, `new T[] {...}`.
    NewArray {
        element: TypeRef,
        sizes: Vec<ExprId>,
        /// Every dimension, sized or not.
        dims: usize,
        init: Option<ExprId>,
    },
    /// `{a, b}` of an array's initializer.
    ArrayInit(Vec<ExprId>),
    Index {
        array: ExprId,
        index: ExprId,
    },
    /// `receiver::name`, `receiver::new`.
    MethodRef {
        receiver: RefReceiver,
        type_args: Vec<TypeRef>,
        /// `new` for a constructor reference.
        name: String,
    },
    /// `T.class`.
    ClassLiteral(TypeRef),
    Lambda {
        params: Vec<PatId>,
        body: LambdaBody,
    },
    /// `(T) e`, `(A & B) e`.
    Cast {
        types: Vec<TypeRef>,
        expr: ExprId,
    },
    Unary {
        op: String,
        prefix: bool,
        expr: ExprId,
    },
    Binary {
        op: String,
        lhs: ExprId,
        rhs: ExprId,
    },
    /// `e instanceof T`, `e instanceof T t`, `e instanceof R(...)`.
    InstanceOf {
        expr: ExprId,
        pattern: PatId,
    },
    Conditional {
        condition: ExprId,
        then: ExprId,
        otherwise: ExprId,
    },
    /// `target = value`, `target op= value`: `op` is `=`, `+=`...
    Assign {
        op: String,
        target: ExprId,
        value: ExprId,
    },
    Switch {
        scrutinee: ExprId,
        arms: Vec<Arm>,
    },
}

/// What a method reference is on: an expression, or a type (`String[]::new`, `List<T>::size`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefReceiver {
    Expr(ExprId),
    Type(TypeRef),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LambdaBody {
    Expr(ExprId),
    Block(StmtId),
}

/// One `case` (or `default`) of a switch, with what it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Arm {
    pub labels: Vec<Label>,
    pub guard: Option<ExprId>,
    pub body: ArmBody,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Label {
    /// A constant, an enum constant or `null`.
    Expr(ExprId),
    Pattern(PatId),
    Default,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArmBody {
    /// `case L -> expression;`
    Expr(ExprId),
    /// `case L -> { ... }` or `case L -> throw ...;`
    Stmt(StmtId),
    /// `case L: statements` (falling through to the next group).
    Stmts(Vec<StmtId>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stmt {
    Missing,
    Block(Vec<StmtId>),
    /// One declaration of local variables: each a binding with its initializer.
    Local(Vec<(PatId, Option<ExprId>)>),
    /// A class declared in a body: its kind and name.
    LocalClass {
        kind: SyntaxKind,
        name: String,
    },
    Expr(ExprId),
    If {
        condition: ExprId,
        then: StmtId,
        otherwise: Option<StmtId>,
    },
    While {
        condition: ExprId,
        body: StmtId,
    },
    Do {
        body: StmtId,
        condition: ExprId,
    },
    For {
        init: Vec<StmtId>,
        condition: Option<ExprId>,
        update: Vec<ExprId>,
        body: StmtId,
    },
    ForEach {
        variable: PatId,
        iterable: ExprId,
        body: StmtId,
    },
    Return(Option<ExprId>),
    Break(Option<String>),
    Continue(Option<String>),
    Throw(ExprId),
    Yield(ExprId),
    Assert {
        condition: ExprId,
        detail: Option<ExprId>,
    },
    Try {
        resources: Vec<TryResource>,
        body: StmtId,
        catches: Vec<Catch>,
        finally: Option<StmtId>,
    },
    Switch {
        scrutinee: ExprId,
        arms: Vec<Arm>,
    },
    Synchronized {
        lock: ExprId,
        body: StmtId,
    },
    Labeled {
        label: String,
        body: StmtId,
    },
    Empty,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TryResource {
    /// `T name = init`
    Decl(PatId, ExprId),
    /// An effectively final variable or field.
    Expr(ExprId),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Catch {
    /// The types caught: more than one for `A | B`.
    pub types: Vec<TypeRef>,
    pub variable: PatId,
    pub body: StmtId,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pat {
    Missing,
    /// A variable: a parameter, a local, a pattern's binding. `ty` is none where it is
    /// inferred (`var`, a lambda's untyped parameter, a catch's union); `name` is none for a
    /// type test without a binding (`e instanceof T`).
    Bind {
        name: Option<String>,
        ty: Option<TypeRef>,
        is_final: bool,
    },
    /// `R(p, q)`
    Record {
        ty: TypeRef,
        fields: Vec<PatId>,
    },
}

/// Where a body starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BodyRoot {
    /// A method's, constructor's or initializer's block.
    Block(StmtId),
    /// A field's initializer, an enum constant's arguments as one array.
    Expr(ExprId),
}

/// A lowered body.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Body {
    pub params: Vec<PatId>,
    pub root: Option<BodyRoot>,
    exprs: Vec<Expr>,
    stmts: Vec<Stmt>,
    pats: Vec<Pat>,
}

/// Where each id of a body comes from in the syntax tree, and the other way round.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BodySourceMap {
    exprs: Vec<(SyntaxKind, TextRange)>,
    stmts: Vec<(SyntaxKind, TextRange)>,
    pats: Vec<(SyntaxKind, TextRange)>,
    expr_of: HashMap<(SyntaxKind, TextRange), ExprId>,
    stmt_of: HashMap<(SyntaxKind, TextRange), StmtId>,
    pat_of: HashMap<(SyntaxKind, TextRange), PatId>,
}

impl BodySourceMap {
    /// The syntax node `id` was lowered from: its kind and range.
    pub fn expr_syntax(&self, id: ExprId) -> Option<(SyntaxKind, TextRange)> {
        self.exprs.get(id.index()).copied()
    }

    pub fn stmt_syntax(&self, id: StmtId) -> Option<(SyntaxKind, TextRange)> {
        self.stmts.get(id.index()).copied()
    }

    pub fn pat_syntax(&self, id: PatId) -> Option<(SyntaxKind, TextRange)> {
        self.pats.get(id.index()).copied()
    }

    /// The expression lowered from `node`; a parenthesized one's for its parentheses.
    pub fn expr_of(&self, node: &SyntaxNode) -> Option<ExprId> {
        self.expr_of.get(&(node.kind(), node.text_range())).copied()
    }

    pub fn stmt_of(&self, node: &SyntaxNode) -> Option<StmtId> {
        self.stmt_of.get(&(node.kind(), node.text_range())).copied()
    }

    pub fn pat_of(&self, node: &SyntaxNode) -> Option<PatId> {
        self.pat_of.get(&(node.kind(), node.text_range())).copied()
    }
}

impl Body {
    /// The body of `owner`: a method, constructor or compact constructor declaration, an
    /// initializer block, a field's variable declarator or an enum constant. Anything else has
    /// an empty body.
    pub fn lower(owner: &SyntaxNode) -> (Self, BodySourceMap) {
        let mut lower = Lower::default();
        match owner.kind() {
            METHOD_DECL => {
                if let Some(method) = nodes::MethodDecl::cast(owner.clone()) {
                    lower.params(method.param_list());
                    lower.root_block(method.block());
                }
            }
            CONSTRUCTOR_DECL => {
                if let Some(constructor) = nodes::ConstructorDecl::cast(owner.clone()) {
                    lower.params(constructor.param_list());
                    lower.root_block(constructor.block());
                }
            }
            COMPACT_CONSTRUCTOR_DECL => {
                if let Some(constructor) = nodes::CompactConstructorDecl::cast(owner.clone()) {
                    lower.root_block(constructor.block());
                }
            }
            INITIALIZER_BLOCK => {
                if let Some(initializer) = nodes::InitializerBlock::cast(owner.clone()) {
                    lower.root_block(initializer.block());
                }
            }
            VARIABLE_DECLARATOR => {
                if let Some(init) = nodes::VariableDeclarator::cast(owner.clone())
                    .and_then(|declarator| declarator.variable_init())
                {
                    let expr = lower.variable_init(init);
                    lower.body.root = Some(BodyRoot::Expr(expr));
                }
            }
            ENUM_CONSTANT => {
                if let Some(arguments) =
                    nodes::EnumConstant::cast(owner.clone()).and_then(|c| c.arguments())
                {
                    let args = lower.arguments(Some(arguments.clone()));
                    let expr = lower.alloc_expr(Expr::ArrayInit(args), arguments.syntax());
                    lower.body.root = Some(BodyRoot::Expr(expr));
                }
            }
            _ => {}
        }
        (lower.body, lower.map)
    }

    /// Every expression with its id.
    pub fn exprs(&self) -> impl Iterator<Item = (ExprId, &Expr)> {
        self.exprs
            .iter()
            .enumerate()
            .map(|(i, e)| (ExprId(index(i)), e))
    }

    pub fn stmts(&self) -> impl Iterator<Item = (StmtId, &Stmt)> {
        self.stmts
            .iter()
            .enumerate()
            .map(|(i, s)| (StmtId(index(i)), s))
    }

    pub fn pats(&self) -> impl Iterator<Item = (PatId, &Pat)> {
        self.pats
            .iter()
            .enumerate()
            .map(|(i, p)| (PatId(index(i)), p))
    }
}

fn index(at: usize) -> u32 {
    u32::try_from(at).unwrap_or(u32::MAX)
}

impl Index<ExprId> for Body {
    type Output = Expr;
    fn index(&self, id: ExprId) -> &Expr {
        &self.exprs[id.index()]
    }
}

impl Index<StmtId> for Body {
    type Output = Stmt;
    fn index(&self, id: StmtId) -> &Stmt {
        &self.stmts[id.index()]
    }
}

impl Index<PatId> for Body {
    type Output = Pat;
    fn index(&self, id: PatId) -> &Pat {
        &self.pats[id.index()]
    }
}

#[derive(Default)]
struct Lower {
    body: Body,
    map: BodySourceMap,
}

/// The type among `node`'s children.
fn child_type(node: &SyntaxNode) -> Option<nodes::Type> {
    node.children().find_map(nodes::Type::cast)
}

/// `ty` with `dims` more array dimensions.
fn with_dims(mut ty: TypeRef, dims: usize) -> TypeRef {
    for _ in 0..dims {
        ty = TypeRef::Array(Box::new(ty));
    }
    ty
}

/// A declared type, none for `var`.
fn declared(ty: Option<nodes::Type>) -> Option<TypeRef> {
    match type_ref(ty) {
        TypeRef::Class(class) if class.name == "var" && class.arguments.is_empty() => None,
        other => Some(other),
    }
}

fn name_text(name: Option<nodes::Name>) -> Option<String> {
    Some(name?.ident_token()?.text().to_string())
}

fn is_final(modifiers: Option<nodes::Modifiers>) -> bool {
    modifiers.is_some_and(|m| m.final_kw_token().is_some())
}

fn type_args(args: Option<nodes::TypeArgs>) -> Vec<TypeRef> {
    args.map(|args| {
        args.type_args()
            .map(|arg| match arg {
                nodes::TypeArg::Type(ty) => type_ref(Some(ty)),
                nodes::TypeArg::WildcardType(_) => TypeRef::Unknown,
            })
            .collect()
    })
    .unwrap_or_default()
}

impl Lower {
    fn alloc_expr(&mut self, expr: Expr, node: &SyntaxNode) -> ExprId {
        let id = ExprId(index(self.body.exprs.len()));
        self.body.exprs.push(expr);
        let key = (node.kind(), node.text_range());
        self.map.exprs.push(key);
        self.map.expr_of.insert(key, id);
        id
    }

    fn missing_expr(&mut self, near: &SyntaxNode) -> ExprId {
        let id = ExprId(index(self.body.exprs.len()));
        self.body.exprs.push(Expr::Missing);
        self.map.exprs.push((near.kind(), near.text_range()));
        id
    }

    fn alloc_stmt(&mut self, stmt: Stmt, node: &SyntaxNode) -> StmtId {
        let id = StmtId(index(self.body.stmts.len()));
        self.body.stmts.push(stmt);
        let key = (node.kind(), node.text_range());
        self.map.stmts.push(key);
        self.map.stmt_of.insert(key, id);
        id
    }

    fn missing_stmt(&mut self, near: &SyntaxNode) -> StmtId {
        let id = StmtId(index(self.body.stmts.len()));
        self.body.stmts.push(Stmt::Missing);
        self.map.stmts.push((near.kind(), near.text_range()));
        id
    }

    fn alloc_pat(&mut self, pat: Pat, node: &SyntaxNode) -> PatId {
        let id = PatId(index(self.body.pats.len()));
        self.body.pats.push(pat);
        let key = (node.kind(), node.text_range());
        self.map.pats.push(key);
        self.map.pat_of.insert(key, id);
        id
    }

    fn params(&mut self, list: Option<nodes::ParamList>) {
        for param in list.iter().flat_map(|list| list.params()) {
            let mut ty = with_dims(type_ref(child_type(param.syntax())), param.dims().count());
            if param.dot3_token().is_some() {
                ty = TypeRef::Array(Box::new(ty));
            }
            let pat = Pat::Bind {
                name: name_text(param.name()),
                ty: Some(ty),
                is_final: is_final(param.modifiers()),
            };
            let id = self.alloc_pat(pat, param.syntax());
            self.body.params.push(id);
        }
    }

    fn root_block(&mut self, block: Option<nodes::Block>) {
        if let Some(block) = block {
            let id = self.block(&block);
            self.body.root = Some(BodyRoot::Block(id));
        }
    }

    fn block(&mut self, block: &nodes::Block) -> StmtId {
        let stmts = block.stmts().map(|stmt| self.stmt(stmt)).collect();
        self.alloc_stmt(Stmt::Block(stmts), block.syntax())
    }

    fn opt_stmt(&mut self, stmt: Option<AstStmt>, near: &SyntaxNode) -> StmtId {
        match stmt {
            Some(stmt) => self.stmt(stmt),
            None => self.missing_stmt(near),
        }
    }

    fn opt_block(&mut self, block: Option<nodes::Block>, near: &SyntaxNode) -> StmtId {
        match block {
            Some(block) => self.block(&block),
            None => self.missing_stmt(near),
        }
    }

    fn stmt(&mut self, stmt: AstStmt) -> StmtId {
        let node = stmt.syntax().clone();
        let lowered = match stmt {
            AstStmt::Block(block) => return self.block(&block),
            AstStmt::LocalVarDecl(decl) => Stmt::Local(self.locals(&decl)),
            AstStmt::ClassDecl(n) => local_class(n.syntax()),
            AstStmt::InterfaceDecl(n) => local_class(n.syntax()),
            AstStmt::EnumDecl(n) => local_class(n.syntax()),
            AstStmt::RecordDecl(n) => local_class(n.syntax()),
            AstStmt::ExprStmt(s) => Stmt::Expr(self.opt_expr(s.expr(), &node)),
            AstStmt::IfStmt(s) => Stmt::If {
                condition: self.opt_expr(s.condition(), &node),
                then: self.opt_stmt(s.then(), &node),
                otherwise: s.otherwise().map(|other| self.stmt(other)),
            },
            AstStmt::WhileStmt(s) => Stmt::While {
                condition: self.opt_expr(s.condition(), &node),
                body: self.opt_stmt(s.body(), &node),
            },
            AstStmt::DoStmt(s) => Stmt::Do {
                body: self.opt_stmt(s.body(), &node),
                condition: self.opt_expr(s.condition(), &node),
            },
            AstStmt::ForStmt(s) => {
                let init = match s.for_init() {
                    Some(nodes::ForInit::LocalVarDecl(decl)) => {
                        let locals = Stmt::Local(self.locals(&decl));
                        vec![self.alloc_stmt(locals, decl.syntax())]
                    }
                    Some(nodes::ForInit::ExprList(list)) => list
                        .exprs()
                        .map(|expr| {
                            let syntax = expr.syntax().clone();
                            let lowered = self.expr(expr);
                            self.alloc_stmt(Stmt::Expr(lowered), &syntax)
                        })
                        .collect(),
                    None => Vec::new(),
                };
                let condition = s.condition().map(|c| self.expr(c));
                let update = s
                    .for_update()
                    .map(|u| u.exprs().map(|e| self.expr(e)).collect())
                    .unwrap_or_default();
                // The body is the last statement: the initializer may be one too.
                let loop_body = s.syntax().children().filter_map(AstStmt::cast).last();
                Stmt::For {
                    init,
                    condition,
                    update,
                    body: self.opt_stmt(loop_body, &node),
                }
            }
            AstStmt::ForEachStmt(s) => {
                let pat = Pat::Bind {
                    name: name_text(s.name()),
                    ty: declared(child_type(s.syntax())),
                    is_final: is_final(s.modifiers()),
                };
                let variable = self.alloc_pat(pat, s.syntax());
                Stmt::ForEach {
                    variable,
                    iterable: self.opt_expr(s.iterable(), &node),
                    body: self.opt_stmt(s.body(), &node),
                }
            }
            AstStmt::ReturnStmt(s) => Stmt::Return(s.expr().map(|e| self.expr(e))),
            AstStmt::BreakStmt(s) => Stmt::Break(name_text(s.name())),
            AstStmt::ContinueStmt(s) => Stmt::Continue(name_text(s.name())),
            AstStmt::ThrowStmt(s) => Stmt::Throw(self.opt_expr(s.expr(), &node)),
            AstStmt::YieldStmt(s) => Stmt::Yield(self.opt_expr(s.expr(), &node)),
            AstStmt::AssertStmt(s) => Stmt::Assert {
                condition: self.opt_expr(s.condition(), &node),
                detail: s.detail().map(|d| self.expr(d)),
            },
            AstStmt::TryStmt(s) => {
                let resources = s
                    .resource_list()
                    .map(|list| list.resources().map(|r| self.resource(r)).collect())
                    .unwrap_or_default();
                let body = self.opt_block(s.block(), &node);
                let catches = s
                    .catch_clauses()
                    .map(|clause| {
                        let types: Vec<TypeRef> = clause
                            .catch_type()
                            .map(|t| t.types().map(|ty| type_ref(Some(ty))).collect())
                            .unwrap_or_default();
                        let pat = Pat::Bind {
                            name: name_text(clause.name()),
                            ty: (types.len() == 1).then(|| types[0].clone()),
                            is_final: is_final(clause.modifiers()),
                        };
                        let variable = self.alloc_pat(pat, clause.syntax());
                        let body = self.opt_block(clause.block(), clause.syntax());
                        Catch {
                            types,
                            variable,
                            body,
                        }
                    })
                    .collect();
                let finally = s
                    .finally_clause()
                    .map(|f| self.opt_block(f.block(), f.syntax()));
                Stmt::Try {
                    resources,
                    body,
                    catches,
                    finally,
                }
            }
            AstStmt::SwitchStmt(s) => Stmt::Switch {
                scrutinee: self.opt_expr(s.expr(), &node),
                arms: self.arms(s.switch_block()),
            },
            AstStmt::SynchronizedStmt(s) => Stmt::Synchronized {
                lock: self.opt_expr(s.expr(), &node),
                body: self.opt_block(s.block(), &node),
            },
            AstStmt::LabeledStmt(s) => Stmt::Labeled {
                label: name_text(s.name()).unwrap_or_default(),
                body: self.opt_stmt(s.stmt(), &node),
            },
            AstStmt::EmptyStmt(_) => Stmt::Empty,
        };
        self.alloc_stmt(lowered, &node)
    }

    fn locals(&mut self, decl: &nodes::LocalVarDecl) -> Vec<(PatId, Option<ExprId>)> {
        let ty = declared(child_type(decl.syntax()));
        let final_ = is_final(decl.modifiers());
        decl.variable_declarators()
            .map(|declarator| {
                let pat = Pat::Bind {
                    name: name_text(declarator.name()),
                    ty: ty.clone().map(|t| with_dims(t, declarator.dims().count())),
                    is_final: final_,
                };
                let pat = self.alloc_pat(pat, declarator.syntax());
                let init = declarator
                    .variable_init()
                    .map(|init| self.variable_init(init));
                (pat, init)
            })
            .collect()
    }

    fn variable_init(&mut self, init: nodes::VariableInit) -> ExprId {
        match init {
            nodes::VariableInit::Expr(expr) => self.expr(expr),
            nodes::VariableInit::ArrayInit(array) => self.array_init(&array),
        }
    }

    fn array_init(&mut self, array: &nodes::ArrayInit) -> ExprId {
        let items = array
            .variable_inits()
            .map(|init| self.variable_init(init))
            .collect();
        self.alloc_expr(Expr::ArrayInit(items), array.syntax())
    }

    fn resource(&mut self, resource: Resource) -> TryResource {
        match resource {
            Resource::ResourceDecl(decl) => {
                let pat = Pat::Bind {
                    name: name_text(decl.name()),
                    ty: declared(child_type(decl.syntax())),
                    is_final: true,
                };
                let pat = self.alloc_pat(pat, decl.syntax());
                let syntax = decl.syntax().clone();
                TryResource::Decl(pat, self.opt_expr(decl.expr(), &syntax))
            }
            Resource::Expr(expr) => TryResource::Expr(self.expr(expr)),
        }
    }

    fn arms(&mut self, block: Option<nodes::SwitchBlock>) -> Vec<Arm> {
        let Some(block) = block else {
            return Vec::new();
        };
        let mut arms = Vec::new();
        for rule in block.switch_rules() {
            let (labels, guard) = self.labels(rule.switch_label().into_iter());
            let body = if let Some(expr) = rule.expr() {
                ArmBody::Expr(self.expr(expr))
            } else if let Some(block) = rule.block() {
                ArmBody::Stmt(self.block(&block))
            } else if let Some(throw) = rule.throw_stmt() {
                ArmBody::Stmt(self.stmt(AstStmt::ThrowStmt(throw)))
            } else {
                ArmBody::Stmt(self.missing_stmt(rule.syntax()))
            };
            arms.push(Arm {
                labels,
                guard,
                body,
            });
        }
        for group in block.switch_groups() {
            let (labels, guard) = self.labels(group.switch_labels());
            let stmts = group.stmts().map(|stmt| self.stmt(stmt)).collect();
            arms.push(Arm {
                labels,
                guard,
                body: ArmBody::Stmts(stmts),
            });
        }
        // As written: rules and groups do not mix in one switch, so this keeps their order.
        arms
    }

    fn labels(
        &mut self,
        labels: impl Iterator<Item = nodes::SwitchLabel>,
    ) -> (Vec<Label>, Option<ExprId>) {
        let mut found = Vec::new();
        let mut guard = None;
        for label in labels {
            if label.default_kw_token().is_some() {
                found.push(Label::Default);
            }
            for case in label.case_labels() {
                found.push(match case {
                    CaseLabel::Expr(expr) => Label::Expr(self.expr(expr)),
                    CaseLabel::Pattern(pattern) => Label::Pattern(self.pattern(pattern)),
                    CaseLabel::DefaultCaseLabel(_) => Label::Default,
                });
            }
            if let Some(expr) = label.guard().and_then(|g| g.expr()) {
                guard = Some(self.expr(expr));
            }
        }
        (found, guard)
    }

    fn pattern(&mut self, pattern: Pattern) -> PatId {
        match pattern {
            Pattern::TypePattern(p) => {
                let pat = Pat::Bind {
                    name: name_text(p.name()),
                    ty: declared(child_type(p.syntax())),
                    is_final: is_final(p.modifiers()),
                };
                self.alloc_pat(pat, p.syntax())
            }
            Pattern::RecordPattern(p) => {
                let ty = type_ref(child_type(p.syntax()));
                let fields = p.patterns().map(|sub| self.pattern(sub)).collect();
                self.alloc_pat(Pat::Record { ty, fields }, p.syntax())
            }
        }
    }

    fn opt_expr(&mut self, expr: Option<AstExpr>, near: &SyntaxNode) -> ExprId {
        match expr {
            Some(expr) => self.expr(expr),
            None => self.missing_expr(near),
        }
    }

    fn arguments(&mut self, arguments: Option<nodes::Arguments>) -> Vec<ExprId> {
        arguments
            .map(|args| args.exprs().map(|e| self.expr(e)).collect())
            .unwrap_or_default()
    }

    fn expr(&mut self, expr: AstExpr) -> ExprId {
        let node = expr.syntax().clone();
        let lowered = match expr {
            AstExpr::ParenExpr(paren) => {
                // The parenthesized expression stands for its parentheses.
                let inner = self.opt_expr(paren.expr(), &node);
                self.map
                    .expr_of
                    .insert((node.kind(), node.text_range()), inner);
                return inner;
            }
            AstExpr::Literal(literal) => literal_of(&literal),
            AstExpr::NameExpr(name) => Expr::Name(name_text(name.name()).unwrap_or_default()),
            AstExpr::ThisExpr(this) => Expr::This {
                qualifier: this.qualifier().map(|q| self.expr(q)),
            },
            AstExpr::SuperExpr(sup) => Expr::Super {
                qualifier: sup.qualifier().map(|q| self.expr(q)),
            },
            AstExpr::FieldAccess(access) => Expr::Field {
                receiver: self.opt_expr(access.expr(), &node),
                name: name_text(access.name()).unwrap_or_default(),
            },
            AstExpr::MethodCall(call) => Expr::Call {
                receiver: call.receiver().map(|r| self.expr(r)),
                type_args: type_args(call.type_args()),
                name: name_text(call.name()).unwrap_or_default(),
                args: self.arguments(call.arguments()),
            },
            AstExpr::ConstructorCall(call) => Expr::ConstructorCall {
                qualifier: call.qualifier().map(|q| self.expr(q)),
                is_super: call.super_kw_token().is_some(),
                args: self.arguments(call.arguments()),
            },
            AstExpr::NewExpr(new) => Expr::New {
                outer: new.outer().map(|o| self.expr(o)),
                ty: type_ref(child_type(new.syntax())),
                args: self.arguments(new.arguments()),
                anonymous: new.class_body().is_some(),
            },
            AstExpr::ArrayCreation(array) => {
                let sizes: Vec<ExprId> = array
                    .dim_exprs()
                    .map(|dim| {
                        let syntax = dim.syntax().clone();
                        self.opt_expr(dim.expr(), &syntax)
                    })
                    .collect();
                let dims = sizes.len() + array.dims().count();
                let init = array.array_init().map(|init| self.array_init(&init));
                Expr::NewArray {
                    element: type_ref(child_type(array.syntax())),
                    sizes,
                    dims,
                    init,
                }
            }
            AstExpr::ArrayAccess(access) => Expr::Index {
                array: self.opt_expr(access.array(), &node),
                index: self.opt_expr(access.index(), &node),
            },
            AstExpr::MethodRef(reference) => {
                let receiver = match (child_type(reference.syntax()), reference.expr()) {
                    (Some(ty), _) => RefReceiver::Type(type_ref(Some(ty))),
                    (None, Some(expr)) => RefReceiver::Expr(self.expr(expr)),
                    (None, None) => RefReceiver::Expr(self.missing_expr(&node)),
                };
                let name = if reference.new_kw_token().is_some() {
                    "new".to_string()
                } else {
                    name_text(reference.name()).unwrap_or_default()
                };
                Expr::MethodRef {
                    receiver,
                    type_args: type_args(reference.type_args()),
                    name,
                }
            }
            AstExpr::ClassLiteral(literal) => Expr::ClassLiteral(class_literal(literal.syntax())),
            AstExpr::LambdaExpr(lambda) => self.lambda(&lambda),
            AstExpr::CastExpr(cast) => Expr::Cast {
                types: cast.types().map(|t| type_ref(Some(t))).collect(),
                expr: self.opt_expr(cast.expr(), &node),
            },
            AstExpr::PrefixExpr(prefix) => Expr::Unary {
                op: prefix
                    .op()
                    .map(|t| t.text().to_string())
                    .unwrap_or_default(),
                prefix: true,
                expr: self.opt_expr(prefix.expr(), &node),
            },
            AstExpr::PostfixExpr(postfix) => Expr::Unary {
                op: postfix
                    .op()
                    .map(|t| t.text().to_string())
                    .unwrap_or_default(),
                prefix: false,
                expr: self.opt_expr(postfix.expr(), &node),
            },
            AstExpr::BinaryExpr(binary) => Expr::Binary {
                op: binary
                    .op()
                    .map(|t| t.text().to_string())
                    .unwrap_or_default(),
                lhs: self.opt_expr(binary.lhs(), &node),
                rhs: self.opt_expr(binary.rhs(), &node),
            },
            AstExpr::InstanceofExpr(test) => {
                let expr = self.opt_expr(test.expr(), &node);
                let pattern = match test.pattern() {
                    Some(pattern) => self.pattern(pattern),
                    None => {
                        // `e instanceof T`: a test without a binding.
                        let ty = child_type(test.syntax()).map(|t| type_ref(Some(t)));
                        let pat = Pat::Bind {
                            name: None,
                            ty,
                            is_final: false,
                        };
                        self.alloc_pat(pat, &node)
                    }
                };
                Expr::InstanceOf { expr, pattern }
            }
            AstExpr::ConditionalExpr(conditional) => Expr::Conditional {
                condition: self.opt_expr(conditional.condition(), &node),
                then: self.opt_expr(conditional.then(), &node),
                otherwise: self.opt_expr(conditional.otherwise(), &node),
            },
            AstExpr::AssignExpr(assign) => Expr::Assign {
                op: assign
                    .op()
                    .map(|t| t.text().to_string())
                    .unwrap_or_default(),
                target: self.opt_expr(assign.lhs(), &node),
                value: self.opt_expr(assign.rhs(), &node),
            },
            AstExpr::SwitchExpr(switch) => Expr::Switch {
                scrutinee: self.opt_expr(switch.expr(), &node),
                arms: self.arms(switch.switch_block()),
            },
        };
        self.alloc_expr(lowered, &node)
    }

    fn lambda(&mut self, lambda: &nodes::LambdaExpr) -> Expr {
        let mut params = Vec::new();
        if let Some(list) = lambda.lambda_params() {
            if let Some(name) = list.name() {
                // `x -> ...`
                let pat = Pat::Bind {
                    name: name_text(Some(name.clone())),
                    ty: None,
                    is_final: false,
                };
                params.push(self.alloc_pat(pat, name.syntax()));
            }
            for param in list.lambda_params() {
                // `(a, b) -> ...`: no type, inferred like `var`.
                let ty = child_type(param.syntax())
                    .and_then(|t| declared(Some(t)))
                    .map(|t| with_dims(t, param.dims().count()))
                    .map(|t| {
                        if param.dot3_token().is_some() {
                            TypeRef::Array(Box::new(t))
                        } else {
                            t
                        }
                    });
                let pat = Pat::Bind {
                    name: name_text(param.name()),
                    ty,
                    is_final: is_final(param.modifiers()),
                };
                params.push(self.alloc_pat(pat, param.syntax()));
            }
        }
        let body = if let Some(block) = lambda.block() {
            LambdaBody::Block(self.block(&block))
        } else {
            LambdaBody::Expr(self.opt_expr(lambda.expr(), lambda.syntax()))
        };
        Expr::Lambda { params, body }
    }
}

fn local_class(node: &SyntaxNode) -> Stmt {
    let name = node
        .children()
        .find_map(nodes::Name::cast)
        .and_then(|name| Some(name.ident_token()?.text().to_string()))
        .unwrap_or_default();
    Stmt::LocalClass {
        kind: node.kind(),
        name,
    }
}

fn literal_of(literal: &nodes::Literal) -> Expr {
    let token = literal
        .syntax()
        .children_with_tokens()
        .filter_map(|element| element.into_token())
        .find(|token| {
            !matches!(
                token.kind(),
                WHITESPACE | LINE_COMMENT | BLOCK_COMMENT | DOC_COMMENT
            )
        });
    let Some(token) = token else {
        return Expr::Missing;
    };
    let kind = match token.kind() {
        INT_LITERAL => LiteralKind::Int,
        LONG_LITERAL => LiteralKind::Long,
        FLOAT_LITERAL => LiteralKind::Float,
        DOUBLE_LITERAL => LiteralKind::Double,
        CHAR_LITERAL => LiteralKind::Char,
        STRING_LITERAL => LiteralKind::String,
        TEXT_BLOCK => LiteralKind::TextBlock,
        TRUE_KW => LiteralKind::True,
        FALSE_KW => LiteralKind::False,
        NULL_KW => LiteralKind::Null,
        _ => return Expr::Missing,
    };
    Expr::Literal {
        kind,
        text: token.text().to_string(),
    }
}

/// The type of `T.class`: the type written, or the name before `.class` as a class.
fn class_literal(node: &SyntaxNode) -> TypeRef {
    if let Some(ty) = child_type(node) {
        return type_ref(Some(ty));
    }
    let name: String = node
        .children()
        .flat_map(|child| child.descendants_with_tokens())
        .filter_map(|element| element.into_token())
        .filter(|token| matches!(token.kind(), IDENT | DOT))
        .map(|token| token.text().to_string())
        .collect();
    if name.is_empty() {
        TypeRef::Unknown
    } else {
        TypeRef::Class(ClassRef::named(name))
    }
}

#[cfg(test)]
#[path = "body_test.rs"]
mod tests;
