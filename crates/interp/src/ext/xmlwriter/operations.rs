//! The operations that write.
//!
//! Follows `ext/xmlwriter/php_xmlwriter.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::{target, with_writer};
use crate::builtin::Args;
use crate::control::Result;
use crate::interp::Interp;
use blitz_libxml::valid_name;
use blitz_runtime::Value;

/// The arguments after the writer.
struct Given<'a> {
    args: &'a Args,
    first: usize,
}

impl Given<'_> {
    fn string(&self, index: usize) -> Vec<u8> {
        self.args.str(self.first + index).to_vec()
    }

    fn optional(&self, index: usize) -> Option<Vec<u8>> {
        self.args.non_null(self.first + index).map(|_| self.string(index))
    }

    fn flag(&self, index: usize) -> bool {
        self.args.len() > self.first + index && self.args.bool(self.first + index)
    }
}

fn given<'a>(interp: &Interp, args: &'a Args) -> Result<Given<'a>> {
    let (_, first) = target(interp, args)?;
    Ok(Given { args, first })
}

/// Refuses a name XML does not allow. `number` counts as PHP's functions do,
/// for methods too.
fn check(interp: &Interp, args: &Args, name: &[u8], number: usize, what: &str) -> Result<()> {
    // The library reads a name up to its first NUL byte.
    if valid_name(name.split(|&b| b == 0).next().unwrap_or_default()) {
        return Ok(());
    }
    // A method has no writer argument before the others.
    let number = number - usize::from(args.function.name.contains("::"));
    let parameter = args.function.params.get(number - 1).map_or_else(String::new, |p| format!(" (${})", p.name));
    Err(interp.value_error(format!(
        "{}(): Argument #{number}{parameter} must be a valid {what}, \"{}\" given",
        args.function.name,
        String::from_utf8_lossy(name)
    )))
}

pub fn start_comment(interp: &Interp, args: &mut Args) -> Result<Value> {
    with_writer(interp, args, |w| w.start_comment())
}

pub fn end_comment(interp: &Interp, args: &mut Args) -> Result<Value> {
    with_writer(interp, args, |w| w.end_comment())
}

pub fn end_attribute(interp: &Interp, args: &mut Args) -> Result<Value> {
    with_writer(interp, args, |w| w.end_attribute())
}

pub fn end_element(interp: &Interp, args: &mut Args) -> Result<Value> {
    with_writer(interp, args, |w| w.end_element())
}

pub fn full_end_element(interp: &Interp, args: &mut Args) -> Result<Value> {
    with_writer(interp, args, |w| w.full_end_element())
}

pub fn end_pi(interp: &Interp, args: &mut Args) -> Result<Value> {
    with_writer(interp, args, |w| w.end_pi())
}

pub fn start_cdata(interp: &Interp, args: &mut Args) -> Result<Value> {
    with_writer(interp, args, |w| w.start_cdata())
}

pub fn end_cdata(interp: &Interp, args: &mut Args) -> Result<Value> {
    with_writer(interp, args, |w| w.end_cdata())
}

pub fn end_document(interp: &Interp, args: &mut Args) -> Result<Value> {
    with_writer(interp, args, |w| w.end_document())
}

pub fn end_dtd(interp: &Interp, args: &mut Args) -> Result<Value> {
    with_writer(interp, args, |w| w.end_dtd())
}

pub fn end_dtd_element(interp: &Interp, args: &mut Args) -> Result<Value> {
    with_writer(interp, args, |w| w.end_dtd_element())
}

pub fn end_dtd_attlist(interp: &Interp, args: &mut Args) -> Result<Value> {
    with_writer(interp, args, |w| w.end_dtd_attlist())
}

pub fn end_dtd_entity(interp: &Interp, args: &mut Args) -> Result<Value> {
    with_writer(interp, args, |w| w.end_dtd_entity())
}

pub fn set_indent_string(interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = given(interp, args)?.string(0);
    with_writer(interp, args, |w| w.set_indent_string(&text))
}

pub fn write_cdata(interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = given(interp, args)?.string(0);
    with_writer(interp, args, |w| w.write_cdata(&text))
}

pub fn write_raw(interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = given(interp, args)?.string(0);
    with_writer(interp, args, |w| w.raw(&text))
}

pub fn text(interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = given(interp, args)?.string(0);
    with_writer(interp, args, |w| w.text(&text))
}

pub fn write_comment(interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = given(interp, args)?.string(0);
    with_writer(interp, args, |w| w.write_comment(&text))
}

pub fn start_attribute(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = given(interp, args)?.string(0);
    check(interp, args, &name, 2, "attribute name")?;
    with_writer(interp, args, |w| w.start_attribute(&name))
}

pub fn start_element(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = given(interp, args)?.string(0);
    check(interp, args, &name, 2, "element name")?;
    with_writer(interp, args, |w| w.start_element(&name))
}

pub fn start_pi(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = given(interp, args)?.string(0);
    check(interp, args, &name, 2, "PI target")?;
    if name.eq_ignore_ascii_case(b"xml") {
        return Ok(Value::Bool(false));
    }
    with_writer(interp, args, |w| w.start_pi(&name))
}

pub fn start_dtd_element(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = given(interp, args)?.string(0);
    check(interp, args, &name, 2, "element name")?;
    with_writer(interp, args, |w| w.start_dtd_element(&name))
}

pub fn start_dtd_attlist(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = given(interp, args)?.string(0);
    check(interp, args, &name, 2, "element name")?;
    with_writer(interp, args, |w| w.start_dtd_attlist(&name))
}

pub fn set_indent(interp: &Interp, args: &mut Args) -> Result<Value> {
    let indent = given(interp, args)?.flag(0);
    with_writer(interp, args, |w| w.set_indent(indent))
}

pub fn write_attribute(interp: &Interp, args: &mut Args) -> Result<Value> {
    let given = given(interp, args)?;
    let (name, content) = (given.string(0), given.string(1));
    check(interp, args, &name, 2, "attribute name")?;
    with_writer(interp, args, |w| w.write_attribute(&name, &content))
}

pub fn start_attribute_ns(interp: &Interp, args: &mut Args) -> Result<Value> {
    let given = given(interp, args)?;
    let (prefix, name, uri) = (given.optional(0), given.string(1), given.optional(2));
    check(interp, args, &name, 3, "attribute name")?;
    with_writer(interp, args, |w| w.start_attribute_ns(prefix.as_deref(), &name, uri.as_deref()))
}

pub fn write_attribute_ns(interp: &Interp, args: &mut Args) -> Result<Value> {
    let given = given(interp, args)?;
    let (prefix, name, uri, content) = (given.optional(0), given.string(1), given.optional(2), given.string(3));
    check(interp, args, &name, 3, "attribute name")?;
    with_writer(interp, args, |w| w.write_attribute_ns(prefix.as_deref(), &name, uri.as_deref(), &content))
}

pub fn start_element_ns(interp: &Interp, args: &mut Args) -> Result<Value> {
    let given = given(interp, args)?;
    let (prefix, name, uri) = (given.optional(0), given.string(1), given.optional(2));
    check(interp, args, &name, 3, "element name")?;
    with_writer(interp, args, |w| w.start_element_ns(prefix.as_deref(), &name, uri.as_deref()))
}

pub fn write_element(interp: &Interp, args: &mut Args) -> Result<Value> {
    let given = given(interp, args)?;
    let (name, content) = (given.string(0), given.optional(1));
    check(interp, args, &name, 2, "element name")?;
    with_writer(interp, args, |w| match &content {
        Some(content) => w.write_element(&name, Some(content)),
        None => w.start_element(&name) && w.end_element(),
    })
}

pub fn write_element_ns(interp: &Interp, args: &mut Args) -> Result<Value> {
    let given = given(interp, args)?;
    let (prefix, name, uri, content) = (given.optional(0), given.string(1), given.optional(2), given.optional(3));
    check(interp, args, &name, 3, "element name")?;
    with_writer(interp, args, |w| match &content {
        Some(content) => w.write_element_ns(prefix.as_deref(), &name, uri.as_deref(), Some(content)),
        None => w.start_element_ns(prefix.as_deref(), &name, uri.as_deref()) && w.end_element(),
    })
}

pub fn write_pi(interp: &Interp, args: &mut Args) -> Result<Value> {
    let given = given(interp, args)?;
    let (target, content) = (given.string(0), given.string(1));
    check(interp, args, &target, 2, "PI target")?;
    if target.eq_ignore_ascii_case(b"xml") {
        return Ok(Value::Bool(false));
    }
    with_writer(interp, args, |w| w.write_pi(&target, &content))
}

pub fn start_document(interp: &Interp, args: &mut Args) -> Result<Value> {
    let given = given(interp, args)?;
    let (version, encoding, standalone) = (given.optional(0), given.optional(1), given.optional(2));
    if let Some(encoding) = &encoding {
        super::refuse_nul(interp, args, encoding, given.first + 1, "encoding")?;
    }
    with_writer(interp, args, |w| w.start_document(version.as_deref(), encoding.as_deref(), standalone.as_deref()))
}

pub fn start_dtd(interp: &Interp, args: &mut Args) -> Result<Value> {
    let given = given(interp, args)?;
    let (name, public, system) = (given.string(0), given.optional(1), given.optional(2));
    with_writer(interp, args, |w| w.start_dtd(&name, public.as_deref(), system.as_deref()))
}

pub fn write_dtd(interp: &Interp, args: &mut Args) -> Result<Value> {
    let given = given(interp, args)?;
    let (name, public, system, subset) = (given.string(0), given.optional(1), given.optional(2), given.optional(3));
    with_writer(interp, args, |w| w.write_dtd(&name, public.as_deref(), system.as_deref(), subset.as_deref()))
}

pub fn write_dtd_element(interp: &Interp, args: &mut Args) -> Result<Value> {
    let given = given(interp, args)?;
    let (name, content) = (given.string(0), given.string(1));
    check(interp, args, &name, 2, "element name")?;
    with_writer(interp, args, |w| w.write_dtd_element(&name, &content))
}

pub fn write_dtd_attlist(interp: &Interp, args: &mut Args) -> Result<Value> {
    let given = given(interp, args)?;
    let (name, content) = (given.string(0), given.string(1));
    check(interp, args, &name, 2, "element name")?;
    with_writer(interp, args, |w| w.write_dtd_attlist(&name, &content))
}

pub fn start_dtd_entity(interp: &Interp, args: &mut Args) -> Result<Value> {
    let given = given(interp, args)?;
    let (name, parameter) = (given.string(0), given.flag(1));
    check(interp, args, &name, 2, "attribute name")?;
    with_writer(interp, args, |w| w.start_dtd_entity(parameter, &name))
}

pub fn write_dtd_entity(interp: &Interp, args: &mut Args) -> Result<Value> {
    let given = given(interp, args)?;
    let (name, content, parameter) = (given.string(0), given.string(1), given.flag(2));
    let (public, system, notation) = (given.optional(3), given.optional(4), given.optional(5));
    check(interp, args, &name, 2, "element name")?;
    with_writer(interp, args, |w| {
        w.write_dtd_entity(parameter, &name, Some(&content), public.as_deref(), system.as_deref(), notation.as_deref())
    })
}
