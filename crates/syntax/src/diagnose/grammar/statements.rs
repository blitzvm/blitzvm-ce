//! Statements allowed only in some places.

use mago_span::HasSpan;
use mago_syntax::cst;

use super::Grammar;

impl Grammar<'_> {
    /// Remembers the statements that are not nested in anything.
    pub(super) fn allow_at_top<'a, 'arena: 'a>(
        &mut self,
        statements: impl Iterator<Item = &'a cst::Statement<'arena>>,
    ) {
        for statement in statements {
            match statement {
                cst::Statement::Constant(constant) => {
                    self.top_level.push(constant.r#const.span().start.offset);
                }
                cst::Statement::HaltCompiler(halt) => self.top_level.push(halt.span().start.offset),
                _ => {}
            }
        }
    }

    pub(super) fn check_constant(&mut self, constant: &cst::Constant<'_>) {
        let keyword = constant.r#const.span().start.offset;
        if !self.top_level.contains(&keyword) {
            self.unexpected(keyword, None);
        }
        self.no_trailing_comma(&constant.items, Some("identifier"));
        for item in constant.items.iter() {
            self.declared_name(&item.name);
        }
    }

    pub(super) fn check_halt_compiler(&mut self, start: u32) {
        if !self.top_level.contains(&start) {
            self.fatal(
                start,
                "__HALT_COMPILER() can only be used from the outermost scope",
            );
        }
    }

    pub(super) fn check_var_modifiers(&mut self, property: &cst::PlainProperty<'_>) {
        if let Some(var) = &property.var
            && let Some(modifier) = property.modifiers.iter().next()
        {
            let second = var.span().start.offset.max(modifier.span().start.offset);
            self.unexpected(second, Some("variable"));
        }
    }
}
