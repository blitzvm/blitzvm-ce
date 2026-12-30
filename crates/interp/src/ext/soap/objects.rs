//! `SoapParam`, `SoapHeader`, `SoapVar`, `SoapFault` and the two functions.
//!
//! A close port of php-src ext/soap/soap.c (BSD-3-Clause, The PHP Group and
//! Contributors; authors Brad Lafountain, Shane Caraveo, Dmitry Stogov; see
//! THIRD_PARTY_NOTICES.md).

use super::ns;
use super::state::SoapState;
use super::types::UNKNOWN;
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Key, Object, Value};

const ACTORS: [i64; 3] = [1, 2, 3];
const SOAP_1_2: i64 = 2;

fn set(object: &Object, name: &str, value: Value) {
    object.props.borrow_mut().set(Key::from(name), value);
}

fn this(args: &Args) -> Object {
    args.this.clone().expect("a method has its object")
}

fn must_not_be_empty(interp: &Interp, args: &Args, index: usize) -> Result<()> {
    if args.str(index).is_empty() {
        return Err(interp.argument_value_error(args, index, "must not be empty"));
    }
    Ok(())
}

pub fn param_construct(interp: &Interp, args: &mut Args) -> Result<Value> {
    must_not_be_empty(interp, args, 1)?;
    let object = this(args);
    set(&object, "param_name", args.get(1));
    set(&object, "param_data", args.get(0));
    Ok(Value::Null)
}

pub fn header_construct(interp: &Interp, args: &mut Args) -> Result<Value> {
    must_not_be_empty(interp, args, 0)?;
    must_not_be_empty(interp, args, 1)?;
    let object = this(args);
    set(&object, "namespace", args.get(0));
    set(&object, "name", args.get(1));
    if args.len() > 2 {
        set(&object, "data", args.get(2));
    }
    set(&object, "mustUnderstand", Value::Bool(args.len() > 3 && args.bool(3)));
    match args.get(4) {
        Value::Null => {}
        Value::String(actor) if actor.len() > 2 => set(&object, "actor", Value::String(actor)),
        Value::String(_) => return Err(interp.argument_value_error(args, 4, "must be longer than 2 characters")),
        Value::Int(actor) if ACTORS.contains(&actor) => set(&object, "actor", Value::Int(actor)),
        _ => {
            return Err(interp.argument_value_error(
                args,
                4,
                "must be one of SOAP_ACTOR_NEXT, SOAP_ACTOR_NONE, or SOAP_ACTOR_UNLIMATERECEIVER",
            ));
        }
    }
    Ok(Value::Null)
}

pub fn var_construct(interp: &Interp, args: &mut Args) -> Result<Value> {
    let object = this(args);
    match args.get(1) {
        Value::Null => set(&object, "enc_type", Value::Int(UNKNOWN)),
        _ => {
            let code = args.int(1);
            if super::defaults::by_code(code).is_none() {
                return Err(interp.argument_value_error(args, 1, "is not a valid encoding"));
            }
            set(&object, "enc_type", Value::Int(code));
        }
    }
    let data = args.get(0);
    if !data.is_null() {
        set(&object, "enc_value", data);
    }
    for (index, name) in [(2, "enc_stype"), (3, "enc_ns"), (4, "enc_name"), (5, "enc_namens")] {
        if let value @ Value::String(_) = args.get(index)
            && !args.str(index).is_empty()
        {
            set(&object, name, value);
        }
    }
    Ok(Value::Null)
}

/// What a fault says.
#[derive(Default)]
pub struct FaultParts<'a> {
    pub code: Option<&'a [u8]>,
    pub code_ns: Option<&'a [u8]>,
    pub message: &'a [u8],
    pub actor: Option<&'a [u8]>,
    pub detail: Option<Value>,
    pub name: Option<&'a [u8]>,
    pub lang: &'a [u8],
}

/// Fills in a `SoapFault`, giving the standard codes the namespace of the
/// version at work.
pub fn set_fault(interp: &Interp, fault: &Object, parts: FaultParts<'_>) -> Result<()> {
    set(fault, "faultstring", Value::str(parts.message));
    interp.set_throwable_property(fault, "message", Value::str(parts.message));
    if let Some(code) = parts.code {
        let version = interp.state::<SoapState>().version.get();
        let (code, code_ns): (&[u8], Option<&[u8]>) = match parts.code_ns {
            Some(code_ns) => (code, Some(code_ns)),
            None if version == SOAP_1_2 => match code {
                b"Client" => (b"Sender", Some(ns::SOAP_1_2_ENVELOPE)),
                b"Server" => (b"Receiver", Some(ns::SOAP_1_2_ENVELOPE)),
                b"VersionMismatch" | b"MustUnderstand" | b"DataEncodingUnknown" => {
                    (code, Some(ns::SOAP_1_2_ENVELOPE))
                }
                _ => (code, None),
            },
            None => match code {
                b"Client" | b"Server" | b"VersionMismatch" | b"MustUnderstand" => (code, Some(ns::SOAP_1_1_ENVELOPE)),
                _ => (code, None),
            },
        };
        set(fault, "faultcode", Value::str(code));
        if let Some(code_ns) = code_ns {
            set(fault, "faultcodens", Value::str(code_ns));
        }
    }
    if let Some(actor) = parts.actor {
        set(fault, "faultactor", Value::str(actor));
    }
    if let Some(detail) = parts.detail {
        set(fault, "detail", detail);
    }
    if let Some(name) = parts.name {
        set(fault, "_name", Value::str(name));
    }
    set(fault, "lang", Value::str(parts.lang));
    Ok(())
}

/// A new `SoapFault` object.
pub fn new_fault(interp: &Interp, parts: FaultParts<'_>) -> Result<Object> {
    let class = interp.require_class(b"SoapFault")?;
    let fault = interp.instantiate(&class)?;
    set_fault(interp, &fault, parts)?;
    Ok(fault)
}

pub fn fault_construct(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (mut code, mut code_ns) = (None, None);
    let given = args.get(0);
    match &given {
        Value::String(text) => code = Some(text.to_vec()),
        Value::Array(pair) if pair.len() == 2 => {
            if let (Some(Value::String(namespace)), Some(Value::String(local))) =
                (pair.get(&Key::Int(0)), pair.get(&Key::Int(1)))
            {
                code_ns = Some(namespace.to_vec());
                code = Some(local.to_vec());
            }
        }
        _ => {}
    }
    if !given.is_null() && code.as_ref().is_none_or(Vec::is_empty) {
        return Err(interp.argument_value_error(args, 0, "is not a valid fault code"));
    }
    let object = this(args);
    let message = args.str(1).to_vec();
    let text = |args: &Args, index| match args.get(index) {
        Value::String(text) => Some(text.to_vec()),
        _ => None,
    };
    let actor = text(args, 2);
    let name = text(args, 4).filter(|name| !name.is_empty());
    let detail = Some(args.get(3)).filter(|detail| !detail.is_null());
    set_fault(
        interp,
        &object,
        FaultParts {
            code: code.as_deref(),
            code_ns: code_ns.as_deref(),
            message: &message,
            actor: actor.as_deref(),
            detail,
            name: name.as_deref(),
            lang: b"en",
        },
    )?;
    set(&object, "headerfault", args.get(5));
    Ok(Value::Null)
}

pub fn fault_to_string(interp: &Interp, args: &mut Args) -> Result<Value> {
    let object = this(args);
    let property = |name: &str| object.props.borrow().get_str(name).unwrap_or_default();
    let code = interp.to_string(&property("faultcode"))?;
    let message = interp.to_string(&property("faultstring"))?;
    let file = interp.to_string(&interp.throwable_property(&object, "file"))?;
    let line = interp.to_string(&interp.throwable_property(&object, "line"))?;
    let trace = interp.call_named_method(&object, "getTraceAsString", Vec::new())?;
    let trace = interp.to_string(&trace)?;
    let mut text = b"SoapFault exception: [".to_vec();
    text.extend_from_slice(&code);
    text.extend_from_slice(b"] ");
    text.extend_from_slice(&message);
    text.extend_from_slice(b" in ");
    text.extend_from_slice(&file);
    text.push(b':');
    text.extend_from_slice(&line);
    text.extend_from_slice(b"\nStack trace:\n");
    text.extend_from_slice(if trace.is_empty() { b"#0 {main}\n" } else { &trace });
    Ok(Value::str(text))
}

fn use_soap_error_handler(interp: &Interp, args: &mut Args) -> Result<Value> {
    let state = interp.state::<SoapState>();
    let enable = args.is_empty() || args.bool(0);
    Ok(Value::Bool(state.handle_errors.replace(enable)))
}

fn is_soap_fault(interp: &Interp, args: &mut Args) -> Result<Value> {
    let found = matches!(args.get(0), Value::Object(object)
        if interp.instance_of_name(object.class_id(), b"SoapFault"));
    Ok(Value::Bool(found))
}

pub fn functions(table: &mut Table) {
    table.add("use_soap_error_handler", use_soap_error_handler);
    table.add("is_soap_fault", is_soap_fault);
}
