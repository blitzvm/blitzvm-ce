//! Statements outside of control flow, and namespaces and imports.

use std::rc::Rc;
use mago_span::HasSpan;
use mago_syntax::cst;

use super::Lowerer;
use crate::ast::{ConstElement, Identifier, StaticVar, Stmt, StmtKind, UseItem, UseKind};

impl Lowerer<'_> {
    pub(super) fn statements<'a, 'arena: 'a>(
        &mut self,
        statements: impl Iterator<Item = &'a cst::Statement<'arena>>,
    ) -> Vec<Stmt> {
        let mut out = Vec::new();
        for statement in statements {
            self.statement_into(statement, &mut out);
        }
        out
    }

    /// One statement as a single node, for the body of a loop or branch.
    pub(super) fn statement(&mut self, statement: &cst::Statement<'_>) -> Stmt {
        let mut out = Vec::new();
        self.statement_into(statement, &mut out);
        match out.pop() {
            Some(only) if out.is_empty() => only,
            last => {
                out.extend(last);
                let span = self.span(statement);
                Stmt {
                    kind: StmtKind::Block(out),
                    span,
                }
            }
        }
    }

    /// Appends the statement to `out`. Tags produce nothing, and
    /// `namespace A;` produces itself followed by its statements.
    fn statement_into(&mut self, statement: &cst::Statement<'_>, out: &mut Vec<Stmt>) {
        use cst::Statement as S;
        let span = self.span(statement);
        let kind = match statement {
            S::OpeningTag(_) | S::ClosingTag(_) => return,
            S::Inline(inline) => match inline.kind {
                cst::InlineKind::Shebang => return,
                cst::InlineKind::Text => {
                    // PHP's `?>` takes the line break right after it.
                    let mut text = inline.value;
                    if self.source.bytes[..span.start as usize].ends_with(b"?>") {
                        text = text.strip_prefix(b"\r").unwrap_or(text);
                        text = text.strip_prefix(b"\n").unwrap_or(text);
                    }
                    if text.is_empty() {
                        return;
                    }
                    StmtKind::InlineHtml(text.to_vec())
                }
            },
            S::Namespace(namespace) => return self.namespace(namespace, out),
            S::Use(use_) => StmtKind::Use(self.use_items(use_)),
            S::Class(class) => StmtKind::Class(Box::new(self.class(class))),
            S::Interface(interface) => StmtKind::Class(Box::new(self.interface(interface))),
            S::Trait(trait_) => StmtKind::Class(Box::new(self.trait_(trait_))),
            S::Enum(enum_) => StmtKind::Class(Box::new(self.enum_(enum_))),
            S::Function(function) => StmtKind::Function(Rc::new(self.function(function))),
            S::Constant(constant) => self.constant(constant),
            S::Block(block) => StmtKind::Block(self.statements(block.statements.iter())),
            S::Declare(declare) => self.declare(declare),
            S::Goto(goto) => StmtKind::Goto(self.identifier(&goto.label)),
            S::Label(label) => StmtKind::Label(self.identifier(&label.name)),
            S::Try(try_) => self.try_(try_),
            S::Foreach(foreach) => self.foreach(foreach),
            S::For(for_) => self.for_(for_),
            S::While(while_) => self.while_(while_),
            S::DoWhile(do_while) => self.do_while(do_while),
            S::Switch(switch) => self.switch(switch),
            S::If(if_) => self.if_(if_),
            S::Continue(it) => StmtKind::Continue(self.optional(it.level)),
            S::Break(it) => StmtKind::Break(self.optional(it.level)),
            S::Return(it) => StmtKind::Return(self.optional(it.value)),
            S::Expression(it) => StmtKind::Expression(self.boxed(it.expression)),
            S::Echo(echo) => StmtKind::Echo(self.expressions(echo.values.iter())),
            S::EchoTag(echo) => StmtKind::Echo(self.expressions(echo.values.iter())),
            S::Global(global) => {
                StmtKind::Global(global.variables.iter().map(|v| self.variable(v)).collect())
            }
            S::Static(statics) => StmtKind::Static(self.static_vars(statics)),
            S::Unset(unset) => StmtKind::Unset(self.expressions(unset.values.iter())),
            S::HaltCompiler(halt) => StmtKind::HaltCompiler(halt.span().end.offset as usize),
            S::Noop(_) => StmtKind::Empty,
            _ => {
                self.reject(crate::ErrorKind::Parse, "syntax error", span.line);
                return;
            }
        };
        out.push(Stmt { kind, span });
    }

    fn static_vars(&mut self, statics: &cst::Static<'_>) -> Vec<StaticVar> {
        statics
            .items
            .iter()
            .map(|item| match item {
                cst::StaticItem::Abstract(item) => StaticVar {
                    name: self.variable_name(&item.variable),
                    default: None,
                },
                cst::StaticItem::Concrete(item) => StaticVar {
                    name: self.variable_name(&item.variable),
                    default: Some(self.expression(item.value)),
                },
            })
            .collect()
    }

    fn namespace(&mut self, namespace: &cst::Namespace<'_>, out: &mut Vec<Stmt>) {
        let span = self.span(namespace);
        let name = namespace.name.as_ref().map(|name| Identifier {
            name: name.value().to_vec(),
            span: self.span(name),
        });
        self.scope
            .enter_namespace(name.as_ref().map_or_else(Vec::new, |n| n.name.clone()));
        // PHP's parser drops a waiting doc comment at a namespace
        // (`RESET_DOC_COMMENT` in zend_language_parser.y).
        let reset = namespace.name.as_ref().map_or_else(|| self.span(namespace).start, |name| self.span(name).end);
        self.doc_comments.take(reset);
        match &namespace.body {
            cst::NamespaceBody::Implicit(body) => {
                let kind = StmtKind::Namespace { name, body: None };
                out.push(Stmt { kind, span });
                for statement in body.statements.iter() {
                    self.statement_into(statement, out);
                }
            }
            cst::NamespaceBody::BraceDelimited(block) => {
                let body = Some(self.statements(block.statements.iter()));
                let kind = StmtKind::Namespace { name, body };
                out.push(Stmt { kind, span });
                self.scope.enter_namespace(Vec::new());
            }
        }
    }

    fn use_items(&mut self, use_: &cst::Use<'_>) -> Vec<UseItem> {
        use cst::UseItems as U;
        let kind_of = |kind: &cst::UseType<'_>| match kind {
            cst::UseType::Function(_) => UseKind::Function,
            cst::UseType::Const(_) => UseKind::Constant,
        };
        let mut items = Vec::new();
        // (kind, group prefix, item)
        let listed: Vec<(UseKind, Option<&cst::Identifier<'_>>, &cst::UseItem<'_>)> =
            match &use_.items {
                U::Sequence(list) => list
                    .items
                    .iter()
                    .map(|i| (UseKind::Class, None, i))
                    .collect(),
                U::TypedSequence(list) => {
                    let kind = kind_of(&list.r#type);
                    list.items.iter().map(|i| (kind, None, i)).collect()
                }
                U::TypedList(list) => {
                    let kind = kind_of(&list.r#type);
                    let prefix = Some(&list.namespace);
                    list.items.iter().map(|i| (kind, prefix, i)).collect()
                }
                U::MixedList(list) => {
                    let prefix = Some(&list.namespace);
                    list.items
                        .iter()
                        .map(|i| {
                            let kind = i.r#type.as_ref().map_or(UseKind::Class, kind_of);
                            (kind, prefix, &i.item)
                        })
                        .collect()
                }
            };
        for (kind, prefix, item) in listed {
            let written = item.name.value();
            let written = written.strip_prefix(b"\\").unwrap_or(written);
            let name = match prefix {
                Some(prefix) => {
                    let prefix = prefix.value();
                    let prefix = prefix.strip_prefix(b"\\").unwrap_or(prefix);
                    [prefix, b"\\", written].concat()
                }
                None => written.to_vec(),
            };
            let alias = match &item.alias {
                Some(alias) => self.identifier(&alias.identifier),
                None => Identifier {
                    name: name
                        .rsplit(|&b| b == b'\\')
                        .next()
                        .unwrap_or(&name)
                        .to_vec(),
                    span: self.span(&item.name),
                },
            };
            self.scope.import(kind, &alias.name, &name);
            items.push(UseItem {
                kind,
                name,
                alias,
                span: self.span(item),
            });
        }
        items
    }

    fn constant(&mut self, constant: &cst::Constant<'_>) -> StmtKind {
        let attributes = self.attributes(constant.attribute_lists.iter());
        let constants = constant
            .items
            .iter()
            .map(|item| {
                let name = self.identifier(&item.name);
                let value = self.expression(item.value);
                ConstElement {
                    full_name: self.scope.qualify(&name.name),
                    name,
                    value,
                    doc_comment: self.doc_comments.take(item.value.span().end.offset),
                }
            })
            .collect();
        StmtKind::Const {
            constants,
            attributes,
        }
    }
}
