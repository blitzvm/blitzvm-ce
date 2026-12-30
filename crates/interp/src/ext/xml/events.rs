//! What happens for each thing the parser reads: the handler to call, the
//! default handler that gets the rest, and the entries of a structure.
//!
//! Follows `ext/xml/xml.c` and `ext/xml/compat.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::{Encoding, Kind, Parser};
use crate::builtin::Args;
use crate::call::Passed;
use crate::control::{Result, Unwind};
use crate::interp::Interp;
use blitz_libxml::{Entity, Event, Name, capture};
use blitz_runtime::array::Key;
use blitz_runtime::{Array, Value};

/// Parses a piece of the document. The library's own reports go where
/// `libxml_use_internal_errors` says, and are otherwise not shown.
pub fn run(interp: &Interp, args: &Args, parser: &Parser, data: &[u8], last: bool) -> Result<bool> {
    let object = args.values.first().cloned().unwrap_or_default();
    let huge = parser.state.borrow().parse_huge;
    let mut thrown: Option<Unwind> = None;
    parser.parsing.set(true);
    let (ok, errors) = capture(|| {
        parser.sax.parse(data, last, huge, &mut |event| {
            // Nothing more happens once a handler has thrown.
            if thrown.is_some() {
                return true;
            }
            handle(interp, parser, &object, event).unwrap_or_else(|unwind| {
                thrown = Some(unwind);
                true
            })
        })
    });
    parser.parsing.set(false);
    if let Some(unwind) = thrown {
        return Err(unwind);
    }
    crate::ext::libxml::collect(interp, errors);
    Ok(ok)
}

/// Text in the encoding the handlers get.
fn decode(parser: &Parser, text: &[u8]) -> Vec<u8> {
    let limit = match parser.state.borrow().target {
        Encoding::Utf8 => return text.to_vec(),
        Encoding::Latin1 => 0xFF,
        Encoding::Ascii => 0x7F,
    };
    let text = String::from_utf8_lossy(text);
    text.chars().map(|c| if u32::from(c) <= limit { c as u8 } else { b'?' }).collect()
}

/// As `decode`, for element and attribute names, which may be upper-cased.
fn decode_name(parser: &Parser, name: &[u8]) -> Vec<u8> {
    let mut name = decode(parser, name);
    if parser.state.borrow().case_folding {
        name.make_ascii_uppercase();
    }
    name
}

/// A name with its namespace in front.
fn qualified(parser: &Parser, name: &Name<'_>) -> Vec<u8> {
    match name.uri {
        Some(uri) => [uri, &parser.separator, name.local].concat(),
        None => name.local.to_vec(),
    }
}

fn optional(parser: &Parser, text: Option<&[u8]>) -> Value {
    text.map_or(Value::Bool(false), |text| Value::str(decode(parser, text)))
}

fn has(parser: &Parser, kind: Kind) -> bool {
    parser.state.borrow().slots[kind as usize].handler.is_some()
}

fn installed(parser: &Parser, kind: Kind) -> bool {
    parser.state.borrow().slots[kind as usize].installed
}

/// Calls a handler, if there is one, with the parser and `rest`.
fn call(interp: &Interp, parser: &Parser, object: &Value, kind: Kind, rest: Vec<Value>) -> Result<Value> {
    let target = parser.state.borrow().slots[kind as usize].handler.as_ref().map(|h| h.target.clone());
    let Some(target) = target else { return Ok(Value::Null) };
    let args = std::iter::once(object.clone()).chain(rest).map(Passed::value).collect();
    interp.call_target(&target, args)
}

/// Gives the default handler what no other handler was set for.
fn default(interp: &Interp, parser: &Parser, object: &Value, text: &[u8]) -> Result<()> {
    if !has(parser, Kind::Default) {
        return Ok(());
    }
    let text = Value::str(decode(parser, text));
    call(interp, parser, object, Kind::Default, vec![text])?;
    Ok(())
}

/// Returns false to stop the parser.
fn handle(interp: &Interp, parser: &Parser, object: &Value, event: Event<'_>) -> Result<bool> {
    match event {
        Event::Entity { name, entity } => reference(interp, parser, object, name, entity),
        other => notify(interp, parser, object, other).map(|()| true),
    }
}

/// An entity reference. The external entity handler may refuse it, which stops
/// the parser.
fn reference(interp: &Interp, parser: &Parser, object: &Value, name: &[u8], entity: Entity<'_>) -> Result<bool> {
    let (predefined, content) = match entity {
        Entity::External { system, public } => {
            if !installed(parser, Kind::ExternalEntity) {
                return Ok(true);
            }
            let rest = vec![
                optional(parser, Some(name)),
                Value::str(""),
                optional(parser, system),
                optional(parser, public),
            ];
            let accepted = call(interp, parser, object, Kind::ExternalEntity, rest)?;
            return Ok(blitz_runtime::convert::to_int(&accepted) != 0);
        }
        Entity::Unparsed => return Ok(true),
        Entity::Undeclared => (false, None),
        Entity::Predefined(content) => (true, Some(content)),
        Entity::Internal(content) => (false, Some(content)),
    };
    if installed(parser, Kind::Default) && !(predefined && installed(parser, Kind::Text)) {
        default(interp, parser, object, &[b"&", name, b";"].concat())?;
    } else if let Some(content) = content
        && installed(parser, Kind::Text)
    {
        notify(interp, parser, object, Event::Text(content))?;
    }
    Ok(true)
}

fn notify(interp: &Interp, parser: &Parser, object: &Value, event: Event<'_>) -> Result<()> {
    match event {
        Event::Namespace(prefix, uri) => {
            let rest = vec![optional(parser, prefix), optional(parser, uri)];
            call(interp, parser, object, Kind::StartNamespace, rest).map(drop)
        }
        Event::StartElement { name, attributes, tag } => {
            if !installed(parser, Kind::Start) {
                return default(interp, parser, object, &tag);
            }
            parser.state.borrow_mut().level += 1;
            let name = decode_name(parser, &qualified(parser, &name));
            let mut array = Array::new();
            // What the names and values take in PHP's array: many attributes,
            // or long namespace names, can be far larger than the document.
            let mut taken = 0;
            for (attribute, value) in attributes {
                let key = decode_name(parser, &qualified(parser, &attribute));
                taken += key.len() + value.len() + 64;
                interp.check_string_growth(taken)?;
                array.set(Key::from_bytes(&key), Value::str(decode(parser, value)));
            }
            let skip = parser.state.borrow().skip_tag_start;
            let stripped = name.get(skip..).unwrap_or_default();
            let rest = vec![Value::str(stripped), Value::array(array.clone())];
            call(interp, parser, object, Kind::Start, rest)?;
            let mut state = parser.state.borrow_mut();
            let state = &mut *state;
            match &mut state.structure {
                Some(structure) => structure.start(interp, name, array, state.level, skip, &mut state.counter),
                None => Ok(()),
            }
        }
        Event::EndElement(written) => {
            if !installed(parser, Kind::End) {
                let mut end = b"</".to_vec();
                if let Some(prefix) = written.prefix {
                    end.extend_from_slice(prefix);
                    end.push(b':');
                }
                end.extend_from_slice(written.local);
                end.push(b'>');
                return default(interp, parser, object, &end);
            }
            let name = decode_name(parser, &qualified(parser, &written));
            let skip = parser.state.borrow().skip_tag_start;
            let stripped = name.get(skip..).unwrap_or_default();
            call(interp, parser, object, Kind::End, vec![Value::str(stripped)])?;
            let mut state = parser.state.borrow_mut();
            let state = &mut *state;
            if let Some(structure) = &mut state.structure {
                structure.end(&name, state.level, skip, &mut state.counter);
            }
            state.level = state.level.saturating_sub(1);
            Ok(())
        }
        Event::Text(text) => {
            if !installed(parser, Kind::Text) {
                return default(interp, parser, object, text);
            }
            let text = decode(parser, text);
            if has(parser, Kind::Text) {
                call(interp, parser, object, Kind::Text, vec![Value::str(text.clone())])?;
            }
            let mut state = parser.state.borrow_mut();
            let state = &mut *state;
            let (skip, skip_white) = (state.skip_tag_start, state.skip_white);
            match &mut state.structure {
                Some(structure) => structure.text(interp, text, state.level, skip, skip_white, &mut state.counter),
                None => Ok(()),
            }
        }
        Event::Instruction(target, data) => {
            if !installed(parser, Kind::Instruction) {
                let full = [b"<?", target, b" ", data.unwrap_or(b"(null)"), b"?>"].concat();
                return default(interp, parser, object, &full);
            }
            let rest = vec![optional(parser, Some(target)), optional(parser, data)];
            call(interp, parser, object, Kind::Instruction, rest).map(drop)
        }
        Event::Comment(text) => default(interp, parser, object, &[b"<!--", text, b"-->"].concat()),
        // Handled by `reference`.
        Event::Entity { .. } => Ok(()),
        Event::Notation { name, public, system } => {
            let rest = vec![
                optional(parser, Some(name)),
                Value::Bool(false),
                optional(parser, system),
                optional(parser, public),
            ];
            call(interp, parser, object, Kind::Notation, rest).map(drop)
        }
        Event::UnparsedEntity { name, public, system, notation } => {
            let rest = vec![
                optional(parser, Some(name)),
                Value::Bool(false),
                optional(parser, system),
                optional(parser, public),
                optional(parser, notation),
            ];
            call(interp, parser, object, Kind::UnparsedEntity, rest).map(drop)
        }
    }
}
