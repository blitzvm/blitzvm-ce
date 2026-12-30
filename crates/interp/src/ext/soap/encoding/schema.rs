//! Values of a type the schema declares: simple, list, union, complex.
//!
//! A close port of php-src ext/soap/php_encoding.c (BSD-3-Clause, The PHP Group and
//! Contributors; authors Brad Lafountain, Shane Caraveo, Dmitry Stogov; see
//! THIRD_PARTY_NOTICES.md).

use super::{Coder, Enc};
use crate::ext::soap::fail::{fail, Result};
use crate::ext::soap::sdl::{TypeKind, Use};
use crate::ext::soap::types::*;
use blitz_libxml::{Node, NodeType};
use blitz_runtime::Value;
use std::rc::Rc;

impl Coder<'_> {
    fn base(&self, id: usize) -> Option<Enc> {
        self.sdl.types[id].encoder.map(|index| self.sdl.encoders[index].clone())
    }

    fn is_array_base(base: &Option<Enc>) -> bool {
        base.as_ref().is_some_and(|base| base.code == IS_ARRAY || base.code == SOAP_ENC_ARRAY)
    }

    pub(super) fn schema_to_value(&mut self, encoder: &Enc, node: &Node) -> Result<Value> {
        let Some(id) = encoder.schema_type else { return self.guess_to_value(encoder, node) };
        let base = self.base(id);
        match self.sdl.types[id].kind {
            TypeKind::Simple => match base {
                Some(base) if !Rc::ptr_eq(encoder, &base) => {
                    let base = self.mapped(&base).unwrap_or(base);
                    self.decode(&base, node)
                }
                _ => self.guess_to_value(encoder, node),
            },
            TypeKind::List | TypeKind::Union => {
                let mut text = (**encoder).clone();
                text.codec = crate::ext::soap::sdl::Codec::Token;
                self.scalar_to_value(&Rc::new(text), node)
            }
            TypeKind::Complex | TypeKind::Restriction | TypeKind::Extension => {
                if Self::is_array_base(&base) {
                    self.array_to_value(encoder, node)
                } else {
                    self.object_to_value(encoder, node, None)
                }
            }
        }
    }

    pub(super) fn schema_to_xml(&mut self, encoder: &Enc, value: &Value, style: Use, parent: &Node) -> Result<Node> {
        let Some(id) = encoder.schema_type else {
            let node = self.guess_to_xml(encoder, value, style, parent)?;
            if style == Use::Encoded {
                self.set_type_of(&node, encoder)?;
            }
            return Ok(node);
        };
        if self.depth >= super::MAX_DEPTH {
            return Err(fail("Encoding: Nesting level too deep"));
        }
        self.interp.check_stack()?;
        let base = self.base(id);
        self.depth += 1;
        let node = match self.sdl.types[id].kind {
            TypeKind::Simple => match base {
                Some(base) if !Rc::ptr_eq(encoder, &base) => self.to_xml(Some(base), value, style, parent),
                _ => self.guess_to_xml(encoder, value, style, parent),
            },
            TypeKind::List | TypeKind::Union => self.list_to_xml(encoder, value, style, parent),
            TypeKind::Complex | TypeKind::Restriction | TypeKind::Extension => {
                let written = if Self::is_array_base(&base) {
                    self.array_to_xml(encoder, value, style, parent)
                } else {
                    self.object_to_xml(encoder, value, style, parent)
                };
                self.depth -= 1;
                return written;
            }
        };
        self.depth -= 1;
        let node = node?;
        if style == Use::Encoded && node.kind() == NodeType::Element {
            self.set_type_of(&node, encoder)?;
        }
        Ok(node)
    }
}
