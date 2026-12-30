//! Branches, loops, `switch`, `try` and `declare`.

use mago_syntax::cst;

use super::Lowerer;
use super::expr::without_reference;
use crate::ast::{Catch, ConstElement, IfBranch, Stmt, StmtKind, SwitchCase};

impl Lowerer<'_> {
    /// The statements of an alternative-syntax body, as one block.
    fn block<'a, 'arena: 'a>(
        &mut self,
        span: crate::ast::Span,
        statements: impl Iterator<Item = &'a cst::Statement<'arena>>,
    ) -> Stmt {
        Stmt {
            kind: StmtKind::Block(self.statements(statements)),
            span,
        }
    }

    fn branch(&mut self, condition: Option<&cst::Expression<'_>>, body: Stmt) -> IfBranch {
        let condition = condition.map(|c| self.expression(c));
        let span = condition.as_ref().map_or(body.span, |c| c.span);
        IfBranch {
            condition,
            body,
            span,
        }
    }

    pub(super) fn if_(&mut self, if_: &cst::If<'_>) -> StmtKind {
        let mut branches = Vec::new();
        match &if_.body {
            cst::IfBody::Statement(body) => {
                let first = self.statement(body.statement);
                branches.push(self.branch(Some(if_.condition), first));
                for clause in body.else_if_clauses.iter() {
                    let then = self.statement(clause.statement);
                    branches.push(self.branch(Some(clause.condition), then));
                }
                if let Some(clause) = &body.else_clause {
                    let then = self.statement(clause.statement);
                    branches.push(self.branch(None, then));
                }
            }
            cst::IfBody::ColonDelimited(body) => {
                let span = self.span(&body.colon);
                let first = self.block(span, body.statements.iter());
                branches.push(self.branch(Some(if_.condition), first));
                for clause in body.else_if_clauses.iter() {
                    let span = self.span(&clause.colon);
                    let then = self.block(span, clause.statements.iter());
                    branches.push(self.branch(Some(clause.condition), then));
                }
                if let Some(clause) = &body.else_clause {
                    let span = self.span(&clause.colon);
                    let then = self.block(span, clause.statements.iter());
                    branches.push(self.branch(None, then));
                }
            }
        }
        StmtKind::If(branches)
    }

    pub(super) fn while_(&mut self, while_: &cst::While<'_>) -> StmtKind {
        let condition = self.boxed(while_.condition);
        let body = match &while_.body {
            cst::WhileBody::Statement(body) => self.statement(body),
            cst::WhileBody::ColonDelimited(body) => {
                let span = self.span(&body.colon);
                self.block(span, body.statements.iter())
            }
        };
        StmtKind::While {
            condition,
            body: Box::new(body),
        }
    }

    pub(super) fn do_while(&mut self, do_while: &cst::DoWhile<'_>) -> StmtKind {
        let body = Box::new(self.statement(do_while.statement));
        let condition = self.boxed(do_while.condition);
        StmtKind::DoWhile { body, condition }
    }

    pub(super) fn for_(&mut self, for_: &cst::For<'_>) -> StmtKind {
        let init = self.expressions(for_.initializations.iter());
        let condition = self.expressions(for_.conditions.iter());
        let step = self.expressions(for_.increments.iter());
        let body = match &for_.body {
            cst::ForBody::Statement(body) => self.statement(body),
            cst::ForBody::ColonDelimited(body) => {
                let span = self.span(&body.colon);
                self.block(span, body.statements.iter())
            }
        };
        StmtKind::For {
            init,
            condition,
            step,
            body: Box::new(body),
        }
    }

    pub(super) fn foreach(&mut self, foreach: &cst::Foreach<'_>) -> StmtKind {
        let subject = self.boxed(foreach.expression);
        let (key, value) = match &foreach.target {
            cst::ForeachTarget::Value(target) => (None, target.value),
            cst::ForeachTarget::KeyValue(target) => (Some(target.key), target.value),
        };
        let key = self.optional(key);
        // `as &$value` is kept as a flag.
        let (value, by_ref) = without_reference(value);
        let value = self.expression(value);
        let body = match &foreach.body {
            cst::ForeachBody::Statement(body) => self.statement(body),
            cst::ForeachBody::ColonDelimited(body) => {
                let span = self.span(&body.colon);
                self.block(span, body.statements.iter())
            }
        };
        StmtKind::Foreach {
            subject,
            key,
            value: Box::new(value),
            by_ref,
            body: Box::new(body),
        }
    }

    pub(super) fn switch(&mut self, switch: &cst::Switch<'_>) -> StmtKind {
        let subject = self.boxed(switch.expression);
        let cases = match &switch.body {
            cst::SwitchBody::BraceDelimited(body) => &body.cases,
            cst::SwitchBody::ColonDelimited(body) => &body.cases,
        };
        let cases = cases
            .iter()
            .map(|case| {
                let (condition, separator, statements) = match case {
                    cst::SwitchCase::Expression(case) => {
                        (Some(case.expression), &case.separator, &case.statements)
                    }
                    cst::SwitchCase::Default(case) => (None, &case.separator, &case.statements),
                };
                SwitchCase {
                    condition: condition.map(|c| self.expression(c)),
                    body: self.statements(statements.iter()),
                    semicolon: matches!(separator, cst::SwitchCaseSeparator::SemiColon(_)),
                    span: self.span(case),
                }
            })
            .collect();
        StmtKind::Switch { subject, cases }
    }

    pub(super) fn try_(&mut self, try_: &cst::Try<'_>) -> StmtKind {
        let body = self.statements(try_.block.statements.iter());
        let catches = try_
            .catch_clauses
            .iter()
            .map(|catch| Catch {
                types: self.caught_types(&catch.hint),
                variable: catch.variable.as_ref().map(|v| self.variable_name(v)),
                body: self.statements(catch.block.statements.iter()),
                span: self.span(catch),
            })
            .collect();
        let finally = try_
            .finally_clause
            .as_ref()
            .map(|finally| self.statements(finally.block.statements.iter()));
        StmtKind::Try {
            body,
            catches,
            finally,
        }
    }

    pub(super) fn declare(&mut self, declare: &cst::Declare<'_>) -> StmtKind {
        let directives = declare
            .items
            .iter()
            .map(|item| {
                let name = self.identifier(&item.name);
                ConstElement {
                    full_name: name.name.clone(),
                    name,
                    value: self.expression(item.value),
                    doc_comment: None,
                }
            })
            .collect();
        let body = match &declare.body {
            cst::DeclareBody::Statement(body) => {
                Some(self.statement(body)).filter(|s| !matches!(s.kind, StmtKind::Empty))
            }
            cst::DeclareBody::ColonDelimited(body) => {
                let span = self.span(&body.colon);
                Some(self.block(span, body.statements.iter()))
            }
        };
        StmtKind::Declare {
            directives,
            body: body.map(Box::new),
        }
    }
}
