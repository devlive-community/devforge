//! Java's control flow over a lowered [`Body`]: which statements can be reached and which can
//! complete normally (JLS 14.22), and which local variables are definitely assigned where
//! they are read (JLS 16).
//!
//! [`check`] finds three problems the compiler rejects:
//!
//! - a statement that cannot be reached, such as one after `return` in the same block;
//! - a method that must return a value but whose body can complete normally;
//! - a local variable read before it is definitely assigned.
//!
//! Some answers depend on whether a condition is a constant expression: `while (true)` cannot
//! complete normally, and nothing after `if (DEBUG) x = 1;` needs `x` to be assigned when
//! `DEBUG` is the constant `true`. Literals, `final` locals with constant initializers and
//! the operators between them are known here; for another name the caller tells whether it
//! may be a constant variable. When the answer turns on such a name the body gets no
//! problems: they are only reported when they are certain. A body with missing pieces gets none
//! either; the caller leaves out bodies whose syntax has errors.
//!
//! Bodies of local and anonymous classes are not part of a body here; lambdas are, and read
//! the variables around them as they stand where the lambda is written.

use std::collections::HashMap;

use devforge_java_hir::{
    ArmBody, Body, BodyRoot, Expr, ExprId, Label, LambdaBody, LiteralKind, Pat, PatId, Stmt,
    StmtId, TryResource,
};

/// A problem of a body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// A statement that cannot be reached.
    Unreachable(StmtId),
    /// The body can complete normally although it must return a value.
    MissingReturn,
    /// A local variable read before it is definitely assigned.
    Unassigned { expr: ExprId, name: String },
}

/// The problems of `body`. `returns_value` says the body is a method's that must return a
/// value; `maybe_constant` tells whether a name that is not a local variable (a field, or the
/// last name of `a.b`) may be a constant variable.
pub fn check(
    body: &Body,
    returns_value: bool,
    maybe_constant: &dyn Fn(&str) -> bool,
) -> Vec<Problem> {
    let Some(root) = body.root.clone() else {
        return Vec::new();
    };
    if body.exprs().any(|(_, e)| matches!(e, Expr::Missing))
        || body.stmts().any(|(_, s)| matches!(s, Stmt::Missing))
        || body.pats().any(|(_, p)| matches!(p, Pat::Missing))
    {
        return Vec::new();
    }
    let mut tracked = HashMap::new();
    for (_, stmt) in body.stmts() {
        if let Stmt::Local(decls) = stmt {
            for (pat, _) in decls {
                let next = tracked.len();
                tracked.entry(*pat).or_insert(next);
            }
        }
    }
    let mut flow = Analyzer {
        body,
        maybe_constant,
        words: tracked.len().div_ceil(64).max(1),
        tracked,
        constants: HashMap::new(),
        scopes: vec![Vec::new()],
        targets: Vec::new(),
        finallies: Vec::new(),
        problems: Vec::new(),
        uncertain: false,
    };
    let start = flow.live();
    match root {
        BodyRoot::Block(block) => {
            let end = flow.stmt(block, start);
            if returns_value && end.live {
                flow.problems.push(Problem::MissingReturn);
            }
        }
        BodyRoot::Expr(expr) => {
            flow.expr(expr, start);
        }
    }
    if flow.uncertain {
        return Vec::new();
    }
    flow.problems
}

/// What is known at a point: whether it can be reached, and which tracked variables are
/// definitely assigned there. Where it cannot be reached every variable counts as assigned
/// (JLS 16: "vacuously").
#[derive(Debug, Clone, PartialEq, Eq)]
struct Flow {
    live: bool,
    assigned: Vec<u64>,
}

impl Flow {
    fn is_assigned(&self, index: usize) -> bool {
        self.assigned[index / 64] & (1 << (index % 64)) != 0
    }

    fn assign(&mut self, index: usize) {
        self.assigned[index / 64] |= 1 << (index % 64);
    }

    fn unassign(&mut self, index: usize) {
        self.assigned[index / 64] &= !(1 << (index % 64));
    }

    /// Where either of two paths leads.
    fn join(self, other: Flow) -> Flow {
        match (self.live, other.live) {
            (false, _) => other,
            (_, false) => self,
            _ => Flow {
                live: true,
                assigned: self
                    .assigned
                    .iter()
                    .zip(&other.assigned)
                    .map(|(a, b)| a & b)
                    .collect(),
            },
        }
    }

    /// `self` with what `finally` assigns as well, when a jump passes through it.
    fn through(mut self, finally: &Flow) -> Flow {
        if !finally.live {
            return Flow {
                live: false,
                assigned: vec![u64::MAX; self.assigned.len()],
            };
        }
        for (a, f) in self.assigned.iter_mut().zip(&finally.assigned) {
            *a |= f;
        }
        self
    }
}

/// Whether a condition is a constant expression, and its value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Constant {
    True,
    False,
    No,
    /// It may be one: a name the caller cannot rule out.
    Maybe,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TargetKind {
    Loop,
    Switch,
    SwitchExpr,
    Labeled,
}

/// What a `break`, `continue` or `yield` leaves.
struct Target {
    kind: TargetKind,
    label: Option<String>,
    breaks: Option<Flow>,
    continues: Option<Flow>,
}

/// A `finally` block the code is in: what it assigns, and how many targets were outside it.
struct Finally {
    targets: usize,
    effect: Flow,
}

struct Analyzer<'a> {
    body: &'a Body,
    maybe_constant: &'a dyn Fn(&str) -> bool,
    words: usize,
    /// The local variables declared by local variable declarations, with their bit.
    tracked: HashMap<PatId, usize>,
    /// The values of `final` boolean locals with a constant initializer.
    constants: HashMap<usize, bool>,
    /// The tracked variables in scope by name, innermost last.
    scopes: Vec<Vec<(String, usize)>>,
    targets: Vec<Target>,
    finallies: Vec<Finally>,
    problems: Vec<Problem>,
    uncertain: bool,
}

fn add(slot: &mut Option<Flow>, flow: Flow) {
    *slot = Some(match slot.take() {
        Some(old) => old.join(flow),
        None => flow,
    });
}

impl Analyzer<'_> {
    fn live(&self) -> Flow {
        Flow {
            live: true,
            assigned: vec![0; self.words],
        }
    }

    fn dead(&self) -> Flow {
        Flow {
            live: false,
            assigned: vec![u64::MAX; self.words],
        }
    }

    fn lookup(&self, name: &str) -> Option<usize> {
        self.scopes
            .iter()
            .rev()
            .flat_map(|scope| scope.iter().rev())
            .find(|(n, _)| n == name)
            .map(|(_, index)| *index)
    }

    fn scoped<T>(&mut self, run: impl FnOnce(&mut Self) -> T) -> T {
        self.scopes.push(Vec::new());
        let result = run(self);
        self.scopes.pop();
        result
    }

    // --- Statements ---

    /// The flow after `id`, reached with `flow`.
    fn stmt(&mut self, id: StmtId, flow: Flow) -> Flow {
        let body = self.body;
        match &body[id] {
            Stmt::Missing | Stmt::Empty | Stmt::LocalClass { .. } => flow,
            Stmt::Block(stmts) => self.scoped(|a| a.stmts(stmts, flow)),
            Stmt::Local(decls) => {
                let mut flow = flow;
                for (pat, init) in decls {
                    let Some(&index) = self.tracked.get(pat) else {
                        continue;
                    };
                    let (name, is_final) = match &body[*pat] {
                        Pat::Bind { name, is_final, .. } => (name.clone(), *is_final),
                        _ => (None, false),
                    };
                    if let Some(name) = name {
                        self.scopes.last_mut().expect("scope").push((name, index));
                    }
                    self.constants.remove(&index);
                    flow.unassign(index);
                    if let Some(init) = init {
                        flow = self.expr(*init, flow);
                        flow.assign(index);
                        if is_final {
                            match self.constant(*init) {
                                Constant::True => {
                                    self.constants.insert(index, true);
                                }
                                Constant::False => {
                                    self.constants.insert(index, false);
                                }
                                _ => {}
                            }
                        }
                    }
                }
                flow
            }
            Stmt::Expr(expr) => self.expr(*expr, flow),
            Stmt::If {
                condition,
                then,
                otherwise,
            } => {
                let reachable = flow.live;
                let (mut yes, mut no) = self.cond(*condition, flow);
                // The branches count as reachable whatever the condition (JLS 14.22).
                yes.live = reachable;
                no.live = reachable;
                let after_then = self.stmt(*then, yes);
                match otherwise {
                    Some(otherwise) => {
                        let after_else = self.stmt(*otherwise, no);
                        after_then.join(after_else)
                    }
                    None => after_then.join(no),
                }
            }
            Stmt::While { condition, body } => {
                let label = self.label_for(id);
                self.targets.push(target(TargetKind::Loop, label));
                let (yes, no) = self.cond(*condition, flow);
                self.reach(*body, yes);
                let target = self.targets.pop().expect("target");
                match target.breaks {
                    Some(breaks) => no.join(breaks),
                    None => no,
                }
            }
            Stmt::Do { body, condition } => {
                let label = self.label_for(id);
                self.targets.push(target(TargetKind::Loop, label));
                let after_body = self.stmt(*body, flow);
                let continues = self.targets.last_mut().expect("target").continues.take();
                let before = match continues {
                    Some(continues) => after_body.join(continues),
                    None => after_body,
                };
                let (_, no) = self.cond(*condition, before);
                let target = self.targets.pop().expect("target");
                match target.breaks {
                    Some(breaks) => no.join(breaks),
                    None => no,
                }
            }
            Stmt::For {
                init,
                condition,
                update,
                body,
            } => {
                let label = self.label_for(id);
                self.scoped(|a| {
                    let flow = a.stmts_plain(init, flow);
                    a.targets.push(target(TargetKind::Loop, label));
                    let (yes, no) = match condition {
                        Some(condition) => a.cond(*condition, flow),
                        None => {
                            let dead = a.dead();
                            (flow, dead)
                        }
                    };
                    let after_body = a.reach(*body, yes);
                    let continues = a.targets.last_mut().expect("target").continues.take();
                    let mut next = match continues {
                        Some(continues) => after_body.join(continues),
                        None => after_body,
                    };
                    for update in update {
                        next = a.expr(*update, next);
                    }
                    let target = a.targets.pop().expect("target");
                    match target.breaks {
                        Some(breaks) => no.join(breaks),
                        None => no,
                    }
                })
            }
            Stmt::ForEach { iterable, body, .. } => {
                let label = self.label_for(id);
                let flow = self.expr(*iterable, flow);
                self.targets.push(target(TargetKind::Loop, label));
                self.scoped(|a| a.stmt(*body, flow.clone()));
                let target = self.targets.pop().expect("target");
                match target.breaks {
                    Some(breaks) => flow.join(breaks),
                    None => flow,
                }
            }
            Stmt::Labeled { label, body: inner } => {
                if is_loop(&body[*inner]) {
                    // The label is the loop's: its `continue` and `break` go there.
                    return self.stmt(*inner, flow);
                }
                self.targets
                    .push(target(TargetKind::Labeled, Some(label.clone())));
                let after = self.stmt(*inner, flow);
                let target = self.targets.pop().expect("target");
                match target.breaks {
                    Some(breaks) => after.join(breaks),
                    None => after,
                }
            }
            Stmt::Return(expr) => {
                if let Some(expr) = expr {
                    self.expr(*expr, flow);
                }
                self.dead()
            }
            Stmt::Throw(expr) => {
                self.expr(*expr, flow);
                self.dead()
            }
            Stmt::Break(label) => {
                let found = match label {
                    Some(label) => self
                        .targets
                        .iter()
                        .rposition(|t| t.label.as_deref() == Some(label)),
                    None => self
                        .targets
                        .iter()
                        .rposition(|t| matches!(t.kind, TargetKind::Loop | TargetKind::Switch)),
                };
                self.jump(found, flow, false);
                self.dead()
            }
            Stmt::Continue(label) => {
                let found = self.targets.iter().rposition(|t| {
                    t.kind == TargetKind::Loop
                        && label.as_ref().is_none_or(|l| t.label.as_ref() == Some(l))
                });
                self.jump(found, flow, true);
                self.dead()
            }
            Stmt::Yield(expr) => {
                let flow = self.expr(*expr, flow);
                let found = self
                    .targets
                    .iter()
                    .rposition(|t| t.kind == TargetKind::SwitchExpr);
                self.jump(found, flow, false);
                self.dead()
            }
            Stmt::Assert { condition, detail } => {
                // Assertions may be off: what they assign does not count after them.
                let (_, no) = self.cond(*condition, flow.clone());
                if let Some(detail) = detail {
                    self.expr(*detail, no);
                }
                flow
            }
            Stmt::Synchronized { lock, body } => {
                let flow = self.expr(*lock, flow);
                self.stmt(*body, flow)
            }
            Stmt::Try {
                resources,
                body,
                catches,
                finally,
            } => {
                let before = flow;
                // A `finally` block runs from what holds before the `try` (JLS 16.2.15).
                let effect = finally.map(|finally| self.stmt(finally, before.clone()));
                if let Some(effect) = &effect {
                    self.finallies.push(Finally {
                        targets: self.targets.len(),
                        effect: effect.clone(),
                    });
                }
                let after_body = self.scoped(|a| {
                    let mut flow = before.clone();
                    for resource in resources {
                        match resource {
                            TryResource::Decl(_, init) => flow = a.expr(*init, flow),
                            TryResource::Expr(expr) => flow = a.expr(*expr, flow),
                        }
                    }
                    a.stmt(*body, flow)
                });
                let mut after = after_body;
                for catch in catches {
                    // A catch block counts as reachable, with what holds before the `try`.
                    let start = before.clone();
                    let after_catch = self.scoped(|a| a.stmt(catch.body, start));
                    after = after.join(after_catch);
                }
                match effect {
                    Some(effect) => {
                        self.finallies.pop();
                        if !effect.live {
                            self.dead()
                        } else if !after.live {
                            after
                        } else {
                            after.through(&effect)
                        }
                    }
                    None => after,
                }
            }
            Stmt::Switch { scrutinee, arms } => {
                let label = self.label_for(id);
                let flow = self.expr(*scrutinee, flow);
                self.targets.push(target(TargetKind::Switch, label));
                let ends = self.arms(arms, &flow, false);
                let target = self.targets.pop().expect("target");
                let mut after = ends;
                if let Some(breaks) = target.breaks {
                    after = join_opt(after, breaks);
                }
                let has_default = arms
                    .iter()
                    .any(|arm| arm.labels.iter().any(|l| matches!(l, Label::Default)));
                let enhanced = arms.iter().any(|arm| {
                    arm.labels.iter().any(|label| match label {
                        Label::Pattern(_) => true,
                        Label::Expr(expr) => matches!(
                            &self.body[*expr],
                            Expr::Literal {
                                kind: LiteralKind::Null,
                                ..
                            }
                        ),
                        Label::Default => false,
                    })
                });
                if has_default || enhanced {
                    // Every value goes to an arm.
                    return after.unwrap_or_else(|| self.dead());
                }
                // A value no label matches skips the block, even when the labels name every
                // constant of an enum (JLS 14.22: the switch is not enhanced).
                join_opt(after, flow).unwrap_or_else(|| self.dead())
            }
        }
    }

    /// The statements of a block, in order.
    fn stmts(&mut self, stmts: &[StmtId], mut flow: Flow) -> Flow {
        for &stmt in stmts {
            if !flow.live {
                self.problems.push(Problem::Unreachable(stmt));
                // Go on as if it were reachable, as the compiler does, so one mistake makes
                // one problem.
                flow.live = true;
            }
            flow = self.stmt(stmt, flow);
        }
        flow
    }

    /// A loop's body: reported itself when it cannot be reached (`while (false) {...}`).
    fn reach(&mut self, stmt: StmtId, mut flow: Flow) -> Flow {
        if !flow.live {
            self.problems.push(Problem::Unreachable(stmt));
            flow.live = true;
        }
        self.stmt(stmt, flow)
    }

    /// Statements that run in order without a scope of their own (a `for` initializer).
    fn stmts_plain(&mut self, stmts: &[StmtId], mut flow: Flow) -> Flow {
        for &stmt in stmts {
            flow = self.stmt(stmt, flow);
        }
        flow
    }

    /// The arms of a switch, reached with `flow`: where they complete normally, together.
    fn arms(
        &mut self,
        arms: &[devforge_java_hir::Arm],
        flow: &Flow,
        is_expr: bool,
    ) -> Option<Flow> {
        let mut ends: Option<Flow> = None;
        // Statement groups share one scope and fall through to the next.
        self.scoped(|a| {
            let mut fall: Option<Flow> = None;
            for arm in arms {
                let mut start = match fall.take() {
                    Some(fall) => flow.clone().join(fall),
                    None => flow.clone(),
                };
                start.live = flow.live;
                if let Some(guard) = arm.guard {
                    let (yes, _) = a.cond(guard, start);
                    start = yes;
                    start.live = flow.live;
                }
                match &arm.body {
                    ArmBody::Expr(expr) => {
                        let end = a.expr(*expr, start);
                        add(&mut ends, end);
                    }
                    ArmBody::Stmt(stmt) => {
                        let end = a.scoped(|a| a.stmt(*stmt, start));
                        if !is_expr {
                            add(&mut ends, end);
                        }
                    }
                    ArmBody::Stmts(stmts) => {
                        fall = Some(a.stmts(stmts, start));
                    }
                }
            }
            if let Some(fall) = fall
                && !is_expr
            {
                add(&mut ends, fall);
            }
        });
        ends
    }

    /// The label on the statement `id`, when it is a loop or switch a labeled statement holds.
    fn label_for(&self, id: StmtId) -> Option<String> {
        self.body.stmts().find_map(|(_, stmt)| match stmt {
            Stmt::Labeled { label, body } if *body == id => Some(label.clone()),
            _ => None,
        })
    }

    /// A jump from `flow` to the target at `index`, through the `finally` blocks between.
    fn jump(&mut self, index: Option<usize>, flow: Flow, is_continue: bool) {
        let Some(index) = index else {
            // A jump to nothing: the code does not compile.
            self.uncertain = true;
            return;
        };
        let mut flow = flow;
        for finally in self.finallies.iter().rev() {
            if finally.targets > index {
                flow = flow.through(&finally.effect);
            }
        }
        let target = &mut self.targets[index];
        if is_continue {
            add(&mut target.continues, flow);
        } else {
            add(&mut target.breaks, flow);
        }
    }

    // --- Expressions ---

    /// The flow after evaluating `id`.
    fn expr(&mut self, id: ExprId, flow: Flow) -> Flow {
        let body = self.body;
        match &body[id] {
            Expr::Missing | Expr::Literal { .. } | Expr::ClassLiteral(_) => flow,
            Expr::Name(name) => self.read(id, name, flow),
            Expr::This { qualifier } | Expr::Super { qualifier } => match qualifier {
                Some(q) => self.expr(*q, flow),
                None => flow,
            },
            Expr::Field { receiver, .. } => self.expr(*receiver, flow),
            Expr::Call { receiver, args, .. } => {
                let flow = match receiver {
                    Some(r) => self.expr(*r, flow),
                    None => flow,
                };
                self.exprs(args, flow)
            }
            Expr::ConstructorCall {
                qualifier, args, ..
            } => {
                let flow = match qualifier {
                    Some(q) => self.expr(*q, flow),
                    None => flow,
                };
                self.exprs(args, flow)
            }
            Expr::New { outer, args, .. } => {
                let flow = match outer {
                    Some(o) => self.expr(*o, flow),
                    None => flow,
                };
                self.exprs(args, flow)
            }
            Expr::NewArray { sizes, init, .. } => {
                let flow = self.exprs(sizes, flow);
                match init {
                    Some(init) => self.expr(*init, flow),
                    None => flow,
                }
            }
            Expr::ArrayInit(items) => self.exprs(items, flow),
            Expr::Index { array, index } => {
                let flow = self.expr(*array, flow);
                self.expr(*index, flow)
            }
            Expr::MethodRef { receiver, .. } => match receiver {
                devforge_java_hir::RefReceiver::Expr(r) => self.expr(*r, flow),
                devforge_java_hir::RefReceiver::Type(_) => flow,
            },
            Expr::Lambda { body: inner, .. } => {
                // The lambda's body runs later, from what holds here; jumps stay inside it.
                let targets = std::mem::take(&mut self.targets);
                let finallies = std::mem::take(&mut self.finallies);
                let start = flow.clone();
                self.scoped(|a| match inner {
                    LambdaBody::Expr(expr) => {
                        a.expr(*expr, start);
                    }
                    LambdaBody::Block(block) => {
                        a.stmt(*block, start);
                    }
                });
                self.targets = targets;
                self.finallies = finallies;
                flow
            }
            Expr::Cast { expr, .. } | Expr::InstanceOf { expr, .. } => self.expr(*expr, flow),
            Expr::Unary { op, expr, .. } => {
                if op == "!" {
                    let (yes, no) = self.cond(id, flow);
                    return yes.join(no);
                }
                let flow = self.expr(*expr, flow);
                if matches!(op.as_str(), "++" | "--") {
                    return self.assign_to(*expr, flow);
                }
                flow
            }
            Expr::Binary { op, lhs, rhs } => {
                if matches!(op.as_str(), "&&" | "||") {
                    let (yes, no) = self.cond(id, flow);
                    return yes.join(no);
                }
                let flow = self.expr(*lhs, flow);
                self.expr(*rhs, flow)
            }
            Expr::Conditional {
                condition,
                then,
                otherwise,
            } => {
                let (yes, no) = self.cond(*condition, flow);
                let a = self.expr(*then, yes);
                let b = self.expr(*otherwise, no);
                a.join(b)
            }
            Expr::Assign { op, target, value } => {
                let flow = match &body[*target] {
                    // A simple assignment does not read its variable.
                    Expr::Name(_) if op == "=" => flow,
                    _ => self.expr(*target, flow),
                };
                let flow = self.expr(*value, flow);
                self.assign_to(*target, flow)
            }
            Expr::Switch { scrutinee, arms } => {
                let flow = self.expr(*scrutinee, flow);
                self.targets.push(target(TargetKind::SwitchExpr, None));
                let ends = self.arms(arms, &flow, true);
                let target = self.targets.pop().expect("target");
                let mut after = ends;
                if let Some(yields) = target.breaks {
                    after = join_opt(after, yields);
                }
                after.unwrap_or_else(|| self.dead())
            }
        }
    }

    fn exprs(&mut self, exprs: &[ExprId], mut flow: Flow) -> Flow {
        for &expr in exprs {
            flow = self.expr(expr, flow);
        }
        flow
    }

    /// `flow` with the variable `target` names assigned.
    fn assign_to(&mut self, target: ExprId, mut flow: Flow) -> Flow {
        if let Expr::Name(name) = &self.body[target]
            && let Some(index) = self.lookup(name)
        {
            flow.assign(index);
        }
        flow
    }

    /// A read of `name` at `id`.
    fn read(&mut self, id: ExprId, name: &str, mut flow: Flow) -> Flow {
        if let Some(index) = self.lookup(name)
            && !flow.is_assigned(index)
        {
            self.problems.push(Problem::Unassigned {
                expr: id,
                name: name.to_string(),
            });
            // One problem per variable on a path, as the compiler gives.
            flow.assign(index);
        }
        flow
    }

    /// The flows where the boolean `id` is true and where it is false (JLS 16.1).
    fn cond(&mut self, id: ExprId, flow: Flow) -> (Flow, Flow) {
        let body = self.body;
        match &body[id] {
            Expr::Unary { op, expr, .. } if op == "!" => {
                let (yes, no) = self.cond(*expr, flow);
                (no, yes)
            }
            Expr::Binary { op, lhs, rhs } if op == "&&" => {
                let (lyes, lno) = self.cond(*lhs, flow);
                let (ryes, rno) = self.cond(*rhs, lyes);
                (ryes, lno.join(rno))
            }
            Expr::Binary { op, lhs, rhs } if op == "||" => {
                let (lyes, lno) = self.cond(*lhs, flow);
                let (ryes, rno) = self.cond(*rhs, lno);
                (lyes.join(ryes), rno)
            }
            Expr::Conditional {
                condition,
                then,
                otherwise,
            } => {
                let (yes, no) = self.cond(*condition, flow);
                let (tyes, tno) = self.cond(*then, yes);
                let (oyes, ono) = self.cond(*otherwise, no);
                (tyes.join(oyes), tno.join(ono))
            }
            _ => {
                let constant = self.constant(id);
                let flow = self.expr(id, flow);
                match constant {
                    Constant::True => {
                        let dead = self.dead();
                        (flow, dead)
                    }
                    Constant::False => {
                        let dead = self.dead();
                        (dead, flow)
                    }
                    Constant::Maybe => {
                        self.uncertain = true;
                        (flow.clone(), flow)
                    }
                    Constant::No => (flow.clone(), flow),
                }
            }
        }
    }

    /// Whether `id` is a constant boolean expression (JLS 15.29), as far as can be told.
    fn constant(&self, id: ExprId) -> Constant {
        match &self.body[id] {
            Expr::Literal { kind, .. } => match kind {
                LiteralKind::True => Constant::True,
                LiteralKind::False => Constant::False,
                _ => Constant::No,
            },
            Expr::Name(name) => match self.lookup(name) {
                Some(index) => match self.constants.get(&index) {
                    Some(true) => Constant::True,
                    Some(false) => Constant::False,
                    None => Constant::No,
                },
                None if (self.maybe_constant)(name) => Constant::Maybe,
                None => Constant::No,
            },
            Expr::Field { receiver, name } => {
                if self.names_only(*receiver) && (self.maybe_constant)(name) {
                    Constant::Maybe
                } else {
                    Constant::No
                }
            }
            Expr::Unary { op, expr, .. } if op == "!" => match self.constant(*expr) {
                Constant::True => Constant::False,
                Constant::False => Constant::True,
                other => other,
            },
            Expr::Binary { op, lhs, rhs } => {
                let (l, r) = (self.constant(*lhs), self.constant(*rhs));
                if l == Constant::No || r == Constant::No {
                    // Unless both sides are literals of another type (`1 < 2`).
                    let literal = |e: ExprId| matches!(self.body[e], Expr::Literal { .. });
                    return if literal(*lhs) && literal(*rhs) {
                        Constant::Maybe
                    } else {
                        Constant::No
                    };
                }
                if l == Constant::Maybe || r == Constant::Maybe {
                    return Constant::Maybe;
                }
                let (l, r) = (l == Constant::True, r == Constant::True);
                let value = match op.as_str() {
                    "&&" | "&" => l && r,
                    "||" | "|" => l || r,
                    "^" | "!=" => l != r,
                    "==" => l == r,
                    _ => return Constant::Maybe,
                };
                if value {
                    Constant::True
                } else {
                    Constant::False
                }
            }
            Expr::Conditional {
                condition,
                then,
                otherwise,
            } => match self.constant(*condition) {
                Constant::True => self.constant(*then),
                Constant::False => self.constant(*otherwise),
                Constant::Maybe => Constant::Maybe,
                Constant::No => Constant::No,
            },
            Expr::Cast { expr, .. } => match self.constant(*expr) {
                Constant::No => Constant::No,
                _ => Constant::Maybe,
            },
            _ => Constant::No,
        }
    }

    /// Whether `id` is a name or a chain of names (`a.b.c`), which may name a type.
    fn names_only(&self, id: ExprId) -> bool {
        match &self.body[id] {
            Expr::Name(name) => self.lookup(name).is_none(),
            Expr::Field { receiver, .. } => self.names_only(*receiver),
            _ => false,
        }
    }
}

fn target(kind: TargetKind, label: Option<String>) -> Target {
    Target {
        kind,
        label,
        breaks: None,
        continues: None,
    }
}

fn join_opt(a: Option<Flow>, b: Flow) -> Option<Flow> {
    Some(match a {
        Some(a) => a.join(b),
        None => b,
    })
}

fn is_loop(stmt: &Stmt) -> bool {
    matches!(
        stmt,
        Stmt::While { .. } | Stmt::Do { .. } | Stmt::For { .. } | Stmt::ForEach { .. }
    )
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
