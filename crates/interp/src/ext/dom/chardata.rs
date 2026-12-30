//! Text, comments, processing instructions and the other nodes that hold
//! only text: their data methods and constructors.
//!
//! Follows `ext/dom/characterdata.c`, `ext/dom/text.c`, `ext/dom/attr.c` and `ext/dom/processinginstruction.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::{attach, exception, fail, this_node, this_object, wrap, DomError, Methods};
use crate::builtin::Args;
use crate::control::Result;
use crate::interp::Interp;
use blitz_libxml::{valid_name, Node, NodeType};
use blitz_runtime::Value;

pub(super) fn methods(table: &mut Methods) {
    let data: &[&str] = &["DOMCharacterData"];
    table.add(data, "appendData", append_data);
    table.add(data, "substringData", substring_data);
    table.add(data, "insertData", insert_data);
    table.add(data, "deleteData", delete_data);
    table.add(data, "replaceData", replace_data);
    table.add(&["DOMText"], "__construct", construct_text);
    table.add(&["DOMText"], "isWhitespaceInElementContent", is_whitespace);
    table.add(&["DOMText"], "isElementContentWhitespace", is_whitespace);
    table.add(&["DOMText"], "splitText", split_text);
    table.add(&["DOMComment"], "__construct", construct_comment);
    table.add(&["DOMCdataSection"], "__construct", construct_cdata);
    table.add(&["DOMAttr"], "__construct", construct_attribute);
    table.add(&["DOMAttr"], "isId", is_id);
    table.add(&["DOMProcessingInstruction"], "__construct", construct_pi);
    table.add(&["DOMEntityReference"], "__construct", construct_reference);
    table.add(&["DOMDocumentFragment"], "__construct", construct_fragment);
}

/// The byte offset of character `index`, or the end of the text.
fn byte_offset(text: &[u8], index: usize) -> usize {
    text.iter()
        .enumerate()
        .filter(|(_, b)| **b & 0xC0 != 0x80)
        .map(|(i, _)| i)
        .nth(index)
        .unwrap_or(text.len())
}

/// The bytes of `count` characters from character `offset`, after checking
/// both against the text.
fn range(text: &[u8], offset: i64, count: i64) -> Option<(usize, usize)> {
    let length = super::properties::length_in_characters(text) as i64;
    if offset < 0 || count < 0 || offset > length {
        return None;
    }
    let end = offset.saturating_add(count).min(length);
    Some((byte_offset(text, offset as usize), byte_offset(text, end as usize)))
}

/// Replaces a range of the data.
fn splice(interp: &Interp, args: &mut Args, offset: i64, count: i64, with: &[u8]) -> Result<bool> {
    let node = this_node(interp, args)?;
    let mut text = node.content();
    let Some((start, end)) = range(&text, offset, count) else {
        fail(interp, &node, args, DomError::IndexSize)?;
        return Ok(false);
    };
    text.splice(start..end, with.iter().copied());
    node.set_text(&text);
    Ok(true)
}

fn append_data(interp: &Interp, args: &mut Args) -> Result<Value> {
    let node = this_node(interp, args)?;
    let mut text = node.content();
    text.extend_from_slice(&args.str(0));
    node.set_text(&text);
    Ok(Value::Bool(true))
}

fn substring_data(interp: &Interp, args: &mut Args) -> Result<Value> {
    let node = this_node(interp, args)?;
    let text = node.content();
    match range(&text, args.int(0), args.int(1)) {
        Some((start, end)) => Ok(Value::str(text[start..end].to_vec())),
        None => fail(interp, &node, args, DomError::IndexSize),
    }
}

fn insert_data(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (offset, data) = (args.int(0), args.str(1));
    Ok(Value::Bool(splice(interp, args, offset, 0, &data)?))
}

fn delete_data(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (offset, count) = (args.int(0), args.int(1));
    Ok(Value::Bool(splice(interp, args, offset, count, b"")?))
}

fn replace_data(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (offset, count, data) = (args.int(0), args.int(1), args.str(2));
    Ok(Value::Bool(splice(interp, args, offset, count, &data)?))
}

fn is_whitespace(interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = this_node(interp, args)?.content();
    Ok(Value::Bool(text.iter().all(|b| b" \t\r\n".contains(b))))
}

fn split_text(interp: &Interp, args: &mut Args) -> Result<Value> {
    let node = this_node(interp, args)?;
    let offset = args.int(0);
    if offset < 0 {
        return Err(interp.value_error(format!("{}(): Argument #1 ($offset) must be greater than or equal to 0", args.function.name)));
    }
    let text = node.content();
    if !matches!(node.kind(), NodeType::Text | NodeType::CData) || offset > super::properties::length_in_characters(&text) as i64 {
        return Ok(Value::Bool(false));
    }
    let at = byte_offset(&text, offset as usize);
    node.set_text(&text[..at]);
    // The part split off a CDATA section is a text node.
    let rest = node.document().new_text(&text[at..]);
    if let Some(parent) = node.parent() {
        parent.insert(&rest, node.next_sibling().as_ref());
    }
    wrap(interp, &rest)
}

fn is_id(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(this_node(interp, args)?.is_id()))
}

/// Gives `$this` a new node that belongs to no document.
fn made(interp: &Interp, args: &Args, make: impl FnOnce(&Node) -> Option<Node>) -> Result<Value> {
    let object = this_object(interp, args)?;
    if let Some(node) = make(&super::document::without_document()) {
        attach(&object, &node);
    }
    Ok(Value::Null)
}

fn argument(args: &Args, index: usize) -> Vec<u8> {
    args.non_null(index).map_or_else(Vec::new, |_| args.str(index).to_vec())
}

fn construct_text(interp: &Interp, args: &mut Args) -> Result<Value> {
    let data = argument(args, 0);
    made(interp, args, |d| Some(d.new_text(&data)))
}

fn construct_comment(interp: &Interp, args: &mut Args) -> Result<Value> {
    let data = argument(args, 0);
    made(interp, args, |d| Some(d.new_comment(&data)))
}

fn construct_cdata(interp: &Interp, args: &mut Args) -> Result<Value> {
    let data = argument(args, 0);
    made(interp, args, |d| Some(d.new_cdata(&data)))
}

fn construct_fragment(interp: &Interp, args: &mut Args) -> Result<Value> {
    made(interp, args, |d| Some(d.new_fragment()))
}

fn check_name(interp: &Interp, name: &[u8]) -> Result<()> {
    if valid_name(name) { Ok(()) } else { Err(exception(interp, DomError::InvalidCharacter)) }
}

fn construct_attribute(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (name, value) = (argument(args, 0), argument(args, 1));
    check_name(interp, &name)?;
    made(interp, args, |d| Some(d.new_attribute(&name, &value)))
}

fn construct_pi(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (name, data) = (argument(args, 0), argument(args, 1));
    check_name(interp, &name)?;
    made(interp, args, |d| Some(d.new_pi(&name, &data)))
}

fn construct_reference(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = argument(args, 0);
    check_name(interp, &name)?;
    made(interp, args, |d| d.new_entity_reference(&name))
}
