//! Visiting every expression of some statements, in source order. The bodies
//! of nested functions and classes are not entered.

use blitz_syntax::ast::*;

pub fn statements(body: &[Stmt], visit: &mut dyn FnMut(&Expr)) {
    for statement in body {
        self::statement(statement, visit);
    }
}

fn statement(s: &Stmt, visit: &mut dyn FnMut(&Expr)) {
    match &s.kind {
        StmtKind::Expression(e) => expr(e, visit),
        StmtKind::Echo(list) | StmtKind::Global(list) | StmtKind::Unset(list) => exprs(list, visit),
        StmtKind::Block(body) => statements(body, visit),
        StmtKind::If(branches) => {
            for branch in branches {
                optional(branch.condition.as_ref(), visit);
                statement(&branch.body, visit);
            }
        }
        StmtKind::While { condition, body } | StmtKind::DoWhile { condition, body } => {
            expr(condition, visit);
            statement(body, visit);
        }
        StmtKind::For { init, condition, step, body } => {
            exprs(init, visit);
            exprs(condition, visit);
            exprs(step, visit);
            statement(body, visit);
        }
        StmtKind::Foreach { subject, key, value, body, .. } => {
            expr(subject, visit);
            optional(key.as_deref(), visit);
            expr(value, visit);
            statement(body, visit);
        }
        StmtKind::Switch { subject, cases } => {
            expr(subject, visit);
            for case in cases {
                optional(case.condition.as_ref(), visit);
                statements(&case.body, visit);
            }
        }
        StmtKind::Return(value) | StmtKind::Break(value) | StmtKind::Continue(value) => {
            optional(value.as_deref(), visit);
        }
        StmtKind::Static(variables) => {
            for variable in variables {
                optional(variable.default.as_ref(), visit);
            }
        }
        StmtKind::Declare { body: Some(body), .. } => statement(body, visit),
        StmtKind::Try { body, catches, finally } => {
            statements(body, visit);
            for catch in catches {
                statements(&catch.body, visit);
            }
            if let Some(finally) = finally {
                statements(finally, visit);
            }
        }
        StmtKind::Const { constants, .. } => {
            for constant in constants {
                expr(&constant.value, visit);
            }
        }
        _ => {}
    }
}

fn exprs(list: &[Expr], visit: &mut dyn FnMut(&Expr)) {
    for e in list {
        expr(e, visit);
    }
}

fn optional(e: Option<&Expr>, visit: &mut dyn FnMut(&Expr)) {
    if let Some(e) = e {
        expr(e, visit);
    }
}

fn arguments(list: &[Argument], visit: &mut dyn FnMut(&Expr)) {
    for argument in list {
        match &argument.kind {
            ArgumentKind::Positional(e) | ArgumentKind::Named { value: e, .. } | ArgumentKind::Unpack(e) => {
                expr(e, visit);
            }
            _ => {}
        }
    }
}

fn class_ref(class: &ClassRef, visit: &mut dyn FnMut(&Expr)) {
    if let ClassRef::Expr(e) = class {
        expr(e, visit);
    }
}

fn member(name: &MemberName, visit: &mut dyn FnMut(&Expr)) {
    if let MemberName::Expr(e) = name {
        expr(e, visit);
    }
}

pub fn expr(e: &Expr, visit: &mut dyn FnMut(&Expr)) {
    visit(e);
    use ExprKind::*;
    match &e.kind {
        Interpolated(parts) | ShellExec(parts) => {
            for part in parts {
                expr(&part.expr, visit);
            }
        }
        VariableVariable(a) | PreIncrement(a) | PreDecrement(a) | PostIncrement(a) | PostDecrement(a)
        | Parenthesized(a) | Silence(a) | Print(a) | YieldFrom(a) | Throw(a) | Eval(a) | Empty(a) => expr(a, visit),
        Unary { operand: a, .. } | Cast { operand: a, .. } | Include { path: a, .. } => expr(a, visit),
        Index { base, index } => {
            expr(base, visit);
            optional(index.as_deref(), visit);
        }
        Property { object, name, .. } => {
            expr(object, visit);
            member(name, visit);
        }
        StaticProperty { class, property } => {
            class_ref(class, visit);
            if !matches!(property.kind, Variable(_)) {
                expr(property, visit);
            }
        }
        ClassConstant { class, name } => {
            class_ref(class, visit);
            member(name, visit);
        }
        ClassName(class) => class_ref(class, visit),
        Array { items, .. } => {
            for item in items {
                match item {
                    ArrayItem::Value { key, value, .. } => {
                        optional(key.as_ref(), visit);
                        expr(value, visit);
                    }
                    ArrayItem::Spread(value) => expr(value, visit),
                    ArrayItem::Hole(_) => {}
                }
            }
        }
        Assign { target: a, value: b }
        | AssignRef { target: a, source: b }
        | CompoundAssign { target: a, value: b, .. }
        | Binary { left: a, right: b, .. }
        | Pipe { input: a, callable: b } => {
            expr(a, visit);
            expr(b, visit);
        }
        Instanceof { value, class } => {
            expr(value, visit);
            class_ref(class, visit);
        }
        Conditional { condition, then, otherwise } => {
            expr(condition, visit);
            optional(then.as_deref(), visit);
            expr(otherwise, visit);
        }
        Yield { key, value } => {
            optional(key.as_deref(), visit);
            optional(value.as_deref(), visit);
        }
        Exit(Some(list)) | Clone(list) => arguments(list, visit),
        Isset(list) => exprs(list, visit),
        Call { callee, arguments: list } => {
            if let Callee::Expr(callee) = callee {
                expr(callee, visit);
            }
            arguments(list, visit);
        }
        MethodCall { object, method, arguments: list, .. } => {
            expr(object, visit);
            member(method, visit);
            arguments(list, visit);
        }
        StaticCall { class, method, arguments: list } => {
            class_ref(class, visit);
            member(method, visit);
            arguments(list, visit);
        }
        New { class, arguments: list } => {
            if let NewClass::Ref(class) = class {
                class_ref(class, visit);
            }
            arguments(list, visit);
        }
        Match { subject, arms } => {
            expr(subject, visit);
            for arm in arms {
                if let Some(conditions) = &arm.conditions {
                    exprs(conditions, visit);
                }
                expr(&arm.body, visit);
            }
        }
        _ => {}
    }
}
