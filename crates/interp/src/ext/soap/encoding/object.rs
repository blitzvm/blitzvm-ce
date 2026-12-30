//! Objects, and the content models of complex types.
//!
//! A close port of php-src ext/soap/php_encoding.c (BSD-3-Clause, The PHP Group and
//! Contributors; authors Brad Lafountain, Shane Caraveo, Dmitry Stogov; see
//! THIRD_PARTY_NOTICES.md).

use super::{is_nil, Coder, Enc};
use crate::control::Result as Control;
use crate::ext::soap::fail::{fail, Result};
use crate::ext::soap::ns;
use crate::ext::soap::sdl::{Attribute, Codec, Form, Model, ModelKind, SchemaType, TypeId, TypeKind, Use};
use crate::ext::soap::types::*;
use crate::ext::soap::xml;
use crate::interp::Interp;
use blitz_libxml::{Node, NodeType};
use blitz_runtime::object::unmangle;
use blitz_runtime::{Array, Key, Object, Str, Value};

/// The type number PHP gives a value, for the encoder that goes by it.
pub fn code_of(value: &Value) -> i64 {
    match value {
        Value::Uninit | Value::Null => IS_NULL,
        Value::Bool(false) => IS_FALSE,
        Value::Bool(true) => IS_TRUE,
        Value::Int(_) => IS_LONG,
        Value::Float(_) => IS_DOUBLE,
        Value::String(_) => IS_STRING,
        Value::Array(_) => IS_ARRAY,
        Value::Object(_) => IS_OBJECT,
        Value::Resource(_) => 9,
    }
}

/// The key of the property of this name, whatever its visibility.
fn property_key(object: &Object, name: &[u8]) -> Option<Key> {
    let props = object.props.borrow();
    let plain = Key::from_bytes(name);
    if props.contains_key(&plain) {
        return Some(plain);
    }
    props.keys().find(|key| matches!(key, Key::Str(k) if k.first() == Some(&0) && unmangle(k).1 == name)).cloned()
}

/// A property of an object, or the element of an array.
pub fn property(value: &Value, name: &[u8]) -> Option<Value> {
    let found = match value {
        Value::Object(object) => {
            let key = property_key(object, name)?;
            object.props.borrow().get(&key)
        }
        Value::Array(array) => array.get(&Key::from_bytes(name)),
        _ => None,
    };
    found.filter(|v| !matches!(v, Value::Uninit))
}

pub fn set_property(target: &mut Value, name: &[u8], value: Value) {
    match target {
        Value::Object(object) => {
            let key = property_key(object, name).unwrap_or_else(|| Key::from_bytes(name));
            object.props.borrow_mut().set(key, value);
        }
        Value::Array(array) => {
            std::rc::Rc::make_mut(array).set(Key::from_bytes(name), value);
        }
        _ => {}
    }
}

fn unset_property(target: &mut Value, name: &[u8]) {
    match target {
        Value::Object(object) => {
            if let Some(key) = property_key(object, name) {
                let old = object.props.borrow_mut().remove(&key);
                drop(old);
            }
        }
        Value::Array(array) => {
            std::rc::Rc::make_mut(array).remove(&Key::from_bytes(name));
        }
        _ => {}
    }
}

/// Adds `value` to what is at `name`, which becomes a list.
fn add_to_list(list: &mut Value, value: Value) {
    if let Value::Array(array) = list {
        std::rc::Rc::make_mut(array).push(value);
    }
}

fn instantiate(interp: &Interp, class: &[u8]) -> Control<Value> {
    let class = interp.require_class(class)?;
    Ok(Value::Object(interp.instantiate(&class)?))
}

impl Coder<'_> {
    fn is_simple(&self, id: TypeId) -> bool {
        matches!(self.sdl.types[id].kind, TypeKind::Simple | TypeKind::List | TypeKind::Union)
    }

    fn type_of(&self, encoder: &Enc) -> Option<TypeId> {
        encoder.schema_type
    }

    /// Whether the type's base encoder is another one than `encoder`.
    fn base_of(&self, encoder: &Enc, id: TypeId) -> Option<Enc> {
        let base = self.sdl.types[id].encoder.map(|index| self.sdl.encoders[index].clone())?;
        (!std::rc::Rc::ptr_eq(encoder, &base)).then_some(base)
    }

    /// The first simple type down the chain of restrictions.
    fn simple_base(&self, base: Enc) -> Option<Enc> {
        let mut current = base;
        for _ in 0..super::MAX_DEPTH {
            match current.schema_type {
                Some(id) if !self.is_simple(id) => {
                    current = self.sdl.types[id].encoder.map(|index| self.sdl.encoders[index].clone())?;
                }
                _ => return Some(current),
            }
        }
        None
    }

    /// The class a `classmap` option gives the type.
    fn mapped_class(&self, encoder: &Enc) -> Control<Option<Vec<u8>>> {
        let (Some(map), Some(name)) = (&self.class_map, &encoder.name) else { return Ok(None) };
        let clark = encoder.ns.as_ref().map(|ns| [b"{", ns.as_slice(), b"}", name].concat());
        let found = clark.and_then(|key| map.get(&Key::from_bytes(&key))).or_else(|| map.get(&Key::from_bytes(name)));
        match found {
            Some(Value::String(class)) if self.interp.autoload_class(&class)?.is_some() => Ok(Some(class.to_vec())),
            _ => Ok(None),
        }
    }

    pub(super) fn object_to_value(&mut self, encoder: &Enc, node: &Node, class: Option<Vec<u8>>) -> Result<Value> {
        let class = match class {
            Some(class) => Some(class),
            None => self.mapped_class(encoder)?,
        };
        let class_name = class.clone().unwrap_or_else(|| b"stdClass".to_vec());
        let Some(id) = self.type_of(encoder) else {
            return self.plain_object(node, &class_name);
        };
        let mut result;
        let mut redo_any = None;
        let kind = self.sdl.types[id].kind;
        let base = self.base_of(encoder, id);
        match (kind, base) {
            (TypeKind::Restriction, Some(base)) => match self.simple_base(base) {
                Some(simple) => {
                    if let Some(known) = self.known_value(node) {
                        return Ok(known);
                    }
                    result = instantiate(self.interp, &class_name)?;
                    let value = self.decode(&simple, node)?;
                    set_property(&mut result, b"_", value);
                }
                None => {
                    if is_nil(node) {
                        return Ok(Value::Null);
                    }
                    if let Some(known) = self.known_value(node) {
                        return Ok(known);
                    }
                    result = instantiate(self.interp, &class_name)?;
                    self.remember_value(node, &result);
                }
            },
            (TypeKind::Extension, Some(base)) => {
                let complex_base = base.schema_type.is_some_and(|id| !self.is_simple(id));
                if complex_base {
                    if is_nil(node) {
                        return Ok(Value::Null);
                    }
                    if let Some(known) = self.known_value(node) {
                        return Ok(known);
                    }
                    result = if class.is_some() && self.decodes_into_class(&base) {
                        self.object_to_value(&base, node, class.clone())?
                    } else {
                        self.decode(&base, node)?
                    };
                    self.remember_value(node, &result);
                    redo_any = property(&result, b"any");
                    if class.is_some()
                        && let Value::Object(object) = &result
                        && !self.interp.class_of(object).name.eq_ignore_ascii_case(&class_name)
                    {
                        let typed = instantiate(self.interp, &class_name)?;
                        if let Value::Object(typed) = &typed {
                            let props = object.props.borrow().pairs();
                            for (key, value) in props {
                                typed.props.borrow_mut().set(key, value);
                            }
                        }
                        result = typed;
                        self.remember_value(node, &result);
                    }
                } else {
                    if let Some(known) = self.known_value(node) {
                        return Ok(known);
                    }
                    result = instantiate(self.interp, &class_name)?;
                    self.remember_value(node, &result);
                    let value = self.decode(&base, node)?;
                    set_property(&mut result, b"_", value);
                }
            }
            _ => {
                if is_nil(node) {
                    return Ok(Value::Null);
                }
                if let Some(known) = self.known_value(node) {
                    return Ok(known);
                }
                result = instantiate(self.interp, &class_name)?;
                self.remember_value(node, &result);
            }
        }
        let sdl = self.sdl.clone();
        let schema: &SchemaType = &sdl.types[id];
        if let Some(model) = &schema.model {
            self.model_to_value(&mut result, model, node)?;
            if redo_any.is_some() {
                if property(&result, b"any").is_none() {
                    self.any_content(&mut result, node)?;
                    self.remember_value(node, &result);
                } else {
                    unset_property(&mut result, b"any");
                }
            }
        }
        for (_, attribute) in &schema.attributes {
            self.attribute_to_value(&mut result, attribute, node)?;
        }
        Ok(result)
    }

    /// Whether decoding the base can create the derived class directly.
    fn decodes_into_class(&self, base: &Enc) -> bool {
        let Some(id) = base.schema_type else { return false };
        let schema = &self.sdl.types[id];
        base.codec == Codec::Schema
            && base.user.is_none()
            && matches!(schema.kind, TypeKind::Complex | TypeKind::Restriction | TypeKind::Extension)
            && schema.encoder.is_none_or(|index| {
                let code = self.sdl.encoders[index].code;
                code != IS_ARRAY && code != SOAP_ENC_ARRAY
            })
    }

    fn attribute_to_value(&mut self, target: &mut Value, attribute: &Attribute, node: &Node) -> Result<()> {
        let Some(name) = &attribute.name else { return Ok(()) };
        let found = node.attributes().into_iter().find(|a| a.name() == *name).map(|a| a.content());
        let shown = |v: &[u8]| String::from_utf8_lossy(v).into_owned();
        let text = match found.filter(|v| !v.is_empty()) {
            Some(value) => {
                if let Some(fixed) = &attribute.fixed
                    && *fixed != value
                {
                    return Err(fail(format!(
                        "Encoding: Attribute '{}' has fixed value '{}' (value '{}' is not allowed)",
                        shown(name),
                        shown(fixed),
                        shown(&value)
                    )));
                }
                Some(value)
            }
            None => attribute.fixed.clone().or_else(|| attribute.default.clone()),
        };
        if let Some(text) = text {
            let dummy = dummy_element(node, &text);
            let encoder = attribute.encoder.map(|index| self.sdl.encoders[index].clone());
            let value = self.to_value(encoder, &dummy)?;
            self.update_property(target, name, value)?;
        }
        Ok(())
    }

    /// An object for an element of no declared type: a property per child.
    fn plain_object(&mut self, node: &Node, class: &[u8]) -> Result<Value> {
        if is_nil(node) {
            return Ok(Value::Null);
        }
        if let Some(known) = self.known_value(node) {
            return Ok(known);
        }
        let mut result = instantiate(self.interp, class)?;
        self.remember_value(node, &result);
        let children = xml::elements(node);
        for (at, child) in children.iter().enumerate() {
            let value = self.to_value(None, child)?;
            let name = child.name();
            match property(&result, &name) {
                None => {
                    let repeated = children[at + 1..].iter().any(|other| other.name() == name);
                    let value = if repeated { Value::array(Array::from_values([value])) } else { value };
                    self.update_property(&mut result, &name, value)?;
                }
                Some(earlier) => {
                    let mut list = match earlier {
                        Value::Array(_) => earlier,
                        other => Value::array(Array::from_values([other])),
                    };
                    add_to_list(&mut list, value);
                    self.update_property(&mut result, &name, list)?;
                }
            }
        }
        Ok(result)
    }

    /// An element that takes what the schema fixes or defaults when empty.
    fn element_to_value(&mut self, id: TypeId, element: &Node, resolved: &Node) -> Result<Value> {
        let sdl = self.sdl.clone();
        let declared = &sdl.types[id];
        let encoder = declared.encoder.map(|index| sdl.encoders[index].clone());
        if let Some(text) = resolved.first_child().map(|c| c.content())
            && resolved.first_child().is_some_and(|c| c.kind() != NodeType::Element)
        {
            if let Some(fixed) = &declared.fixed
                && *fixed != text
            {
                return Err(fail(format!(
                    "Encoding: Element '{}' has fixed value '{}' (value '{}' is not allowed)",
                    String::from_utf8_lossy(&declared.name),
                    String::from_utf8_lossy(fixed),
                    String::from_utf8_lossy(&text)
                )));
            }
            return self.to_value(encoder, resolved);
        }
        let substitute = declared.fixed.as_ref().or_else(|| declared.default.as_ref().filter(|_| !declared.nillable));
        match substitute {
            Some(text) => {
                let dummy = dummy_element(element, text);
                self.to_value(encoder, &dummy)
            }
            None => self.to_value(encoder, resolved),
        }
    }

    fn model_to_value(&mut self, target: &mut Value, model: &Model, node: &Node) -> Result<()> {
        let sdl = self.sdl.clone();
        match &model.kind {
            ModelKind::Element(id) => {
                let name = &sdl.types[*id].name;
                let named: Vec<Node> =
                    xml::elements(node).into_iter().filter(|child| child.name() == *name).collect();
                let Some(first) = named.first() else { return Ok(()) };
                let resolved = self.resolve_reference(first)?;
                let mut value = self.element_to_value(*id, first, &resolved)?;
                if named.len() > 1 {
                    let mut list = vec![value];
                    for other in &named[1..] {
                        list.push(self.element_to_value(*id, other, other)?);
                    }
                    value = Value::array(Array::from_values(list));
                } else if (!value.is_null() || !sdl.types[*id].nillable)
                    && self.features & SINGLE_ELEMENT_ARRAYS != 0
                    && (model.max == -1 || model.max > 1)
                {
                    value = Value::array(Array::from_values([value]));
                }
                self.update_property(target, name, value)?;
            }
            ModelKind::All(content) | ModelKind::Sequence(content) | ModelKind::Choice(content) => {
                let mut any = false;
                for part in content {
                    if matches!(part.kind, ModelKind::Any) {
                        any = true;
                    } else {
                        self.model_to_value(target, part, node)?;
                    }
                }
                if any {
                    self.any_content(target, node)?;
                }
            }
            ModelKind::Group(id) => {
                if let Some(model) = &sdl.types[*id].model {
                    self.model_to_value(target, model, node)?;
                }
            }
            ModelKind::Any | ModelKind::GroupRef(_) => {}
        }
        Ok(())
    }

    /// Collects the elements no property was made of into `any`.
    fn any_content(&mut self, target: &mut Value, node: &Node) -> Result<()> {
        let encoder = self.default_encoder(XSD_ANYXML)?;
        let children = xml::elements(node);
        let mut any: Option<Value> = None;
        let mut name: Option<Vec<u8>> = None;
        let mut at = 0;
        while at < children.len() {
            let child = &children[at];
            at += 1;
            if property(target, &child.name()).is_some() {
                continue;
            }
            let mut value = self.to_value(Some(encoder.clone()), child)?;
            if let Some(found) = &any
                && !matches!(found, Value::Array(_))
            {
                let mut array = Array::new();
                match &name {
                    Some(name) => {
                        array.set(Key::from_bytes(name), found.clone());
                    }
                    None => {
                        array.push(found.clone());
                    }
                }
                any = Some(Value::array(array));
            }
            let is_markup = matches!(&value, Value::String(s) if s.first() == Some(&b'<'));
            if is_markup {
                name = None;
                while at < children.len() {
                    let Value::String(more) = self.to_value(Some(encoder.clone()), &children[at])? else { break };
                    if let Value::String(text) = &value {
                        value = Value::str([text.as_slice(), &more].concat());
                    }
                    at += 1;
                }
            } else {
                name = Some(child.name());
            }
            match &mut any {
                None => match name.take() {
                    Some(key) => {
                        let mut array = Array::new();
                        array.set(Key::from_bytes(&key), value);
                        any = Some(Value::array(array));
                    }
                    None => any = Some(value),
                },
                Some(Value::Array(array)) => {
                    let array = std::rc::Rc::make_mut(array);
                    match name.take() {
                        Some(key) => {
                            let key = Key::from_bytes(&key);
                            match array.get(&key) {
                                Some(earlier) => {
                                    let mut list = match earlier {
                                        Value::Array(_) => earlier,
                                        other => Value::array(Array::from_values([other])),
                                    };
                                    add_to_list(&mut list, value);
                                    array.set(key, list);
                                }
                                None => {
                                    array.set(key, value);
                                }
                            }
                        }
                        None => {
                            array.push(value);
                        }
                    }
                }
                Some(_) => {}
            }
        }
        if let Some(any) = any {
            self.update_property(target, name.as_deref().unwrap_or(b"any"), any)?;
        }
        Ok(())
    }

    fn qualify(&mut self, element: &Node, declared: &SchemaType, style: Use) {
        if style == Use::Literal
            && declared.form == Form::Qualified
            && let Some(namens) = &declared.namens
        {
            let ns = self.add_ns(element, namens);
            element.use_ns(ns.prefix.as_deref(), &ns.href);
        }
    }

    fn nil_element(&mut self, parent: &Node, name: &[u8]) -> Result<Node> {
        let element = xml::append_element(parent, name);
        self.set_nil(&element)?;
        Ok(element)
    }

    fn check_fixed(&self, element: &Node, declared: &SchemaType) -> Result<()> {
        if let Some(fixed) = &declared.fixed
            && let Some(child) = element.first_child()
            && child.kind() != NodeType::Element
            && child.content() != *fixed
        {
            return Err(fail(format!(
                "Encoding: Element '{}' has fixed value '{}' (value '{}' is not allowed)",
                String::from_utf8_lossy(&declared.name),
                String::from_utf8_lossy(fixed),
                String::from_utf8_lossy(&child.content())
            )));
        }
        Ok(())
    }

    fn write_element(&mut self, parent: &Node, id: TypeId, value: &Value, style: Use) -> Result<()> {
        let sdl = self.sdl.clone();
        let declared = &sdl.types[id];
        let element = if value.is_null() && declared.nillable {
            self.nil_element(parent, b"BOGUS")?
        } else {
            let encoder = declared.encoder.map(|index| sdl.encoders[index].clone());
            let element = self.to_xml(encoder, value, style, parent)?;
            self.check_fixed(&element, declared)?;
            element
        };
        element.set_name(&declared.name);
        self.qualify(&element, declared, style);
        Ok(())
    }

    /// What `__get` gives for a property the object does not have
    /// (get_zval_property reads silently, so `__isset` is asked first).
    fn magic_property(&mut self, value: &Value, name: &[u8]) -> Result<Option<Value>> {
        let Value::Object(object) = value else { return Ok(None) };
        let class = self.interp.class_of(object);
        if class.method(b"__get").is_none() {
            return Ok(None);
        }
        let name = Str::from(name.to_vec());
        if class.method(b"__isset").is_some() {
            let asked = self.interp.call_named_method(object, "__isset", vec![Value::String(name.clone())])?;
            if !self.interp.truthy(&asked)? {
                return Ok(None);
            }
        }
        Ok(Some(self.interp.read_property(object, &name)?))
    }

    /// Sets a property as zend_update_property does: one the object does not
    /// have goes to `__set`.
    fn update_property(&mut self, target: &mut Value, name: &[u8], value: Value) -> Result<()> {
        if let Value::Object(object) = target
            && property(&Value::Object(object.clone()), name).is_none()
            && self.interp.class_of(object).method(b"__set").is_some()
        {
            let args = vec![Value::str(name.to_vec()), value];
            self.interp.call_named_method(object, "__set", args)?;
            return Ok(());
        }
        set_property(target, name, value);
        Ok(())
    }

    /// Writes the properties a content model asks for. Gives 0 when the value
    /// does not fit, 2 when nothing was there and nothing had to be.
    fn model_to_xml(&mut self, node: &Node, model: &Model, value: &Value, style: Use, strict: bool) -> Result<u8> {
        let sdl = self.sdl.clone();
        let repeats = model.max == -1 || model.max > 1;
        match &model.kind {
            ModelKind::Element(id) => {
                let declared = &sdl.types[*id];
                let data = match property(value, &declared.name) {
                    Some(data) => Some(data),
                    None => self.magic_property(value, &declared.name)?,
                };
                if data.as_ref().is_some_and(Value::is_null) && !declared.nillable && model.min > 0 && !strict {
                    return Ok(0);
                }
                match data {
                    Some(Value::Array(list)) if repeats && list.is_list() => {
                        for item in list.values() {
                            self.write_element(node, *id, &item, style)?;
                        }
                        Ok(1)
                    }
                    Some(data) => {
                        if data.is_null() && !declared.nillable && model.min == 0 {
                            return Ok(1);
                        }
                        self.write_element(node, *id, &data, style)?;
                        Ok(1)
                    }
                    None if strict && declared.nillable && model.min > 0 => {
                        let element = self.nil_element(node, &declared.name)?;
                        self.qualify(&element, declared, style);
                        Ok(1)
                    }
                    None if model.min == 0 => Ok(2),
                    None if strict => Err(fail(format!(
                        "Encoding: object has no '{}' property",
                        String::from_utf8_lossy(&declared.name)
                    ))),
                    None => Ok(0),
                }
            }
            ModelKind::Any => match property(value, b"any") {
                Some(data) => {
                    let encoder = self.default_encoder(XSD_ANYXML)?;
                    match data {
                        Value::Array(list) if repeats && list.is_list() => {
                            for item in list.values() {
                                self.to_xml(Some(encoder.clone()), &item, style, node)?;
                            }
                        }
                        data => {
                            self.to_xml(Some(encoder), &data, style, node)?;
                        }
                    }
                    Ok(1)
                }
                None if model.min == 0 => Ok(2),
                None if strict => Err(fail("Encoding: object has no 'any' property")),
                None => Ok(0),
            },
            ModelKind::Sequence(content) | ModelKind::All(content) => {
                let mut strict = strict;
                for part in content {
                    if self.model_to_xml(node, part, value, style, strict && part.min > 0)? == 0
                        && (!strict || part.min > 0)
                    {
                        return Ok(0);
                    }
                    strict = true;
                }
                Ok(1)
            }
            ModelKind::Choice(content) => {
                let mut result = 0;
                for part in content {
                    match self.model_to_xml(node, part, value, style, false)? {
                        1 => return Ok(1),
                        0 => {}
                        _ => result = 1,
                    }
                }
                Ok(result)
            }
            ModelKind::Group(id) => match &sdl.types[*id].model {
                Some(group) => self.model_to_xml(node, group, value, style, strict && model.min > 0),
                None => Ok(1),
            },
            ModelKind::GroupRef(_) => Ok(1),
        }
    }

    /// The one repeated element of a model, when a list can stand for it.
    fn list_element(&self, model: &Model) -> Option<TypeId> {
        match &model.kind {
            ModelKind::Element(id) => (model.max == -1 || model.max > 1).then_some(*id),
            ModelKind::Sequence(content) | ModelKind::All(content) | ModelKind::Choice(content) => {
                match content.as_slice() {
                    [only] => self.list_element(only),
                    _ => None,
                }
            }
            ModelKind::Group(id) => self.list_element(self.sdl.types[*id].model.as_ref()?),
            _ => None,
        }
    }

    pub(super) fn object_to_xml(&mut self, encoder: &Enc, value: &Value, style: Use, parent: &Node) -> Result<Node> {
        if value.is_null() {
            let node = xml::append_element(parent, b"BOGUS");
            if style == Use::Encoded {
                self.set_nil(&node)?;
                self.set_type_of(&node, encoder)?;
            }
            return Ok(node);
        }
        let holds = matches!(value, Value::Object(_) | Value::Array(_));
        let Some(id) = self.type_of(encoder) else {
            return self.plain_object_to_xml(encoder, value, style, parent);
        };
        let sdl = self.sdl.clone();
        let schema = &sdl.types[id];
        let base = self.base_of(encoder, id);
        let node = match (schema.kind, base) {
            (TypeKind::Restriction, Some(base)) => match self.simple_base(base) {
                Some(simple) => match property(value, b"_") {
                    Some(inner) => self.to_xml(Some(simple), &inner, style, parent)?,
                    None if !holds => self.to_xml(Some(simple), value, style, parent)?,
                    None => xml::append_element(parent, b"BOGUS"),
                },
                None => xml::append_element(parent, b"BOGUS"),
            },
            (TypeKind::Extension, Some(base)) => {
                if base.schema_type.is_some_and(|id| !self.is_simple(id)) {
                    // The class map has already chosen for this object.
                    self.to_xml_as(base, value, style, parent)?.0
                } else {
                    match property(value, b"_") {
                        Some(inner) => self.to_xml(Some(base), &inner, style, parent)?,
                        None if !holds => self.to_xml(Some(base), value, style, parent)?,
                        None => xml::append_element(parent, b"BOGUS"),
                    }
                }
            }
            _ => xml::append_element(parent, b"BOGUS"),
        };
        if self.refer_to_written(value, &node)? {
            return Ok(node);
        }
        if holds {
            let as_list = match (value, &schema.model) {
                (Value::Array(list), Some(model)) if list.is_list() && schema.attributes.is_empty() => {
                    self.list_element(model).map(|element| (list.clone(), element))
                }
                _ => None,
            };
            if let Some((list, element)) = as_list {
                let declared = &sdl.types[element];
                for item in list.values() {
                    let child = if item.is_null() && declared.nillable {
                        self.nil_element(&node, b"BOGUS")?
                    } else {
                        let encoder = declared.encoder.map(|index| sdl.encoders[index].clone());
                        self.to_xml(encoder, &item, style, &node)?
                    };
                    child.set_name(&declared.name);
                    self.qualify(&child, declared, style);
                }
            } else if let Some(model) = &schema.model {
                self.model_to_xml(&node, model, value, style, true)?;
            }
            // Attributes can't refer to others: there is nothing for the
            // reference to hang on.
            let written = std::mem::take(&mut self.written);
            for (_, attribute) in &schema.attributes {
                self.attribute_to_xml(&node, attribute, value)?;
            }
            self.written = written;
        }
        if style == Use::Encoded {
            self.set_type_of(&node, encoder)?;
        }
        Ok(node)
    }

    fn attribute_to_xml(&mut self, node: &Node, attribute: &Attribute, value: &Value) -> Result<()> {
        let Some(name) = &attribute.name else { return Ok(()) };
        let Some(data) = property(value, name) else { return Ok(()) };
        let encoder = attribute.encoder.map(|index| self.sdl.encoders[index].clone());
        let dummy = self.to_xml(encoder, &data, Use::Literal, node)?;
        let text = dummy.first_child().filter(|c| c.kind() != NodeType::Element).map(|c| c.content());
        dummy.unlink();
        let Some(text) = text else { return Ok(()) };
        if let Some(fixed) = &attribute.fixed
            && *fixed != text
        {
            return Err(fail(format!(
                "Encoding: Attribute '{}' has fixed value '{}' (value '{}' is not allowed)",
                String::from_utf8_lossy(name),
                String::from_utf8_lossy(fixed),
                String::from_utf8_lossy(&text)
            )));
        }
        let name = String::from_utf8_lossy(name).into_owned();
        match &attribute.namens {
            // The xml: namespace is a schema of its own; otherwise the form
            // decides.
            Some(namens) if namens == ns::XML || attribute.form == Form::Qualified => {
                self.set_ns_prop(node, namens, &name, &text)?;
            }
            _ => xml::set_attribute(node, &name, &text),
        }
        Ok(())
    }

    fn plain_object_to_xml(&mut self, encoder: &Enc, value: &Value, style: Use, parent: &Node) -> Result<Node> {
        let node = xml::append_element(parent, b"BOGUS");
        if self.refer_to_written(value, &node)? {
            return Ok(node);
        }
        let properties = match value {
            Value::Object(object) => object.props.borrow().pairs(),
            Value::Array(array) => array.pairs(),
            _ => Vec::new(),
        };
        let is_object = matches!(value, Value::Object(_));
        for (key, item) in properties {
            if matches!(item, Value::Uninit) {
                continue;
            }
            let by_type = self.default_encoder(code_of(&item))?;
            let child = self.to_xml(Some(by_type), &item, style, &node)?;
            match key {
                Key::Str(name) if is_object => child.set_name(unmangle(&name).1),
                Key::Str(name) => child.set_name(&name),
                Key::Int(_) => {}
            }
        }
        if style == Use::Encoded {
            self.set_type_of(&node, encoder)?;
        }
        Ok(node)
    }
}

/// An element in no tree with this text, to decode a value of the schema's.
fn dummy_element(at: &Node, text: &[u8]) -> Node {
    let element = at.document().new_element(b"BOGUS");
    xml::append_text(&element, text);
    element
}
