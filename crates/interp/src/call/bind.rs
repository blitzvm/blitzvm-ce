//! Giving parameters their values, and the errors when that fails.

use super::Function;
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Str, Value};
use blitz_syntax::ast::Parameter;

impl Interp {
    /// Checks the value against the parameter's type, converting it where
    /// PHP's weak typing mode does.
    /// `classes` are `self` and `static` in the function.
    pub(crate) fn coerce_parameter(
        &self,
        classes: (Option<usize>, Option<usize>),
        function: &Function,
        parameter: &Parameter,
        index: usize,
        value: Value,
        call_site: &Option<(Str, u32)>,
    ) -> Result<Value> {
        let Some(type_) = &parameter.type_ else {
            return Ok(value);
        };
        // `int $x = null` accepts null.
        let null_default = value.is_null()
            && parameter.default.as_ref().is_some_and(|d| matches!(d.kind, blitz_syntax::ast::ExprKind::Null));
        if null_default {
            return Ok(value);
        }
        // Strictness is that of the calling file.
        let strict = self.caller_is_strict(call_site);
        let mut value = value;
        // A built-in written in PHP takes null for a scalar as the others do,
        // with a deprecation.
        if value.is_null()
            && !strict
            && function.file.as_slice() == crate::interp::PRELUDE_FILE
            && !self.matches_type(&value, type_, classes.0, classes.1)?
        {
            let written = self.type_display(type_, classes.0);
            let replacement = written.split('|').find_map(|member| match member {
                "string" => Some(Value::from("")),
                "int" => Some(Value::Int(0)),
                "float" => Some(Value::Float(0.0)),
                "bool" => Some(Value::Bool(false)),
                _ => None,
            });
            if let Some(replacement) = replacement {
                self.deprecated(format!(
                    "{}(): Passing null to parameter #{} (${}) of type {written} is deprecated",
                    self.function_display_name(function, classes.0),
                    index + 1,
                    String::from_utf8_lossy(&parameter.name.name),
                ))?;
                value = replacement;
            }
        }
        match self.coerce_to_type(value, type_, classes.0, classes.1, strict)? {
            Ok(value) => Ok(value),
            Err(value) => {
                // The values of a variadic parameter have no names.
                let name = match parameter.variadic {
                    true => String::new(),
                    false => format!(" (${})", String::from_utf8_lossy(&parameter.name.name)),
                };
                let mut message = format!(
                    "{}(): Argument #{}{name} must be of type {}, {} given",
                    self.function_display_name(function, classes.0),
                    index + 1,
                    match self.type_display(type_, classes.0) {
                        // ArrayObject takes objects too but asks for an array.
                        written if written == "object|array" && function.file.as_slice() == crate::interp::PRELUDE_FILE => {
                            "array".to_string()
                        }
                        // A null default makes the type nullable.
                        written if parameter.default.as_ref().is_some_and(|d| matches!(d.kind, blitz_syntax::ast::ExprKind::Null)) => {
                            with_null(written)
                        }
                        written => written,
                    },
                    value.type_name(),
                );
                // Internal methods say why a callback cannot be called.
                if function.file.as_slice() == crate::interp::PRELUDE_FILE
                    && matches!(self.type_display(type_, classes.0).as_str(), "callable" | "?callable")
                {
                    let reason = self.resolve_callable(&value)?.err().unwrap_or_default();
                    message = format!(
                        "{}(): Argument #{}{name} must be a valid callback{}, {}",
                        self.function_display_name(function, classes.0),
                        index + 1,
                        if self.type_display(type_, classes.0).starts_with('?') { " or null" } else { "" },
                        crate::builtin::callback_reason(&value, &reason),
                    );
                }
                // PHP's internal functions do not say where they were called from.
                if function.file.as_slice() != crate::interp::PRELUDE_FILE
                    && let Some((file, line)) = call_site
                {
                    message.push_str(&format!(", called in {} on line {line}", String::from_utf8_lossy(file)));
                }
                self.line.set(parameter.span.line);
                Err(self.type_error(message))
            }
        }
    }

    fn caller_is_strict(&self, call_site: &Option<(Str, u32)>) -> bool {
        call_site.as_ref().is_some_and(|(file, _)| self.is_strict_file(file))
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn too_few_arguments(
        &self,
        class: Option<usize>,
        function: &Function,
        index: usize,
        passed: usize,
        required: usize,
        named: bool,
        call_site: &Option<(Str, u32)>,
    ) -> crate::control::Unwind {
        let name = self.function_display_name(function, class);
        self.line.set(function.decl.span.line);
        if named {
            let parameter = String::from_utf8_lossy(&function.decl.parameters[index].name.name);
            return self.argument_count_error(format!("{name}(): Argument #{} (${parameter}) not passed", index + 1));
        }
        let parameters = &function.decl.parameters;
        let exact = required == parameters.iter().filter(|p| !p.variadic).count();
        // A built-in method written in PHP words this as internal ones do.
        if function.file.as_slice() == crate::interp::PRELUDE_FILE {
            // A variadic parameter leaves no upper bound.
            let how = if exact && !parameters.iter().any(|p| p.variadic) { "exactly" } else { "at least" };
            let plural = if required == 1 { "" } else { "s" };
            return self.argument_count_error(format!("{name}() expects {how} {required} argument{plural}, {passed} given"));
        }
        let at = match call_site {
            Some((file, line)) => format!(" in {} on line {line}", String::from_utf8_lossy(file)),
            None => String::new(),
        };
        self.argument_count_error(format!(
            "Too few arguments to function {name}(), {passed} passed{at} and {} {required} expected",
            if exact { "exactly" } else { "at least" },
        ))
    }
}

/// How PHP writes `type` once null belongs to it.
fn with_null(written: String) -> String {
    if written.starts_with('?') || written == "mixed" || written.split('|').any(|part| part == "null") {
        written
    } else if written.contains('|') {
        format!("{written}|null")
    } else if written.contains('&') {
        format!("({written})|null")
    } else {
        format!("?{written}")
    }
}
