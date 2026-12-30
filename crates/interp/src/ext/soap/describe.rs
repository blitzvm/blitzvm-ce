//! The lines of `__getFunctions` and `__getTypes`.
//!
//! A close port of php-src ext/soap/soap.c (BSD-3-Clause, The PHP Group and
//! Contributors; authors Brad Lafountain, Shane Caraveo, Dmitry Stogov; see
//! THIRD_PARTY_NOTICES.md).

use super::encoding::MAX_DEPTH;
use super::ns;
use super::sdl::*;
use super::types::{IS_ARRAY, SOAP_ENC_ARRAY};

fn encoder_name(sdl: &Sdl, encoder: Option<EncoderId>) -> Option<&[u8]> {
    sdl.encoders[encoder?].name.as_deref()
}

fn parameters(sdl: &Sdl, list: &[Param], text: &mut Vec<u8>) {
    for (position, param) in list.iter().enumerate() {
        if position > 0 {
            text.extend_from_slice(b", ");
        }
        text.extend_from_slice(encoder_name(sdl, param.encoder).unwrap_or(b"UNKNOWN"));
        text.extend_from_slice(b" $");
        text.extend_from_slice(&param.name);
    }
}

pub fn function(sdl: &Sdl, function: &Function) -> Vec<u8> {
    let mut text = Vec::new();
    match function.response.as_deref().unwrap_or_default() {
        [] => text.extend_from_slice(b"void "),
        [only] => {
            text.extend_from_slice(encoder_name(sdl, only.encoder).unwrap_or(b"UNKNOWN"));
            text.push(b' ');
        }
        several => {
            text.extend_from_slice(b"list(");
            parameters(sdl, several, &mut text);
            text.extend_from_slice(b") ");
        }
    }
    text.extend_from_slice(&function.name);
    text.push(b'(');
    parameters(sdl, function.request.as_deref().unwrap_or_default(), &mut text);
    text.push(b')');
    text
}

pub fn schema_type(sdl: &Sdl, id: TypeId) -> Vec<u8> {
    let mut text = Vec::new();
    write_type(sdl, id, 0, &mut text);
    text
}

fn write_model(sdl: &Sdl, model: &Model, level: u32, text: &mut Vec<u8>) {
    if level > MAX_DEPTH {
        return;
    }
    match &model.kind {
        ModelKind::Element(id) => {
            write_type(sdl, *id, level, text);
            text.extend_from_slice(b";\n");
        }
        ModelKind::Any => {
            text.extend(std::iter::repeat_n(b' ', level as usize));
            text.extend_from_slice(b"<anyXML> any;\n");
        }
        ModelKind::Sequence(parts) | ModelKind::All(parts) | ModelKind::Choice(parts) => {
            for part in parts {
                write_model(sdl, part, level, text);
            }
        }
        ModelKind::Group(group) => {
            if let Some(model) = &sdl.types[*group].model {
                write_model(sdl, model, level, text);
            }
        }
        ModelKind::GroupRef(_) => {}
    }
}

/// The attribute that declares something of an array, and the value of its
/// `wsdl:` attribute.
fn declared<'a>(schema: &'a SchemaType, encoding: &[u8], name: &str, wsdl_name: &str) -> Option<&'a [u8]> {
    let attribute = schema.attribute(&[encoding, b":", name.as_bytes()].concat())?;
    let (_, value) = attribute.extra.get(&[ns::WSDL, b":", wsdl_name.as_bytes()].concat())?;
    Some(value)
}

fn write_array(sdl: &Sdl, schema: &SchemaType, text: &mut Vec<u8>) {
    if let Some(value) = declared(schema, ns::SOAP_1_1_ENCODING, "arrayType", "arrayType") {
        let open = value.iter().position(|&b| b == b'[');
        let item = &value[..open.unwrap_or(value.len())];
        text.extend_from_slice(if item.is_empty() { b"anyType" } else { item });
        text.push(b' ');
        text.extend_from_slice(&schema.name);
        text.extend_from_slice(open.map_or(b"".as_slice(), |open| &value[open..]));
        return;
    }
    let only = match schema.elements.as_slice() {
        [(_, element)] => encoder_name(sdl, sdl.types[*element].encoder),
        _ => None,
    };
    let item = declared(schema, ns::SOAP_1_2_ENCODING, "itemType", "itemType").or(only);
    text.extend_from_slice(item.unwrap_or(b"anyType"));
    text.push(b' ');
    text.extend_from_slice(&schema.name);
    text.push(b'[');
    text.extend_from_slice(declared(schema, ns::SOAP_1_2_ENCODING, "arraySize", "itemType").unwrap_or_default());
    text.push(b']');
}

/// The type whose value a derived struct holds as `_`.
fn has_simple_base(sdl: &Sdl, encoder: EncoderId) -> bool {
    let mut current = sdl.encoders[encoder].clone();
    for _ in 0..MAX_DEPTH {
        let Some(id) = current.schema_type else { return true };
        let schema = &sdl.types[id];
        let Some(next) = schema.encoder.map(|index| sdl.encoders[index].clone()) else {
            return false;
        };
        let simple = matches!(schema.kind, TypeKind::Simple | TypeKind::List | TypeKind::Union);
        if simple || std::rc::Rc::ptr_eq(&next, &current) {
            return true;
        }
        current = next;
    }
    true
}

fn write_type(sdl: &Sdl, id: TypeId, level: u32, text: &mut Vec<u8>) {
    let schema = &sdl.types[id];
    let spaces = vec![b' '; level as usize];
    text.extend_from_slice(&spaces);
    match schema.kind {
        TypeKind::Simple => {
            match schema.encoder {
                Some(encoder) => text.extend_from_slice(encoder_name(sdl, Some(encoder)).unwrap_or_default()),
                None => text.extend_from_slice(b"anyType"),
            }
            text.push(b' ');
            text.extend_from_slice(&schema.name);
            if !schema.enumeration.is_empty() {
                text.extend_from_slice(b" {");
                text.extend_from_slice(&schema.enumeration.join(b", ".as_slice()));
                text.push(b'}');
            }
        }
        TypeKind::List | TypeKind::Union => {
            text.extend_from_slice(if schema.kind == TypeKind::List { b"list " } else { b"union " });
            text.extend_from_slice(&schema.name);
            if !schema.elements.is_empty() {
                let names: Vec<&[u8]> =
                    schema.elements.iter().map(|(_, item)| sdl.types[*item].name.as_slice()).collect();
                text.extend_from_slice(b" {");
                // PHP separates the members of a union, never of a list.
                let separator: &[u8] = if schema.kind == TypeKind::List { b"" } else { b"," };
                text.extend_from_slice(&names.join(separator));
                text.push(b'}');
            }
        }
        TypeKind::Complex | TypeKind::Restriction | TypeKind::Extension => {
            let code = schema.encoder.map(|index| sdl.encoders[index].code);
            if code.is_some_and(|code| code == IS_ARRAY || code == SOAP_ENC_ARRAY) {
                write_array(sdl, schema, text);
                return;
            }
            text.extend_from_slice(b"struct ");
            text.extend_from_slice(&schema.name);
            text.extend_from_slice(b" {\n");
            if schema.kind != TypeKind::Complex
                && let Some(encoder) = schema.encoder
                && has_simple_base(sdl, encoder)
            {
                text.extend_from_slice(&spaces);
                text.push(b' ');
                text.extend_from_slice(encoder_name(sdl, Some(encoder)).unwrap_or_default());
                text.extend_from_slice(b" _;\n");
            }
            if let Some(model) = &schema.model {
                write_model(sdl, model, level + 1, text);
            }
            for (_, attribute) in &schema.attributes {
                text.extend_from_slice(&spaces);
                text.push(b' ');
                text.extend_from_slice(encoder_name(sdl, attribute.encoder).unwrap_or(b"UNKNOWN"));
                text.push(b' ');
                text.extend_from_slice(attribute.name.as_deref().unwrap_or_default());
                text.extend_from_slice(b";\n");
            }
            text.extend_from_slice(&spaces);
            text.push(b'}');
        }
    }
}
