//! Calls, arguments, `new` and `clone`.

use mago_syntax::cst;

use super::Lowerer;
use super::expr::string_name;
use crate::ast::{Identifier, Argument, ArgumentKind, Callee, Expr, ExprKind, Name, NameKind, NewClass};

impl Lowerer<'_> {
    pub(super) fn arguments(&mut self, list: &cst::ArgumentList<'_>) -> Vec<Argument> {
        list.arguments
            .iter()
            .map(|argument| {
                let span = self.span(argument);
                let kind = match argument {
                    cst::Argument::Positional(it) => self.positional(it),
                    cst::Argument::Named(it) => ArgumentKind::Named {
                        name: self.identifier(&it.name),
                        value: self.expression(it.value),
                    },
                };
                Argument { kind, span }
            })
            .collect()
    }

    fn positional(&mut self, argument: &cst::PositionalArgument<'_>) -> ArgumentKind {
        let value = self.expression(argument.value);
        match argument.ellipsis {
            Some(_) => ArgumentKind::Unpack(value),
            None => ArgumentKind::Positional(value),
        }
    }

    pub(super) fn partial_arguments(
        &mut self,
        list: &cst::PartialArgumentList<'_>,
    ) -> Vec<Argument> {
        use cst::PartialArgument as P;
        list.arguments
            .iter()
            .map(|argument| {
                let span = self.span(argument);
                let kind = match argument {
                    P::Positional(it) => self.positional(it),
                    P::Named(it) => ArgumentKind::Named {
                        name: self.identifier(&it.name),
                        value: self.expression(it.value),
                    },
                    P::NamedPlaceholder(it) => {
                        ArgumentKind::NamedPlaceholder(self.identifier(&it.name))
                    }
                    P::Placeholder(_) => ArgumentKind::Placeholder,
                    P::VariadicPlaceholder(_) => ArgumentKind::VariadicPlaceholder,
                };
                Argument { kind, span }
            })
            .collect()
    }

    fn callee(&mut self, function: &cst::Expression<'_>) -> Callee {
        use cst::Expression as E;
        match function {
            E::Identifier(name) => Callee::Name(self.function_name(name)),
            E::ConstantAccess(constant) => Callee::Name(self.function_name(&constant.name)),
            _ => {
                let expr = self.boxed(function);
                // `'C::m'()` is a callable, not a function name.
                match string_name(&expr).filter(|written| !written.windows(2).any(|w| w == b"::")) {
                    Some(written) => {
                        let mut name = self.literal_name(written, expr.span);
                        name.kind = NameKind::FullyQualified;
                        Callee::Name(name)
                    }
                    None => Callee::Expr(expr),
                }
            }
        }
    }

    /// `clone` written like a function call, or a call of any other name.
    fn function_call(
        &mut self,
        function: &cst::Expression<'_>,
        arguments: Vec<Argument>,
    ) -> ExprKind {
        let callee = self.callee(function);
        match callee {
            Callee::Name(name) if name.written.eq_ignore_ascii_case(b"clone") => {
                ExprKind::Clone(arguments)
            }
            callee => {
                let arguments = match &callee {
                    Callee::Name(name) => self.describe_assert(name, arguments),
                    Callee::Expr(_) => arguments,
                };
                ExprKind::Call { callee, arguments }
            }
        }
    }

    /// PHP gives `assert(expression)` the expression's text as its
    /// description, written out again from the syntax tree.
    fn describe_assert(&self, name: &Name, mut arguments: Vec<Argument>) -> Vec<Argument> {
        let function = name.fallback.as_deref().unwrap_or(&name.resolved);
        if !function.eq_ignore_ascii_case(b"assert") {
            return arguments;
        }
        let [argument] = arguments.as_slice() else {
            return arguments;
        };
        let (value, written) = match &argument.kind {
            ArgumentKind::Positional(value) => (value, Vec::new()),
            // Whatever it is called: `assert(description: ...)` then has the
            // parameter twice.
            ArgumentKind::Named { name, value } => (value, [name.name.as_slice(), b": "].concat()),
            _ => return arguments,
        };
        let text = [b"assert(".as_slice(), &written, &crate::unparse::expression(value), b")"].concat();
        let description = Expr { kind: ExprKind::String(text), span: value.span };
        let kind = match &argument.kind {
            ArgumentKind::Named { name, .. } => {
                let name = Identifier { name: b"description".to_vec(), span: name.span };
                ArgumentKind::Named { name, value: description }
            }
            _ => ArgumentKind::Positional(description),
        };
        let span = argument.span;
        arguments.push(Argument { kind, span });
        arguments
    }

    pub(super) fn call(&mut self, call: &cst::Call<'_>) -> ExprKind {
        match call {
            cst::Call::Function(it) => {
                let arguments = self.arguments(&it.argument_list);
                self.function_call(it.function, arguments)
            }
            cst::Call::Method(it) => ExprKind::MethodCall {
                object: self.boxed(it.object),
                method: self.member_name(&it.method),
                arguments: self.arguments(&it.argument_list),
                nullsafe: false,
            },
            cst::Call::NullSafeMethod(it) => ExprKind::MethodCall {
                object: self.boxed(it.object),
                method: self.member_name(&it.method),
                arguments: self.arguments(&it.argument_list),
                nullsafe: true,
            },
            cst::Call::StaticMethod(it) => ExprKind::StaticCall {
                class: self.class_ref(it.class),
                method: self.member_name(&it.method),
                arguments: self.arguments(&it.argument_list),
            },
        }
    }

    pub(super) fn partial_application(
        &mut self,
        partial: &cst::PartialApplication<'_>,
    ) -> ExprKind {
        use cst::PartialApplication as P;
        match partial {
            P::Function(it) => {
                let arguments = self.partial_arguments(&it.argument_list);
                let mut call = self.function_call(it.function, arguments);
                // `die(...)` is a closure of `exit`.
                if let ExprKind::Call { callee: Callee::Name(name), .. } = &mut call
                    && name.resolved.eq_ignore_ascii_case(b"die")
                {
                    name.resolved = b"exit".to_vec().into();
                }
                call
            }
            P::Method(it) => ExprKind::MethodCall {
                object: self.boxed(it.object),
                method: self.member_name(&it.method),
                arguments: self.partial_arguments(&it.argument_list),
                nullsafe: false,
            },
            P::StaticMethod(it) => ExprKind::StaticCall {
                class: self.class_ref(it.class),
                method: self.member_name(&it.method),
                arguments: self.partial_arguments(&it.argument_list),
            },
        }
    }

    pub(super) fn instantiation(&mut self, new: &cst::Instantiation<'_>) -> ExprKind {
        let class = NewClass::Ref(self.class_ref(new.class));
        let arguments = new.argument_list.as_ref().map(|a| self.arguments(a));
        ExprKind::New {
            class,
            arguments: arguments.unwrap_or_default(),
        }
    }

    pub(super) fn anonymous_class(&mut self, class: &cst::AnonymousClass<'_>) -> ExprKind {
        let arguments = class
            .argument_list
            .as_ref()
            .map(|a| self.partial_arguments(a));
        let class = NewClass::Anonymous(Box::new(self.anonymous_class_decl(class)));
        ExprKind::New {
            class,
            arguments: arguments.unwrap_or_default(),
        }
    }

    pub(super) fn clone_(&mut self, clone: &cst::Clone<'_>) -> ExprKind {
        let value = self.expression(clone.object);
        let span = value.span;
        ExprKind::Clone(vec![Argument {
            kind: ArgumentKind::Positional(value),
            span,
        }])
    }
}
