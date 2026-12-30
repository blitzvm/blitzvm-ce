//! Writes the tree out again as PHP source, for the description of
//! `assert()` among others.
//!
//! A port of the pretty-printer of PHP 8.6's `Zend/zend_ast.c` (Modified BSD
//! License, BSD-3-Clause; The PHP Group and Contributors, Dmitry Stogov and
//! others) over this crate's tree. The numbers are its operator priorities: an
//! expression is put in parentheses when the place asks for more than it has.

use crate::ast::*;

pub fn expression(expr: &Expr) -> Vec<u8> {
    let mut printer = Printer { out: Vec::new() };
    printer.expr(expr, 0, 0);
    printer.out
}

/// A whole file as PHP source (`zend_ast_export`).
pub fn program(statements: &[Stmt]) -> Vec<u8> {
    let mut printer = Printer { out: Vec::new() };
    printer.statements(statements, 0);
    printer.out
}

struct Printer {
    out: Vec<u8>,
}

/// The expression without the parentheses around it, which PHP does not keep.
fn bare(expr: &Expr) -> &Expr {
    match &expr.kind {
        ExprKind::Parenthesized(inner) if !matches!(inner.kind, ExprKind::ArrowFunction(_)) => bare(inner),
        _ => expr,
    }
}

fn valid_name(name: &[u8]) -> bool {
    let letter = |c: u8| c == b'_' || c >= 127 || c.is_ascii_alphabetic();
    name.first().is_some_and(|&c| letter(c)) && name[1..].iter().all(|&c| letter(c) || c.is_ascii_digit())
}

fn is_parent_hook(class: &Expr, method: &MemberName) -> bool {
    let ExprKind::StaticProperty { class: ClassRef::Name(name), property } = &class.kind else {
        return false;
    };
    let MemberName::Identifier(method) = method else {
        return false;
    };
    name.written.eq_ignore_ascii_case(b"parent")
        && matches!(property.kind, ExprKind::Variable(_))
        && (method.name.eq_ignore_ascii_case(b"get") || method.name.eq_ignore_ascii_case(b"set"))
}

/// A float as `var_export` writes it.
fn float(value: f64) -> String {
    if value.is_nan() {
        return "NAN".to_string();
    }
    if value.is_infinite() {
        return if value > 0.0 { "INF" } else { "-INF" }.to_string();
    }
    // The shortest digits that read back, and the exponent of the first.
    let scientific = format!("{value:e}");
    let (mantissa, exponent) = scientific.split_once('e').expect("an exponent");
    let exponent: i32 = exponent.parse().expect("a number");
    if !(-4..17).contains(&exponent) {
        let point = if mantissa.contains('.') { "" } else { ".0" };
        return format!("{mantissa}{point}E{exponent:+}");
    }
    let plain = value.to_string();
    if plain.contains('.') { plain } else { plain + ".0" }
}

impl Printer {
    fn text(&mut self, text: &str) {
        self.out.extend_from_slice(text.as_bytes());
    }

    fn bytes(&mut self, bytes: &[u8]) {
        self.out.extend_from_slice(bytes);
    }

    fn indent(&mut self, indent: usize) {
        for _ in 0..indent {
            self.text("    ");
        }
    }

    fn list<T>(&mut self, items: &[T], separator: &str, mut item: impl FnMut(&mut Self, &T)) {
        for (position, value) in items.iter().enumerate() {
            if position > 0 {
                self.text(separator);
            }
            item(self, value);
        }
    }

    fn exprs(&mut self, exprs: &[Expr], indent: usize) {
        self.list(exprs, ", ", |p, e| p.expr(e, 20, indent));
    }

    fn arguments(&mut self, arguments: &[Argument], indent: usize) {
        self.list(arguments, ", ", |p, argument| match &argument.kind {
            ArgumentKind::Positional(value) => p.expr(value, 20, indent),
            ArgumentKind::Named { name, value } => {
                p.bytes(&name.name);
                p.text(": ");
                p.expr(value, 20, indent);
            }
            ArgumentKind::Unpack(value) => {
                p.text("...");
                p.expr(value, 20, indent);
            }
            ArgumentKind::Placeholder => p.text("?"),
            ArgumentKind::NamedPlaceholder(name) => {
                p.bytes(&name.name);
                p.text(": ?");
            }
            ArgumentKind::VariadicPlaceholder => p.text("..."),
        });
    }

    fn call(&mut self, arguments: &[Argument], indent: usize) {
        self.text("(");
        self.arguments(arguments, indent);
        self.text(")");
    }

    /// Text between single quotes, or between double quotes when it has
    /// control characters.
    fn quoted(&mut self, value: &[u8]) {
        if value.iter().any(|&c| c < b' ') {
            self.text("\"");
            self.escaped(value, b'"');
            self.text("\"");
            return;
        }
        self.text("'");
        for &c in value {
            if c == b'\'' || c == b'\\' {
                self.out.push(b'\\');
            }
            self.out.push(c);
        }
        self.text("'");
    }

    fn escaped(&mut self, value: &[u8], quote: u8) {
        for &c in value {
            match c {
                b'\n' => self.text("\\n"),
                b'\r' => self.text("\\r"),
                b'\t' => self.text("\\t"),
                0x0c => self.text("\\f"),
                0x0b => self.text("\\v"),
                0x1b => self.text("\\e"),
                0..b' ' => self.text(&format!("\\0{}{}", c / 8, c % 8)),
                _ => {
                    if c == quote || c == b'$' || c == b'\\' {
                        self.out.push(b'\\');
                    }
                    self.out.push(c);
                }
            }
        }
    }

    fn interpolation(&mut self, parts: &[InterpolationPart], quote: u8, indent: usize) {
        self.out.push(quote);
        for part in parts {
            match &part.expr.kind {
                ExprKind::String(text) => self.escaped(text, quote),
                _ => {
                    self.text("{");
                    self.expr(&part.expr, 0, indent);
                    self.text("}");
                }
            }
        }
        self.out.push(quote);
    }

    /// What follows a `$`, `->` or `::`.
    fn variable_name(&mut self, name: &[u8]) {
        if valid_name(name) {
            self.bytes(name);
        } else {
            self.text("{'");
            for &c in name {
                if c == b'\'' || c == b'\\' {
                    self.out.push(b'\\');
                }
                self.out.push(c);
            }
            self.text("'}");
        }
    }

    fn name_after_dollar(&mut self, expr: &Expr, indent: usize) {
        match &bare(expr).kind {
            ExprKind::String(name) => self.variable_name(name),
            ExprKind::Variable(_) | ExprKind::VariableVariable(_) => self.expr(expr, 0, indent),
            _ => {
                self.text("{");
                self.expr(expr, 0, indent);
                self.text("}");
            }
        }
    }

    fn member(&mut self, name: &MemberName, indent: usize) {
        match name {
            MemberName::Identifier(identifier) => self.variable_name(&identifier.name),
            MemberName::Expr(expr) => self.name_after_dollar(expr, indent),
        }
    }

    /// A class or function: a name, a variable, or an expression in
    /// parentheses.
    fn operand_name(&mut self, expr: &Expr, indent: usize) {
        match &bare(expr).kind {
            ExprKind::Variable(_) | ExprKind::VariableVariable(_) | ExprKind::String(_) => self.expr(expr, 0, indent),
            ExprKind::Parenthesized(function) => self.operand_name(&Expr { kind: function.kind.clone(), span: function.span }, indent),
            _ => {
                self.text("(");
                self.expr(expr, 0, indent);
                self.text(")");
            }
        }
    }

    /// The name after `::` of a class constant. A bare `class` would be
    /// something else.
    fn constant_name(&mut self, name: &[u8]) {
        if valid_name(name) && !name.eq_ignore_ascii_case(b"class") {
            self.bytes(name);
        } else {
            self.text("{");
            self.quoted(name);
            self.text("}");
        }
    }

    fn class(&mut self, class: &ClassRef, indent: usize) {
        match class {
            ClassRef::Name(name) => self.bytes(&name.written),
            ClassRef::Expr(expr) => self.operand_name(expr, indent),
        }
    }

    fn binary(&mut self, left: &Expr, op: &str, right: &Expr, [p, pl, pr]: [u32; 3], priority: u32, indent: usize) {
        if priority > p {
            self.text("(");
        }
        self.expr(left, pl, indent);
        self.text(op);
        self.expr(right, pr, indent);
        if priority > p {
            self.text(")");
        }
    }

    fn prefix(&mut self, op: &str, operand: &Expr, [p, pl]: [u32; 2], priority: u32, indent: usize) {
        if priority > p {
            self.text("(");
        }
        self.text(op);
        self.expr(operand, pl, indent);
        if priority > p {
            self.text(")");
        }
    }

    fn postfix(&mut self, operand: &Expr, op: &str, priority: u32, indent: usize) {
        if priority > 240 {
            self.text("(");
        }
        self.expr(operand, 241, indent);
        self.text(op);
        if priority > 240 {
            self.text(")");
        }
    }

    fn function_op(&mut self, name: &str, operand: &Expr, indent: usize) {
        self.text(name);
        self.text("(");
        self.expr(operand, 0, indent);
        self.text(")");
    }

    fn expr(&mut self, expr: &Expr, priority: u32, indent: usize) {
        match &expr.kind {
            ExprKind::Null => self.text("null"),
            ExprKind::Bool(value) => self.text(if *value { "true" } else { "false" }),
            ExprKind::Int(value) => self.text(&value.to_string()),
            ExprKind::Float(value) => self.text(&float(*value)),
            ExprKind::String(value) => self.quoted(value),
            ExprKind::Interpolated(parts) => self.interpolation(parts, b'"', indent),
            ExprKind::ShellExec(parts) => self.interpolation(parts, b'`', indent),
            ExprKind::MagicConstant(constant) => self.text(match constant {
                MagicConstant::Line => "__LINE__",
                MagicConstant::File => "__FILE__",
                MagicConstant::Dir => "__DIR__",
                MagicConstant::Class => "__CLASS__",
                MagicConstant::Trait => "__TRAIT__",
                MagicConstant::Function => "__FUNCTION__",
                MagicConstant::Method => "__METHOD__",
                MagicConstant::Property => "__PROPERTY__",
                MagicConstant::Namespace => "__NAMESPACE__",
            }),
            ExprKind::Variable(name) => {
                self.text("$");
                self.variable_name(name);
            }
            ExprKind::VariableVariable(name) => {
                self.text("$");
                self.name_after_dollar(name, indent);
            }
            ExprKind::Index { base, index } => {
                self.expr(base, 260, indent);
                self.text("[");
                if let Some(index) = index {
                    self.expr(index, 0, indent);
                }
                self.text("]");
            }
            ExprKind::Property { object, name, nullsafe } => {
                self.expr(object, 0, indent);
                self.text(if *nullsafe { "?->" } else { "->" });
                self.member(name, indent);
            }
            ExprKind::StaticProperty { class, property } => {
                self.class(class, indent);
                self.text("::");
                self.expr(property, 0, indent);
            }
            ExprKind::Constant(name) => self.bytes(&name.written),
            ExprKind::ClassConstant { class, name } => {
                self.class(class, indent);
                self.text("::");
                match name {
                    MemberName::Identifier(identifier) => self.constant_name(&identifier.name),
                    MemberName::Expr(expr) => match &bare(expr).kind {
                        ExprKind::String(name) => self.constant_name(name),
                        _ => {
                            self.text("{");
                            self.expr(expr, 0, indent);
                            self.text("}");
                        }
                    },
                }
            }
            ExprKind::ClassName(class) => {
                self.class(class, indent);
                self.text("::class");
            }
            ExprKind::Array { items, .. } => {
                self.text("[");
                self.list(items, ", ", |p, item| match item {
                    ArrayItem::Value { key, value, by_ref } => {
                        if let Some(key) = key {
                            p.expr(key, 80, indent);
                            p.text(" => ");
                        }
                        if *by_ref {
                            p.text("&");
                        }
                        p.expr(value, 80, indent);
                    }
                    ArrayItem::Spread(value) => {
                        p.text("...");
                        p.expr(value, 20, indent);
                    }
                    ArrayItem::Hole(_) => {}
                });
                self.text("]");
            }
            ExprKind::Assign { target, value } => self.binary(target, " = ", value, [90, 91, 90], priority, indent),
            ExprKind::AssignRef { target, source } => {
                self.binary(target, " =& ", source, [90, 91, 90], priority, indent)
            }
            ExprKind::CompoundAssign { op, target, value } => {
                let op = format!(" {}= ", operator(*op).0);
                self.binary(target, &op, value, [90, 91, 90], priority, indent);
            }
            ExprKind::Binary { op, left, right } => {
                let (symbol, priorities) = operator(*op);
                self.binary(left, &format!(" {symbol} "), right, priorities, priority, indent);
            }
            ExprKind::Unary { op, operand } => {
                let symbol = match op {
                    UnaryOp::Plus => "+",
                    UnaryOp::Minus => "-",
                    UnaryOp::Not => "!",
                    UnaryOp::BitNot => "~",
                };
                self.prefix(symbol, operand, [240, 241], priority, indent);
            }
            ExprKind::PreIncrement(operand) => self.prefix("++", operand, [240, 241], priority, indent),
            ExprKind::PreDecrement(operand) => self.prefix("--", operand, [240, 241], priority, indent),
            ExprKind::PostIncrement(operand) => self.postfix(operand, "++", priority, indent),
            ExprKind::PostDecrement(operand) => self.postfix(operand, "--", priority, indent),
            ExprKind::Cast { kind, operand } => {
                let symbol = match kind {
                    CastKind::Int => "(int)",
                    CastKind::Float => "(float)",
                    CastKind::String => "(string)",
                    CastKind::Array => "(array)",
                    CastKind::Object => "(object)",
                    CastKind::Bool => "(bool)",
                    CastKind::Unset => "(unset)",
                    CastKind::Void => "(void)",
                };
                self.prefix(symbol, operand, [240, 241], priority, indent);
            }
            ExprKind::Instanceof { value, class } => {
                self.expr(value, 0, indent);
                self.text(" instanceof ");
                self.class(class, indent);
            }
            ExprKind::Conditional { condition, then, otherwise } => {
                if priority > 100 {
                    self.text("(");
                }
                self.expr(condition, 100, indent);
                match then {
                    Some(then) => {
                        self.text(" ? ");
                        self.expr(then, 101, indent);
                        self.text(" : ");
                    }
                    None => self.text(" ?: "),
                }
                self.expr(otherwise, 101, indent);
                if priority > 100 {
                    self.text(")");
                }
            }
            // The parentheses an arrow function was written in are kept.
            ExprKind::Parenthesized(inner) => match inner.kind {
                ExprKind::ArrowFunction(_) => {
                    self.text("(");
                    self.expr(inner, 0, indent);
                    self.text(")");
                }
                _ => self.expr(inner, priority, indent),
            },
            ExprKind::Silence(operand) => self.prefix("@", operand, [240, 241], priority, indent),
            ExprKind::Print(operand) => self.prefix("print ", operand, [60, 61], priority, indent),
            ExprKind::Yield { key, value } => {
                if priority > 70 {
                    self.text("(");
                }
                self.text("yield ");
                if let Some(value) = value {
                    if let Some(key) = key {
                        self.expr(key, 70, indent);
                        self.text(" => ");
                    }
                    self.expr(value, 70, indent);
                }
                if priority > 70 {
                    self.text(")");
                }
            }
            ExprKind::YieldFrom(operand) => self.prefix("yield from ", operand, [85, 86], priority, indent),
            ExprKind::Throw(operand) => {
                self.text("throw ");
                self.expr(operand, priority, indent);
            }
            ExprKind::Include { kind, path } => {
                let name = match kind {
                    IncludeKind::Include => "include",
                    IncludeKind::IncludeOnce => "include_once",
                    IncludeKind::Require => "require",
                    IncludeKind::RequireOnce => "require_once",
                };
                self.function_op(name, path, indent);
            }
            ExprKind::Eval(code) => self.function_op("eval", code, indent),
            ExprKind::Exit(arguments) => {
                self.text("\\exit");
                self.call(arguments.as_deref().unwrap_or_default(), indent);
            }
            // `isset($a, $b)` is `isset($a) && isset($b)` to PHP.
            ExprKind::Isset(operands) => {
                let parenthesized = operands.len() > 1 && priority > 130;
                if parenthesized {
                    self.text("(");
                }
                self.list(operands, " && ", |p, operand| p.function_op("isset", operand, indent));
                if parenthesized {
                    self.text(")");
                }
            }
            ExprKind::Empty(operand) => self.function_op("empty", operand, indent),
            ExprKind::Clone(arguments) => {
                self.text("\\clone");
                self.call(arguments, indent);
            }
            ExprKind::Call { callee, arguments } => {
                match callee {
                    Callee::Name(name) => self.bytes(&name.written),
                    Callee::Expr(callee) => self.operand_name(callee, indent),
                }
                self.call(arguments, indent);
            }
            ExprKind::MethodCall { object, method, arguments, nullsafe } => {
                self.expr(object, 0, indent);
                self.text(if *nullsafe { "?->" } else { "->" });
                self.member(method, indent);
                self.call(arguments, indent);
            }
            ExprKind::StaticCall { class, method, arguments } => {
                match class {
                    // `parent::$property::get()`, a call of the parent's hook.
                    ClassRef::Expr(hook) if is_parent_hook(hook, method) => self.expr(hook, 0, indent),
                    _ => self.class(class, indent),
                }
                self.text("::");
                self.member(method, indent);
                self.call(arguments, indent);
            }
            ExprKind::New { class, arguments } => {
                self.text("new ");
                match class {
                    NewClass::Ref(class) => {
                        self.class(class, indent);
                        self.call(arguments, indent);
                    }
                    NewClass::Anonymous(class) => {
                        self.attributes(&class.attributes, indent, false);
                        if class.modifiers.is_readonly {
                            self.text("readonly ");
                        }
                        self.text("class");
                        if !arguments.is_empty() {
                            self.call(arguments, indent);
                        }
                        self.class_body(class, indent);
                    }
                }
            }
            ExprKind::Pipe { input, callable } => {
                self.binary(input, " |> ", callable, [183, 183, 184], priority, indent)
            }
            ExprKind::Closure(function) | ExprKind::ArrowFunction(function) => {
                let arrow = matches!(expr.kind, ExprKind::ArrowFunction(_));
                self.attributes(&function.attributes, indent, false);
                if function.modifiers.is_static {
                    self.text("static ");
                }
                self.text(if arrow { "fn" } else { "function " });
                if function.returns_ref {
                    self.text("&");
                }
                self.signature(function, indent);
                match &function.body {
                    Some(body) if arrow => {
                        self.text(" => ");
                        self.arrow(body, indent);
                    }
                    Some(body) => self.braces(body, indent),
                    None => {}
                }
            }
            ExprKind::Match { subject, arms } => {
                self.text("match (");
                self.expr(subject, 0, indent);
                self.text(") {\n");
                for arm in arms {
                    self.indent(indent + 1);
                    match &arm.conditions {
                        Some(conditions) => {
                            self.list(conditions, ", ", |p, c| p.expr(c, 0, indent + 1));
                            self.text(" => ");
                        }
                        None => self.text("default => "),
                    }
                    self.expr(&arm.body, 0, 0);
                    self.text(",\n");
                }
                self.indent(indent);
                self.text("}");
            }
        }
    }

    /// The expression of an arrow body.
    fn arrow(&mut self, body: &[Stmt], indent: usize) {
        match body.first().map(|s| &s.kind) {
            Some(StmtKind::Return(Some(value))) => self.expr(value, 0, indent),
            Some(StmtKind::Expression(value)) => self.expr(value, 0, indent),
            _ => {}
        }
    }

    /// ` {`, the statements and the closing brace.
    fn braces(&mut self, body: &[Stmt], indent: usize) {
        self.text(" {\n");
        self.statements(body, indent + 1);
        self.indent(indent);
        self.text("}");
    }

    fn signature(&mut self, function: &FunctionDecl, indent: usize) {
        self.text("(");
        self.parameters(&function.parameters, indent);
        self.text(")");
        if !function.uses.is_empty() {
            self.text(" use(");
            self.list(&function.uses, ", ", |p, used| {
                if used.by_ref {
                    p.text("&");
                }
                p.text("$");
                p.bytes(&used.name.name);
            });
            self.text(")");
        }
        if let Some(type_) = &function.return_type {
            self.text(": ");
            self.type_(type_);
        }
    }

    fn parameters(&mut self, parameters: &[Parameter], indent: usize) {
        self.list(parameters, ", ", |p, parameter| {
            p.attributes(&parameter.attributes, indent, false);
            p.modifiers(&parameter.modifiers, false);
            if let Some(type_) = &parameter.type_ {
                p.type_(type_);
                p.text(" ");
            }
            if parameter.by_ref {
                p.text("&");
            }
            if parameter.variadic {
                p.text("...");
            }
            p.text("$");
            p.bytes(&parameter.name.name);
            if let Some(default) = &parameter.default {
                p.text(" = ");
                p.expr(default, 0, indent);
            }
            if let Some(hooks) = &parameter.hooks {
                p.hooks(hooks, indent);
            }
        });
    }

    fn type_(&mut self, type_: &Type) {
        match &type_.kind {
            TypeKind::Named(name) => self.bytes(&name.written),
            TypeKind::Array => self.text("array"),
            TypeKind::Callable => self.text("callable"),
            TypeKind::Static => self.text("static"),
            TypeKind::Nullable(inner) => {
                self.text("?");
                self.type_(inner);
            }
            TypeKind::Union(members) => self.list(members, "|", |p, t| p.type_(t)),
            TypeKind::Intersection(members) => self.list(members, "&", |p, t| p.type_(t)),
        }
    }

    /// `with_default`: a member without a visibility is public.
    fn modifiers(&mut self, modifiers: &Modifiers, with_default: bool) {
        let name = |visibility| match visibility {
            Visibility::Public => "public",
            Visibility::Protected => "protected",
            Visibility::Private => "private",
        };
        if let Some(visibility) = modifiers.visibility.or(with_default.then_some(Visibility::Public)) {
            self.text(name(visibility));
            self.text(" ");
        }
        if let Some(visibility) = modifiers.set_visibility {
            self.text(name(visibility));
            self.text("(set) ");
        }
        for (set, word) in [
            (modifiers.is_static, "static "),
            (modifiers.is_abstract, "abstract "),
            (modifiers.is_final, "final "),
            (modifiers.is_readonly, "readonly "),
        ] {
            if set {
                self.text(word);
            }
        }
    }

    fn attributes(&mut self, attributes: &[Attribute], indent: usize, newlines: bool) {
        for group in attributes.chunk_by(|a, b| a.group == b.group) {
            self.text("#[");
            self.list(group, ", ", |p, attribute| {
                p.bytes(&attribute.name.written);
                if let Some(arguments) = &attribute.arguments {
                    p.call(arguments, indent);
                }
            });
            self.text("]");
            if newlines {
                self.text("\n");
                self.indent(indent);
            } else {
                self.text(" ");
            }
        }
    }

    fn hooks(&mut self, hooks: &[FunctionDecl], indent: usize) {
        self.text(" {\n");
        let inner = indent + 1;
        self.indent(inner);
        for (position, hook) in hooks.iter().enumerate() {
            self.attributes(&hook.attributes, inner, true);
            if hook.modifiers.is_final {
                self.text("final ");
            }
            if hook.returns_ref {
                self.text("&");
            }
            self.bytes(&hook.name.name);
            if !hook.parameters.is_empty() {
                self.text("(");
                self.parameters(&hook.parameters, inner);
                self.text(")");
            }
            match &hook.body {
                None => self.text(";"),
                Some(body) if hook.arrow_body => {
                    self.text(" => ");
                    self.arrow(body, inner);
                    self.text(";");
                }
                Some(body) => self.braces(body, inner),
            }
            if position + 1 < hooks.len() {
                self.text("\n");
                self.indent(inner);
            }
        }
        self.text("\n");
        self.indent(indent);
        self.text("}");
    }

    /// From ` extends` to the closing brace.
    fn class_body(&mut self, class: &ClassDecl, indent: usize) {
        if let Some(parent) = &class.extends {
            self.text(" extends ");
            self.bytes(&parent.written);
        }
        if !class.implements.is_empty() {
            self.text(if class.kind == ClassKind::Interface { " extends " } else { " implements " });
            self.names(&class.implements, ", ");
        }
        self.text(" {\n");
        for member in &class.members {
            self.member_declaration(member, indent + 1);
        }
        self.indent(indent);
        self.text("}");
    }

    fn names(&mut self, names: &[Name], separator: &str) {
        self.list(names, separator, |p, name| p.bytes(&name.written));
    }

    fn constants(&mut self, constants: &[ConstElement], indent: usize) {
        self.list(constants, ", ", |p, constant| {
            p.bytes(&constant.name.name);
            p.text(" = ");
            p.expr(&constant.value, 20, indent);
        });
    }

    fn member_declaration(&mut self, member: &Member, indent: usize) {
        self.indent(indent);
        match member {
            Member::Properties(group) => {
                self.attributes(&group.attributes, indent, true);
                self.modifiers(&group.modifiers, true);
                if let Some(type_) = &group.type_ {
                    self.type_(type_);
                    self.text(" ");
                }
                self.list(&group.properties, ", ", |p, property| {
                    p.text("$");
                    p.bytes(&property.name.name);
                    if let Some(default) = &property.default {
                        p.text(" = ");
                        p.expr(default, 0, indent + 1);
                    }
                    if let Some(hooks) = &property.hooks {
                        p.hooks(hooks, indent);
                    }
                });
                if group.properties.first().is_some_and(|p| p.hooks.is_none()) {
                    self.text(";");
                }
            }
            Member::Constants(group) => {
                self.attributes(&group.attributes, indent, true);
                self.modifiers(&group.modifiers, true);
                self.text("const ");
                if let Some(type_) = &group.type_ {
                    self.type_(type_);
                    self.text(" ");
                }
                self.constants(&group.constants, indent);
                self.text(";");
            }
            Member::Method(method) => self.function(method, true, indent),
            Member::TraitUse(used) => {
                self.text("use ");
                self.names(&used.traits, ", ");
                if used.adaptations.is_empty() {
                    self.text(";");
                } else {
                    self.text(" {\n");
                    for adaptation in &used.adaptations {
                        self.adaptation(adaptation, indent + 1);
                    }
                    self.indent(indent);
                    self.text("}");
                }
            }
            Member::EnumCase(case) => {
                self.attributes(&case.attributes, indent, true);
                self.text("case ");
                self.bytes(&case.name.name);
                if let Some(value) = &case.value {
                    self.text(" = ");
                    self.expr(value, 0, indent);
                }
                self.text(";");
            }
        }
        self.text("\n");
    }

    fn adaptation(&mut self, adaptation: &TraitAdaptation, indent: usize) {
        self.indent(indent);
        match adaptation {
            TraitAdaptation::Precedence { trait_name, method, instead_of } => {
                self.bytes(&trait_name.written);
                self.text("::");
                self.bytes(&method.name);
                self.text(" insteadof ");
                self.names(instead_of, ", ");
            }
            TraitAdaptation::Alias { trait_name, method, modifiers, alias } => {
                if let Some(name) = trait_name {
                    self.bytes(&name.written);
                    self.text("::");
                }
                self.bytes(&method.name);
                match modifiers.visibility {
                    Some(Visibility::Public) => self.text(" as public"),
                    Some(Visibility::Protected) => self.text(" as protected"),
                    Some(Visibility::Private) => self.text(" as private"),
                    None if alias.is_some() => self.text(" as"),
                    None => {}
                }
                if let Some(alias) = alias {
                    self.text(" ");
                    self.bytes(&alias.name);
                }
            }
        }
        self.text(";\n");
    }

    /// A function or method declaration.
    fn function(&mut self, function: &FunctionDecl, is_method: bool, indent: usize) {
        self.attributes(&function.attributes, indent, true);
        if is_method {
            self.modifiers(&function.modifiers, true);
        }
        self.text("function ");
        if function.returns_ref {
            self.text("&");
        }
        self.bytes(&function.name.name);
        self.signature(function, indent);
        match &function.body {
            Some(body) => {
                self.braces(body, indent);
                self.text("\n");
            }
            None => self.text(";\n"),
        }
    }

    fn statements(&mut self, statements: &[Stmt], indent: usize) {
        for statement in statements {
            self.statement(statement, indent);
        }
    }

    /// A statement on lines of its own, with its `;` when it has one.
    fn statement(&mut self, statement: &Stmt, indent: usize) {
        let one = |p: &mut Self, word: &str, value: Option<&Expr>, end: &str| {
            p.indent(indent);
            p.text(word);
            if let Some(value) = value {
                p.text(" ");
                p.expr(value, 0, indent);
            }
            p.text(end);
        };
        match &statement.kind {
            StmtKind::Block(body) => self.statements(body, indent),
            StmtKind::Empty => {}
            StmtKind::Expression(value) => {
                self.indent(indent);
                self.expr(value, 0, indent);
                self.text(";\n");
            }
            StmtKind::Echo(values) => {
                for value in values {
                    one(self, "echo", Some(value), ";\n");
                }
            }
            StmtKind::Global(values) => {
                for value in values {
                    one(self, "global", Some(value), ";\n");
                }
            }
            StmtKind::Unset(values) => {
                for value in values {
                    self.indent(indent);
                    self.function_op("unset", value, indent);
                    self.text(";\n");
                }
            }
            StmtKind::Static(variables) => {
                for variable in variables {
                    self.indent(indent);
                    self.text("static $");
                    self.bytes(&variable.name.name);
                    if let Some(default) = &variable.default {
                        self.text(" = ");
                        self.expr(default, 0, indent);
                    }
                    self.text(";\n");
                }
            }
            StmtKind::Return(value) => one(self, "return", value.as_deref(), ";\n"),
            StmtKind::Break(value) => one(self, "break", value.as_deref(), ";\n"),
            StmtKind::Continue(value) => one(self, "continue", value.as_deref(), ";\n"),
            StmtKind::InlineHtml(text) => {
                self.indent(indent);
                self.text("echo ");
                self.quoted(text);
                self.text(";\n");
            }
            StmtKind::Goto(label) => {
                self.indent(indent);
                self.text("goto ");
                self.bytes(&label.name);
                self.text(";\n");
            }
            StmtKind::Label(label) => {
                self.indent(indent);
                self.bytes(&label.name);
                self.text(":\n");
            }
            StmtKind::HaltCompiler(_) => one(self, "__HALT_COMPILER()", None, ";\n"),
            StmtKind::If(branches) => {
                self.indent(indent);
                self.if_(branches, indent);
                self.text("\n");
            }
            StmtKind::While { condition, body } => {
                self.indent(indent);
                self.text("while (");
                self.expr(condition, 0, indent);
                self.text(")");
                self.braces(std::slice::from_ref(body), indent);
                self.text("\n");
            }
            StmtKind::DoWhile { body, condition } => {
                self.indent(indent);
                self.text("do");
                self.braces(std::slice::from_ref(body), indent);
                self.text(" while (");
                self.expr(condition, 0, indent);
                self.text(");\n");
            }
            StmtKind::For { init, condition, step, body } => {
                self.indent(indent);
                self.text("for (");
                self.exprs(init, indent);
                for part in [condition, step] {
                    self.text(";");
                    if !part.is_empty() {
                        self.text(" ");
                        self.exprs(part, indent);
                    }
                }
                self.text(")");
                self.braces(std::slice::from_ref(body), indent);
                self.text("\n");
            }
            StmtKind::Foreach { subject, key, value, by_ref, body } => {
                self.indent(indent);
                self.text("foreach (");
                self.expr(subject, 0, indent);
                self.text(" as ");
                if let Some(key) = key {
                    self.expr(key, 0, indent);
                    self.text(" => ");
                }
                if *by_ref {
                    self.text("&");
                }
                self.expr(value, 0, indent);
                self.text(")");
                self.braces(std::slice::from_ref(body), indent);
                self.text("\n");
            }
            StmtKind::Switch { subject, cases } => {
                self.indent(indent);
                self.text("switch (");
                self.expr(subject, 0, indent);
                self.text(") {\n");
                for case in cases {
                    self.indent(indent + 1);
                    match &case.condition {
                        Some(condition) => {
                            self.text("case ");
                            self.expr(condition, 0, indent + 1);
                            self.text(":\n");
                        }
                        None => self.text("default:\n"),
                    }
                    self.statements(&case.body, indent + 2);
                }
                self.indent(indent);
                self.text("}\n");
            }
            StmtKind::Try { body, catches, finally } => {
                self.indent(indent);
                self.text("try {\n");
                self.statements(body, indent + 1);
                self.indent(indent);
                for catch in catches {
                    self.text("} catch (");
                    self.names(&catch.types, "|");
                    if let Some(variable) = &catch.variable {
                        self.text(" $");
                        self.bytes(&variable.name);
                    }
                    self.text(") {\n");
                    self.statements(&catch.body, indent + 1);
                    self.indent(indent);
                }
                if let Some(finally) = finally {
                    self.text("} finally {\n");
                    self.statements(finally, indent + 1);
                    self.indent(indent);
                }
                self.text("}\n");
            }
            StmtKind::Declare { directives, body } => {
                self.indent(indent);
                self.text("declare(");
                self.constants(directives, indent);
                self.text(")");
                match body {
                    Some(body) => self.braces(std::slice::from_ref(body), indent),
                    None => self.text(";"),
                }
                self.text("\n");
            }
            StmtKind::Function(function) => {
                self.indent(indent);
                self.function(function, false, indent);
                self.text("\n");
            }
            StmtKind::Class(class) => {
                self.indent(indent);
                self.attributes(&class.attributes, indent, true);
                match class.kind {
                    ClassKind::Interface => self.text("interface "),
                    ClassKind::Trait => self.text("trait "),
                    ClassKind::Enum => self.text("enum "),
                    ClassKind::Class => {
                        let modifiers = &class.modifiers;
                        for (set, word) in [
                            (modifiers.is_abstract, "abstract "),
                            (modifiers.is_final, "final "),
                            (modifiers.is_readonly, "readonly "),
                        ] {
                            if set {
                                self.text(word);
                            }
                        }
                        self.text("class ");
                    }
                }
                if let Some(name) = &class.name {
                    self.bytes(&name.name);
                }
                if let Some(type_) = &class.backing_type {
                    self.text(": ");
                    self.type_(type_);
                }
                self.class_body(class, indent);
                self.text("\n\n");
            }
            StmtKind::Const { constants, attributes } => {
                self.indent(indent);
                self.attributes(attributes, indent, true);
                self.text("const ");
                self.constants(constants, indent);
                self.text(";\n");
            }
            StmtKind::Namespace { name, body } => {
                self.indent(indent);
                self.text("namespace");
                if let Some(name) = name {
                    self.text(" ");
                    self.bytes(&name.name);
                }
                match body {
                    Some(body) => {
                        self.braces(body, indent);
                        self.text("\n\n");
                    }
                    None => self.text(";\n"),
                }
            }
            StmtKind::Use(items) => {
                for item in items {
                    self.indent(indent);
                    self.text(match item.kind {
                        UseKind::Class => "use ",
                        UseKind::Function => "use function ",
                        UseKind::Constant => "use const ",
                    });
                    self.bytes(&item.name);
                    if !item.name.ends_with(&item.alias.name) {
                        self.text(" as ");
                        self.bytes(&item.alias.name);
                    }
                    self.text(";\n");
                }
            }
        }
    }

    /// Without the line it starts and ends on.
    fn if_(&mut self, branches: &[IfBranch], indent: usize) {
        for (position, branch) in branches.iter().enumerate() {
            match &branch.condition {
                Some(condition) => {
                    if position == 0 {
                        self.text("if (");
                    } else {
                        self.indent(indent);
                        self.text("} elseif (");
                    }
                    self.expr(condition, 0, indent);
                    self.text(") {\n");
                    self.statement(&branch.body, indent + 1);
                }
                None => {
                    self.indent(indent);
                    self.text("} else ");
                    if let StmtKind::If(inner) = &branch.body.kind {
                        self.if_(inner, indent);
                        return;
                    }
                    self.text("{\n");
                    self.statement(&branch.body, indent + 1);
                }
            }
        }
        self.indent(indent);
        self.text("}");
    }
}

/// The symbol of a binary operator, with its own priority and those it asks of
/// its two sides.
fn operator(op: BinaryOp) -> (&'static str, [u32; 3]) {
    match op {
        BinaryOp::Add => ("+", [200, 200, 201]),
        BinaryOp::Subtract => ("-", [200, 200, 201]),
        BinaryOp::Multiply => ("*", [210, 210, 211]),
        BinaryOp::Divide => ("/", [210, 210, 211]),
        BinaryOp::Modulo => ("%", [210, 210, 211]),
        BinaryOp::Power => ("**", [250, 251, 250]),
        BinaryOp::Concat => (".", [185, 185, 186]),
        BinaryOp::BitAnd => ("&", [160, 160, 161]),
        BinaryOp::BitOr => ("|", [140, 140, 141]),
        BinaryOp::BitXor => ("^", [150, 150, 151]),
        BinaryOp::ShiftLeft => ("<<", [190, 190, 191]),
        BinaryOp::ShiftRight => (">>", [190, 190, 191]),
        BinaryOp::And => ("&&", [130, 130, 131]),
        BinaryOp::Or => ("||", [120, 120, 121]),
        BinaryOp::Xor => ("xor", [40, 40, 41]),
        BinaryOp::Coalesce => ("??", [110, 111, 110]),
        BinaryOp::Equal => ("==", [170, 171, 171]),
        BinaryOp::NotEqual => ("!=", [170, 171, 171]),
        BinaryOp::Identical => ("===", [170, 171, 171]),
        BinaryOp::NotIdentical => ("!==", [170, 171, 171]),
        BinaryOp::Less => ("<", [180, 181, 181]),
        BinaryOp::LessOrEqual => ("<=", [180, 181, 181]),
        BinaryOp::Greater => (">", [180, 181, 181]),
        BinaryOp::GreaterOrEqual => (">=", [180, 181, 181]),
        BinaryOp::Spaceship => ("<=>", [180, 181, 181]),
    }
}
