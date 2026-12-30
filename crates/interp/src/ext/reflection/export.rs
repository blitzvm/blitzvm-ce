//! Constant expressions back to PHP source, as PHP prints the ones it cannot
//! evaluate at compile time (`zend_ast_export`).
//!
//! The precedences and the output forms follow `Zend/zend_ast.c` of php-src
//! (BSD-3-Clause; Bob Weinand, Dmitry Stogov, The PHP Group and Contributors).

use blitz_syntax::ast::*;

/// Whether PHP's compiler folds the expression into a value.
pub(crate) fn is_literal(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Null | ExprKind::Bool(_) | ExprKind::Int(_) | ExprKind::Float(_) | ExprKind::String(_) => true,
        ExprKind::MagicConstant(_) => true,
        ExprKind::Parenthesized(inner) => is_literal(inner),
        // `Foo::class` and `self::class` are known while compiling.
        ExprKind::ClassName(ClassRef::Name(name)) => {
            !matches!(name.resolved.to_ascii_lowercase().as_slice(), b"self" | b"parent" | b"static")
        }
        ExprKind::Unary { operand, .. } => is_literal(operand),
        ExprKind::Binary { left, right, .. } => is_literal(left) && is_literal(right),
        ExprKind::Array { items, .. } => items.iter().all(|item| match item {
            ArrayItem::Value { key, value, .. } => key.as_ref().is_none_or(is_literal) && is_literal(value),
            ArrayItem::Spread(inner) => is_literal(inner),
            ArrayItem::Hole(_) => true,
        }),
        _ => false,
    }
}

/// Whether the value of a `static` variable is known without running the
/// function (`zend_is_allowed_in_const_expr`, leaving out what makes objects).
pub(super) fn is_constant_expression(expr: &Expr) -> bool {
    let is = is_constant_expression;
    match &expr.kind {
        ExprKind::Constant(_) => true,
        ExprKind::ClassConstant { class: ClassRef::Name(_), name: MemberName::Identifier(_) } => true,
        ExprKind::ClassName(ClassRef::Name(_)) => true,
        ExprKind::Parenthesized(inner) => is(inner),
        ExprKind::Unary { operand, .. } => is(operand),
        ExprKind::Binary { left, right, .. } => is(left) && is(right),
        ExprKind::Array { items, .. } => items.iter().all(|item| match item {
            ArrayItem::Value { key, value, .. } => key.as_ref().is_none_or(is) && is(value),
            ArrayItem::Spread(inner) => is(inner),
            ArrayItem::Hole(_) => true,
        }),
        _ => is_literal(expr),
    }
}

/// The name of the constant, when the expression is just one.
pub(super) fn constant_name(expr: &Expr) -> Option<String> {
    match &expr.kind {
        ExprKind::Constant(name) => Some(lossy(&name.resolved)),
        ExprKind::ClassConstant { class: ClassRef::Name(class), name: MemberName::Identifier(name) } => {
            Some(format!("{}::{}", lossy(&class.resolved), lossy(&name.name)))
        }
        _ => None,
    }
}

fn lossy(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// A class name in an expression is fully qualified, except the special ones.
fn class_ref(class: &ClassRef) -> String {
    match class {
        ClassRef::Name(name) => {
            let lower = name.resolved.to_ascii_lowercase();
            if matches!(lower.as_slice(), b"self" | b"parent" | b"static") {
                lossy(&name.resolved)
            } else {
                format!("\\{}", lossy(&name.resolved))
            }
        }
        ClassRef::Expr(expr) => export(expr),
    }
}

fn quote(text: &[u8]) -> String {
    let mut out = String::from("'");
    for c in lossy(text).chars() {
        if c == '\'' || c == '\\' {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('\'');
    out
}

/// Operator text, its precedence, and the minimum precedence of each side.
fn binary_operator(op: BinaryOp) -> (&'static str, u8, u8, u8) {
    use BinaryOp::*;
    let left = |text, p| (text, p, p, p + 1);
    let right = |text, p| (text, p, p + 1, p);
    let none = |text, p| (text, p, p + 1, p + 1);
    match op {
        Or => left(" || ", 120),
        And => left(" && ", 130),
        Xor => left(" xor ", 40),
        BitOr => left(" | ", 140),
        BitXor => left(" ^ ", 150),
        BitAnd => left(" & ", 160),
        Equal => none(" == ", 170),
        NotEqual => none(" != ", 170),
        Identical => none(" === ", 170),
        NotIdentical => none(" !== ", 170),
        Less => none(" < ", 180),
        LessOrEqual => none(" <= ", 180),
        Greater => none(" > ", 180),
        GreaterOrEqual => none(" >= ", 180),
        Spaceship => none(" <=> ", 180),
        ShiftLeft => left(" << ", 190),
        ShiftRight => left(" >> ", 190),
        Add => left(" + ", 200),
        Subtract => left(" - ", 200),
        Concat => left(" . ", 185),
        Multiply => left(" * ", 210),
        Divide => left(" / ", 210),
        Modulo => left(" % ", 210),
        Power => right(" ** ", 250),
        Coalesce => right(" ?? ", 110),
    }
}

pub(crate) fn export(expr: &Expr) -> String {
    export_at(expr, 0)
}

/// `needed` is the precedence below which parentheses are required.
fn export_at(expr: &Expr, needed: u8) -> String {
    let wrap = |own: u8, text: String| if needed > own { format!("({text})") } else { text };
    match &expr.kind {
        ExprKind::Null => "null".into(),
        ExprKind::Bool(b) => b.to_string(),
        ExprKind::Int(i) => i.to_string(),
        ExprKind::Float(f) => format!("{f:?}"),
        ExprKind::String(s) => quote(s),
        ExprKind::Parenthesized(inner) => export_at(inner, needed),
        ExprKind::Variable(name) => format!("${}", lossy(name)),
        ExprKind::Constant(name) => lossy(&name.resolved),
        ExprKind::ClassConstant { class, name } => match name {
            MemberName::Identifier(name) => {
                // Only a name that resolving changed is written from the root.
                let class = match class {
                    ClassRef::Name(written) if written.written == written.resolved => lossy(&written.resolved),
                    _ => class_ref(class),
                };
                format!("{class}::{}", lossy(&name.name))
            }
            MemberName::Expr(name) => format!("{}::{{{}}}", class_ref(class), export(name)),
        },
        ExprKind::ClassName(class) => format!("{}::class", class_ref(class)),
        ExprKind::Array { items, .. } => {
            let items: Vec<String> = items
                .iter()
                .map(|item| match item {
                    ArrayItem::Value { key: Some(key), value, .. } => format!("{} => {}", export(key), export(value)),
                    ArrayItem::Value { value, .. } => export(value),
                    ArrayItem::Spread(inner) => format!("...{}", export(inner)),
                    ArrayItem::Hole(_) => String::new(),
                })
                .collect();
            format!("[{}]", items.join(", "))
        }
        ExprKind::Binary { op, left, right } => {
            let (text, own, left_needs, right_needs) = binary_operator(*op);
            wrap(own, format!("{}{text}{}", export_at(left, left_needs), export_at(right, right_needs)))
        }
        ExprKind::Unary { op, operand } => {
            let sign = match op {
                UnaryOp::Plus => "+",
                UnaryOp::Minus => "-",
                UnaryOp::Not => "!",
                UnaryOp::BitNot => "~",
            };
            wrap(240, format!("{sign}{}", export_at(operand, 241)))
        }
        ExprKind::Conditional { condition, then, otherwise } => {
            let condition = export_at(condition, 100);
            let otherwise = export_at(otherwise, 101);
            let text = match then {
                Some(then) => format!("{condition} ? {} : {otherwise}", export_at(then, 101)),
                None => format!("{condition} ?: {otherwise}"),
            };
            wrap(100, text)
        }
        ExprKind::Index { base, index } => {
            let index = index.as_ref().map_or_else(String::new, |i| export(i));
            format!("{}[{index}]", export_at(base, 255))
        }
        ExprKind::Property { object, name, nullsafe } => {
            let arrow = if *nullsafe { "?->" } else { "->" };
            let name = match name {
                MemberName::Identifier(name) => lossy(&name.name),
                MemberName::Expr(name) => format!("{{{}}}", export(name)),
            };
            format!("{}{arrow}{name}", export_at(object, 255))
        }
        ExprKind::New { class: NewClass::Ref(class), arguments } => {
            format!("new {}({})", class_ref(class), export_arguments(arguments))
        }
        ExprKind::Call { callee: Callee::Name(name), arguments } => {
            // A name that the namespace was put in front of, and may still
            // fall back to the global function, is not written from the root.
            let root = if name.fallback.is_some() { "" } else { "\\" };
            format!("{root}{}({})", lossy(&name.resolved), export_arguments(arguments))
        }
        ExprKind::StaticCall { class, method: MemberName::Identifier(method), arguments } => {
            format!("{}::{}({})", class_ref(class), lossy(&method.name), export_arguments(arguments))
        }
        _ => "...".into(),
    }
}

fn export_arguments(arguments: &[Argument]) -> String {
    let arguments: Vec<String> = arguments
        .iter()
        .map(|argument| match &argument.kind {
            ArgumentKind::Positional(value) => export(value),
            ArgumentKind::Named { name, value } => format!("{}: {}", lossy(&name.name), export(value)),
            ArgumentKind::Unpack(value) => format!("...{}", export(value)),
            ArgumentKind::VariadicPlaceholder => "...".into(),
            ArgumentKind::Placeholder => "?".into(),
            ArgumentKind::NamedPlaceholder(name) => format!("{}: ?", lossy(&name.name)),
        })
        .collect();
    arguments.join(", ")
}
