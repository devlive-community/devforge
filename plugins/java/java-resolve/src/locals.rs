//! Local names in a body (JLS 6.3): what each simple name of an expression stands for when it
//! is a local variable, a parameter or a pattern variable, the labeled statement a `break` or
//! `continue` names, and the local class a type name in the body stands for.
//!
//! A local variable is in scope from its declaration (its own initializer included) to the
//! end of its block; a `for` loop's, a resource's, a catch's and a lambda's variables in
//! their statement or body. Pattern variables follow the flow (JLS 6.3.1): `e instanceof T t`
//! introduces `t` where `e` is true, `!` swaps true and false, `a && b` sees `a`'s true ones
//! in `b` and introduces both sides' when true, `a || b` likewise for false, `c ? x : y` sees
//! `c`'s true ones in `x` and false ones in `y`. An `if` introduces its condition's true ones
//! in its then branch, its false ones in its else branch, and in the statements after it when
//! the then branch cannot complete normally and there is no else; a `while` its true ones in
//! its body and, without a `break`, its false ones after it. A switch case's pattern
//! variables are in its guard and its body.
//!
//! A name in no local scope is left to the members and types around the body. For a body in a
//! local or anonymous class, the variables in scope where that class is declared are kept
//! ([`BodyNames::class_scope`]): what a name of the class's bodies stands for when neither those
//! bodies nor the class's members declare it (a captured variable).

use std::collections::HashMap;

use devforge_java_hir::{
    ArmBody, Body, BodyRoot, Expr, ExprId, Label, LambdaBody, Pat, PatId, Stmt, StmtId, TryResource,
};
use devforge_java_stubs::TypeRef;

/// Where a class is declared in a body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ClassAt {
    /// A local class, interface, enum or record: its statement.
    Local(StmtId),
    /// An anonymous class: its `new`.
    Anonymous(ExprId),
}

/// What a simple name in an expression stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameRef {
    /// A parameter, local variable or pattern variable: its binding.
    Local(PatId),
    /// Not a local: a field, a type or a package, from around the body.
    Outside,
}

/// The local names of a body resolved.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BodyNames {
    /// Each `Expr::Name` of the body.
    pub names: HashMap<ExprId, NameRef>,
    /// Each `break` and `continue` with a label: the labeled statement.
    pub labels: HashMap<StmtId, StmtId>,
    /// Each local class declaration a type in the body names: for a `new`, a cast, a class
    /// literal or an instanceof as an expression, and for a binding's declared type.
    pub expr_classes: HashMap<ExprId, StmtId>,
    pub pat_classes: HashMap<PatId, StmtId>,
    /// The variables in scope where each local or anonymous class is declared, by name.
    pub class_scopes: HashMap<ClassAt, HashMap<String, PatId>>,
}

impl BodyNames {
    /// The local names of `body`.
    pub fn resolve(body: &Body) -> Self {
        let mut walk = Walk {
            body,
            out: Self::default(),
            frames: vec![Frame::default()],
            labels: Vec::new(),
        };
        for &param in &body.params {
            walk.bind(param);
        }
        match &body.root {
            Some(BodyRoot::Block(root)) => walk.stmt(*root),
            Some(BodyRoot::Expr(root)) => {
                walk.expr(*root);
            }
            None => {}
        }
        walk.out
    }

    /// What the simple name `expr` stands for; none when it is not a name.
    pub fn name(&self, expr: ExprId) -> Option<NameRef> {
        self.names.get(&expr).copied()
    }

    /// The variable `name` stands for in the bodies of the class declared at `at`, when they
    /// and the class's members do not declare it: one in scope where the class is declared.
    pub fn class_scope(&self, at: ClassAt, name: &str) -> Option<PatId> {
        self.class_scopes.get(&at)?.get(name).copied()
    }
}

#[derive(Debug, Default, Clone)]
struct Frame {
    variables: Vec<(String, PatId)>,
    classes: Vec<(String, StmtId)>,
}

/// The pattern variables an expression introduces when true and when false.
#[derive(Debug, Default, Clone)]
struct Flow {
    when_true: Vec<PatId>,
    when_false: Vec<PatId>,
}

struct Walk<'a> {
    body: &'a Body,
    out: BodyNames,
    frames: Vec<Frame>,
    /// The labeled statements around, innermost last.
    labels: Vec<(String, StmtId)>,
}

impl Walk<'_> {
    fn push(&mut self) {
        self.frames.push(Frame::default());
    }

    fn pop(&mut self) {
        self.frames.pop();
    }

    /// Puts the variables `pat` binds in scope in the innermost frame.
    fn bind(&mut self, pat: PatId) {
        let mut found = Vec::new();
        self.bindings(pat, &mut found);
        if let Some(frame) = self.frames.last_mut() {
            frame.variables.extend(found);
        }
        self.pat_type(pat);
    }

    fn bind_all(&mut self, pats: &[PatId]) {
        for &pat in pats {
            self.bind(pat);
        }
    }

    fn bindings(&self, pat: PatId, found: &mut Vec<(String, PatId)>) {
        match &self.body[pat] {
            Pat::Bind {
                name: Some(name), ..
            } if name != "_" => found.push((name.clone(), pat)),
            Pat::Record { fields, .. } => {
                for &field in fields {
                    self.bindings(field, found);
                }
            }
            _ => {}
        }
    }

    /// The local class a pattern's declared type names, if any.
    fn pat_type(&mut self, pat: PatId) {
        let ty = match &self.body[pat] {
            Pat::Bind { ty: Some(ty), .. } | Pat::Record { ty, .. } => ty,
            _ => return,
        };
        if let Some(class) = self.local_class(ty) {
            self.out.pat_classes.insert(pat, class);
        }
    }

    fn local_class(&self, ty: &TypeRef) -> Option<StmtId> {
        let name = match ty {
            TypeRef::Class(class) if !class.name.contains('.') => class.name.as_str(),
            TypeRef::Array(element) => return self.local_class(element),
            _ => return None,
        };
        self.frames.iter().rev().find_map(|frame| {
            frame
                .classes
                .iter()
                .rev()
                .find(|(n, _)| n == name)
                .map(|(_, id)| *id)
        })
    }

    /// Every variable in scope, the innermost of a name.
    fn visible(&self) -> HashMap<String, PatId> {
        let mut visible = HashMap::new();
        for frame in &self.frames {
            for (name, pat) in &frame.variables {
                visible.insert(name.clone(), *pat);
            }
        }
        visible
    }

    fn lookup(&self, name: &str) -> NameRef {
        self.frames
            .iter()
            .rev()
            .find_map(|frame| {
                frame
                    .variables
                    .iter()
                    .rev()
                    .find(|(n, _)| n == name)
                    .map(|(_, pat)| NameRef::Local(*pat))
            })
            .unwrap_or(NameRef::Outside)
    }

    /// Statements of a block, in a frame of their own.
    fn block(&mut self, stmts: &[StmtId]) {
        self.push();
        for &stmt in stmts {
            if let Some(after) = self.stmt_flow(stmt) {
                // What the statement introduces for the rest of the block.
                self.bind_all(&after);
            }
        }
        self.pop();
    }

    fn stmt(&mut self, stmt: StmtId) {
        self.push();
        if let Some(after) = self.stmt_flow(stmt) {
            self.bind_all(&after);
        }
        self.pop();
    }

    /// Walks a statement; answers the pattern variables it introduces in the statements
    /// after it.
    fn stmt_flow(&mut self, id: StmtId) -> Option<Vec<PatId>> {
        let body = self.body;
        match &body[id] {
            Stmt::Missing | Stmt::Empty => None,
            Stmt::Block(stmts) => {
                self.block(stmts);
                None
            }
            Stmt::Local(variables) => {
                for (pat, init) in variables {
                    self.bind(*pat);
                    if let Some(init) = init {
                        self.expr(*init);
                    }
                }
                None
            }
            Stmt::LocalClass { name, .. } => {
                if let Some(frame) = self.frames.last_mut() {
                    frame.classes.push((name.clone(), id));
                }
                let visible = self.visible();
                self.out.class_scopes.insert(ClassAt::Local(id), visible);
                None
            }
            Stmt::Expr(expr) => {
                self.expr(*expr);
                None
            }
            Stmt::If {
                condition,
                then,
                otherwise,
            } => {
                let flow = self.expr(*condition);
                self.scoped(&flow.when_true, |walk| walk.stmt(*then));
                if let Some(otherwise) = otherwise {
                    self.scoped(&flow.when_false, |walk| walk.stmt(*otherwise));
                    None
                } else if !self.completes(*then) {
                    Some(flow.when_false)
                } else {
                    None
                }
            }
            Stmt::While {
                condition,
                body: loop_body,
            } => {
                let flow = self.expr(*condition);
                self.scoped(&flow.when_true, |walk| walk.stmt(*loop_body));
                (!self.breaks(*loop_body)).then_some(flow.when_false)
            }
            Stmt::Do {
                body: loop_body,
                condition,
            } => {
                self.stmt(*loop_body);
                let flow = self.expr(*condition);
                (!self.breaks(*loop_body)).then_some(flow.when_false)
            }
            Stmt::For {
                init,
                condition,
                update,
                body: loop_body,
            } => {
                self.push();
                for &stmt in init {
                    let _ = self.stmt_flow(stmt);
                }
                let flow = condition.map(|c| self.expr(c)).unwrap_or_default();
                self.scoped(&flow.when_true, |walk| {
                    walk.stmt(*loop_body);
                    for &expr in update {
                        walk.expr(expr);
                    }
                });
                self.pop();
                None
            }
            Stmt::ForEach {
                variable,
                iterable,
                body: loop_body,
            } => {
                self.expr(*iterable);
                self.push();
                self.bind(*variable);
                self.stmt(*loop_body);
                self.pop();
                None
            }
            Stmt::Return(expr) => {
                if let Some(expr) = expr {
                    self.expr(*expr);
                }
                None
            }
            Stmt::Throw(expr) | Stmt::Yield(expr) => {
                self.expr(*expr);
                None
            }
            Stmt::Break(label) | Stmt::Continue(label) => {
                if let Some(label) = label
                    && let Some((_, target)) = self.labels.iter().rev().find(|(n, _)| n == label)
                {
                    self.out.labels.insert(id, *target);
                }
                None
            }
            Stmt::Assert { condition, detail } => {
                let flow = self.expr(*condition);
                if let Some(detail) = detail {
                    self.scoped(&flow.when_false, |walk| {
                        walk.expr(*detail);
                    });
                }
                None
            }
            Stmt::Try {
                resources,
                body: try_body,
                catches,
                finally,
            } => {
                self.push();
                for resource in resources {
                    match resource {
                        TryResource::Decl(pat, init) => {
                            self.expr(*init);
                            self.bind(*pat);
                        }
                        TryResource::Expr(expr) => {
                            self.expr(*expr);
                        }
                    }
                }
                self.stmt(*try_body);
                self.pop();
                for catch in catches {
                    self.push();
                    self.bind(catch.variable);
                    self.stmt(catch.body);
                    self.pop();
                }
                if let Some(finally) = finally {
                    self.stmt(*finally);
                }
                None
            }
            Stmt::Switch { scrutinee, arms } => {
                self.expr(*scrutinee);
                self.arms(arms);
                None
            }
            Stmt::Synchronized {
                lock,
                body: guarded,
            } => {
                self.expr(*lock);
                self.stmt(*guarded);
                None
            }
            Stmt::Labeled {
                label,
                body: labeled,
            } => {
                self.labels.push((label.clone(), id));
                let after = self.stmt_flow(*labeled);
                self.labels.pop();
                after
            }
        }
    }

    /// Runs `f` with the pattern variables `pats` in scope.
    fn scoped(&mut self, pats: &[PatId], f: impl FnOnce(&mut Self)) {
        self.push();
        for &pat in pats {
            let mut found = Vec::new();
            self.bindings(pat, &mut found);
            if let Some(frame) = self.frames.last_mut() {
                frame.variables.extend(found);
            }
        }
        f(self);
        self.pop();
    }

    /// Whether statement `id` can complete normally, as far as its shape tells: a `return`,
    /// `throw`, `break`, `continue` or `yield`, or a block ending in one, cannot.
    fn completes(&self, id: StmtId) -> bool {
        match &self.body[id] {
            Stmt::Return(_)
            | Stmt::Throw(_)
            | Stmt::Break(_)
            | Stmt::Continue(_)
            | Stmt::Yield(_) => false,
            Stmt::Block(stmts) => stmts.last().is_none_or(|&last| self.completes(last)),
            Stmt::If {
                then,
                otherwise: Some(otherwise),
                ..
            } => self.completes(*then) || self.completes(*otherwise),
            _ => true,
        }
    }

    /// Whether a loop body has a `break` for the loop: one not inside a nested loop or switch.
    fn breaks(&self, id: StmtId) -> bool {
        match &self.body[id] {
            Stmt::Break(None) => true,
            Stmt::Block(stmts) => stmts.iter().any(|&s| self.breaks(s)),
            Stmt::If {
                then, otherwise, ..
            } => self.breaks(*then) || otherwise.is_some_and(|o| self.breaks(o)),
            Stmt::Labeled { body, .. } | Stmt::Synchronized { body, .. } => self.breaks(*body),
            Stmt::Try {
                body,
                catches,
                finally,
                ..
            } => {
                self.breaks(*body)
                    || catches.iter().any(|c| self.breaks(c.body))
                    || finally.is_some_and(|f| self.breaks(f))
            }
            _ => false,
        }
    }

    fn arms(&mut self, arms: &[devforge_java_hir::Arm]) {
        for arm in arms {
            self.push();
            for label in &arm.labels {
                match label {
                    Label::Expr(expr) => {
                        self.expr(*expr);
                    }
                    Label::Pattern(pat) => self.bind(*pat),
                    Label::Default => {}
                }
            }
            if let Some(guard) = arm.guard {
                let flow = self.expr(guard);
                self.scoped(&flow.when_true, |walk| walk.arm_body(&arm.body));
            } else {
                self.arm_body(&arm.body);
            }
            self.pop();
        }
    }

    fn arm_body(&mut self, body: &ArmBody) {
        match body {
            ArmBody::Expr(expr) => {
                self.expr(*expr);
            }
            ArmBody::Stmt(stmt) => self.stmt(*stmt),
            ArmBody::Stmts(stmts) => {
                for &stmt in stmts {
                    if let Some(after) = self.stmt_flow(stmt) {
                        self.bind_all(&after);
                    }
                }
            }
        }
    }

    /// Walks an expression; answers what it introduces when true and when false.
    fn expr(&mut self, id: ExprId) -> Flow {
        let body = self.body;
        match &body[id] {
            Expr::Missing | Expr::Literal { .. } => Flow::default(),
            Expr::Name(name) => {
                let found = self.lookup(name);
                self.out.names.insert(id, found);
                Flow::default()
            }
            Expr::This { qualifier } | Expr::Super { qualifier } => {
                if let Some(q) = qualifier {
                    self.expr(*q);
                }
                Flow::default()
            }
            Expr::Field { receiver, .. } => {
                self.expr(*receiver);
                Flow::default()
            }
            Expr::Call { receiver, args, .. } => {
                if let Some(receiver) = receiver {
                    self.expr(*receiver);
                }
                self.exprs(args);
                Flow::default()
            }
            Expr::ConstructorCall {
                qualifier, args, ..
            } => {
                if let Some(q) = qualifier {
                    self.expr(*q);
                }
                self.exprs(args);
                Flow::default()
            }
            Expr::New {
                outer,
                ty,
                args,
                anonymous,
            } => {
                if let Some(outer) = outer {
                    self.expr(*outer);
                }
                self.exprs(args);
                self.expr_type(id, ty);
                if *anonymous {
                    let visible = self.visible();
                    self.out
                        .class_scopes
                        .insert(ClassAt::Anonymous(id), visible);
                }
                Flow::default()
            }
            Expr::NewArray {
                element,
                sizes,
                init,
                ..
            } => {
                self.exprs(sizes);
                if let Some(init) = init {
                    self.expr(*init);
                }
                self.expr_type(id, element);
                Flow::default()
            }
            Expr::ArrayInit(items) => {
                self.exprs(items);
                Flow::default()
            }
            Expr::Index { array, index } => {
                self.expr(*array);
                self.expr(*index);
                Flow::default()
            }
            Expr::MethodRef { receiver, .. } => {
                match receiver {
                    devforge_java_hir::RefReceiver::Expr(expr) => {
                        self.expr(*expr);
                    }
                    devforge_java_hir::RefReceiver::Type(ty) => self.expr_type(id, ty),
                }
                Flow::default()
            }
            Expr::ClassLiteral(ty) => {
                self.expr_type(id, ty);
                Flow::default()
            }
            Expr::Lambda {
                params,
                body: lambda,
            } => {
                self.push();
                self.bind_all(params);
                match lambda {
                    LambdaBody::Expr(expr) => {
                        self.expr(*expr);
                    }
                    LambdaBody::Block(block) => self.stmt(*block),
                }
                self.pop();
                Flow::default()
            }
            Expr::Cast { types, expr } => {
                if let Some(ty) = types.first() {
                    self.expr_type(id, ty);
                }
                self.expr(*expr)
            }
            Expr::Unary { op, expr, .. } => {
                let flow = self.expr(*expr);
                if op == "!" {
                    Flow {
                        when_true: flow.when_false,
                        when_false: flow.when_true,
                    }
                } else {
                    Flow::default()
                }
            }
            Expr::Binary { op, lhs, rhs } => {
                let left = self.expr(*lhs);
                match op.as_str() {
                    "&&" => {
                        let mut right = Flow::default();
                        self.scoped(&left.when_true, |walk| right = walk.expr(*rhs));
                        let mut when_true = left.when_true;
                        when_true.extend(right.when_true);
                        Flow {
                            when_true,
                            when_false: Vec::new(),
                        }
                    }
                    "||" => {
                        let mut right = Flow::default();
                        self.scoped(&left.when_false, |walk| right = walk.expr(*rhs));
                        let mut when_false = left.when_false;
                        when_false.extend(right.when_false);
                        Flow {
                            when_true: Vec::new(),
                            when_false,
                        }
                    }
                    _ => {
                        self.expr(*rhs);
                        Flow::default()
                    }
                }
            }
            Expr::InstanceOf { expr, pattern } => {
                self.expr(*expr);
                self.pat_type(*pattern);
                let mut when_true = Vec::new();
                let mut found = Vec::new();
                self.bindings(*pattern, &mut found);
                if !found.is_empty() {
                    when_true.push(*pattern);
                }
                Flow {
                    when_true,
                    when_false: Vec::new(),
                }
            }
            Expr::Conditional {
                condition,
                then,
                otherwise,
            } => {
                let flow = self.expr(*condition);
                self.scoped(&flow.when_true, |walk| {
                    walk.expr(*then);
                });
                self.scoped(&flow.when_false, |walk| {
                    walk.expr(*otherwise);
                });
                Flow::default()
            }
            Expr::Assign { target, value, .. } => {
                self.expr(*target);
                self.expr(*value);
                Flow::default()
            }
            Expr::Switch { scrutinee, arms } => {
                self.expr(*scrutinee);
                self.arms(arms);
                Flow::default()
            }
        }
    }

    fn exprs(&mut self, exprs: &[ExprId]) {
        for &expr in exprs {
            self.expr(expr);
        }
    }

    fn expr_type(&mut self, id: ExprId, ty: &TypeRef) {
        if let Some(class) = self.local_class(ty) {
            self.out.expr_classes.insert(id, class);
        }
    }
}

#[cfg(test)]
#[path = "locals_test.rs"]
mod tests;
