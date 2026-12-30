//! The labels and `goto`s of one function body, each with the loops and
//! `finally` blocks around it.
//!
//! Follows Zend/zend_compile.c of PHP 8.6 (BSD-3-Clause; The PHP Group
//! and Contributors). See THIRD_PARTY_NOTICES.md.

use blitz_syntax::ast::*;

/// The enclosing loops and `finally` blocks, outermost first.
type Path = Vec<u32>;

#[derive(Default)]
pub struct Jumps {
    loops: Path,
    finallies: Path,
    pub labels: Vec<(Vec<u8>, (Path, Path))>,
    /// Line, target label, loops, finally blocks.
    pub gotos: Vec<(u32, Vec<u8>, Path, Path)>,
    /// A label written twice, with its line.
    pub duplicate: Option<(u32, Vec<u8>)>,
}

impl Jumps {
    pub fn collect(&mut self, body: &[Stmt]) {
        for statement in body {
            self.statement(statement);
        }
    }

    fn looped(&mut self, start: u32, body: &[&[Stmt]]) {
        self.loops.push(start);
        for part in body {
            self.collect(part);
        }
        self.loops.pop();
    }

    fn statement(&mut self, s: &Stmt) {
        let start = s.span.start;
        match &s.kind {
            StmtKind::Label(label) => {
                if self.labels.iter().any(|(name, _)| *name == label.name) && self.duplicate.is_none() {
                    self.duplicate = Some((s.span.line, label.name.clone()));
                }
                self.labels.push((label.name.clone(), (self.loops.clone(), self.finallies.clone())));
            }
            StmtKind::Goto(label) => {
                self.gotos.push((s.span.line, label.name.clone(), self.loops.clone(), self.finallies.clone()));
            }
            StmtKind::Block(body) => self.collect(body),
            StmtKind::Namespace { body: Some(body), .. } => self.collect(body),
            StmtKind::If(branches) => {
                for branch in branches {
                    self.statement(&branch.body);
                }
            }
            StmtKind::While { body, .. }
            | StmtKind::DoWhile { body, .. }
            | StmtKind::For { body, .. }
            | StmtKind::Foreach { body, .. } => self.looped(start, &[std::slice::from_ref(body)]),
            StmtKind::Switch { cases, .. } => {
                let bodies: Vec<&[Stmt]> = cases.iter().map(|c| c.body.as_slice()).collect();
                self.looped(start, &bodies);
            }
            StmtKind::Declare { body: Some(body), .. } => self.statement(body),
            StmtKind::Try { body, catches, finally } => {
                self.collect(body);
                for catch in catches {
                    self.collect(&catch.body);
                }
                if let Some(finally) = finally {
                    self.finallies.push(start);
                    self.collect(finally);
                    self.finallies.pop();
                }
            }
            _ => {}
        }
    }
}
