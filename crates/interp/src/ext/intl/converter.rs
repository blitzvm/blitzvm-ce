//! `UConverter`.
//!
//! Ported from php-src `ext/intl/converter` (PHP 8.6).
//! Licence: Modified BSD License (BSD-3-Clause); see THIRD_PARTY_NOTICES.md.

use super::error::{failed, reset, reset_object, set_code};
use super::object::Instance;
use super::{add_methods, argument_value};
use crate::builtin::{Args, Builtin, Handler};
use crate::call::{Passed, PassedValue};
use crate::control::Result;
use crate::interp::Interp;
use blitz_intl::converter::{self, Callbacks, Converter, Output};
use blitz_intl::{error_name, Status, ILLEGAL_ARGUMENT_ERROR, ZERO_ERROR};
use blitz_runtime::{Array, Object, Value};
use indexmap::IndexMap;
use std::cell::{Cell, RefCell};
use std::ffi::CString;
use std::rc::Rc;

const CLASS: &str = "UConverter";

const INVALID_STATE_ERROR: Status = 27;
const BUFFER_OVERFLOW_ERROR: Status = 15;
const AMBIGUOUS_ALIAS_WARNING: Status = -122;

/// The inside of a converter. It needs no constructor, which a subclass may
/// leave uncalled.
#[derive(Default)]
struct State {
    source: RefCell<Option<Rc<Converter>>>,
    destination: RefCell<Option<Rc<Converter>>>,
    /// The conversions in progress, during which no encoding changes.
    depth: Cell<u32>,
}

type This = Rc<Instance<State>>;

pub(super) fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    let methods: [(&str, Handler); 20] = [
        ("__construct", construct),
        ("__clone", clone),
        ("convert", convert),
        ("toUCallback", to_u_callback),
        ("fromUCallback", from_u_callback),
        ("getAliases", aliases),
        ("getAvailable", available),
        ("getStandards", standards),
        ("getSourceEncoding", |interp, args| encoding_name(interp, args, |state| &state.source)),
        ("getDestinationEncoding", |interp, args| encoding_name(interp, args, |state| &state.destination)),
        ("getSourceType", |interp, args| encoding_type(interp, args, |state| &state.source)),
        ("getDestinationType", |interp, args| encoding_type(interp, args, |state| &state.destination)),
        ("setSourceEncoding", |interp, args| set_encoding_method(interp, args, |state| &state.source)),
        ("setDestinationEncoding", |interp, args| set_encoding_method(interp, args, |state| &state.destination)),
        ("getSubstChars", substitute),
        ("setSubstChars", set_substitute),
        ("getErrorCode", error_code),
        ("getErrorMessage", error_message),
        ("reasonText", reason_text),
        ("transcode", transcode),
    ];
    add_methods(table, CLASS, &methods);
}

fn instance(interp: &Interp, object: Option<&Object>) -> Result<This> {
    let Some(object) = object else {
        return Err(interp.error("Object not initialized"));
    };
    if let Some(instance) = object.internal::<Instance<State>>() {
        return Ok(instance);
    }
    let made = Rc::new(Instance { error: Default::default(), value: State::default() });
    object.set_internal(made.clone());
    Ok(made)
}

/// The object of a method, its errors forgotten.
fn this(interp: &Interp, args: &Args) -> Result<This> {
    let this = instance(interp, args.this.as_ref())?;
    reset_object(interp, &this.error);
    Ok(this)
}

fn fail(interp: &Interp, args: &Args, this: Option<&This>, status: Status, message: &str) -> Result<()> {
    set_code(interp, status);
    failed(interp, args, this.map(|this| &this.error), status, message).map(drop)
}

/// The words for a failure of ICU's.
fn icu_failure(interp: &Interp, args: &Args, this: Option<&This>, status: Status) -> Result<()> {
    let message = format!("returned error {status}: {}", error_name(status));
    fail(interp, args, this, status, &message)
}

/// The text up to its first NUL, as C reads it.
fn terminated(text: &[u8]) -> CString {
    let end = text.iter().position(|&byte| byte == 0).unwrap_or(text.len());
    CString::new(&text[..end]).unwrap_or_default()
}

/// Opens a converter for an object, or with `None` for `transcode`. A failure
/// is told and gives `None`.
fn open(interp: &Interp, args: &Args, this: Option<&This>, name: &[u8]) -> Result<Option<Converter>> {
    if this.is_some_and(|this| this.value.depth.get() > 0) {
        let message = "Cannot change encoding while conversion is in progress";
        fail(interp, args, this, INVALID_STATE_ERROR, message)?;
        return Ok(None);
    }
    let (opened, status) = Converter::open(&terminated(name));
    if status == AMBIGUOUS_ALIAS_WARNING {
        let actual = opened.as_ref().and_then(|converter| converter.name().ok());
        let actual = actual.map_or("(unknown)".into(), |name| String::from_utf8_lossy(&name).into_owned());
        fail(interp, args, None, status, &format!("Ambiguous encoding specified, using {actual}"))?;
    } else if status > ZERO_ERROR {
        match this {
            Some(_) => icu_failure(interp, args, this, status)?,
            None => {
                let message = format!("Error setting encoding: {status} - {}", error_name(status));
                fail(interp, args, None, status, &message)?;
            }
        }
    }
    Ok(opened)
}

fn construct(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    let this = instance(interp, args.this.as_ref())?;
    if this.value.depth.get() > 0 {
        let message = "Cannot reinitialize converter while conversion is in progress";
        fail(interp, args, Some(&this), INVALID_STATE_ERROR, message)?;
        return Ok(Value::Null);
    }
    let named = |index| args.non_null(index).map_or_else(|| b"utf-8".to_vec(), |_| args.str(index).to_vec());
    let (destination, source) = (named(0), named(1));
    for (slot, name) in [(&this.value.source, source), (&this.value.destination, destination)] {
        match open(interp, args, Some(&this), &name)? {
            Some(converter) => *slot.borrow_mut() = Some(Rc::new(converter)),
            // A constructor always throws.
            None => {
                let message = this.error.borrow().full_message();
                let end = message.iter().rposition(|&byte| byte == b':').unwrap_or(message.len());
                let message = String::from_utf8_lossy(&message[..end]).into_owned();
                return Err(interp.throw_new("IntlException", message));
            }
        }
    }
    Ok(Value::Null)
}

fn clone(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(object) = args.this.clone() else {
        return Ok(Value::Null);
    };
    let Some(original) = object.internal::<Instance<State>>() else {
        return Ok(Value::Null);
    };
    let copy = |slot: &RefCell<Option<Rc<Converter>>>| {
        let Some(converter) = slot.borrow().clone() else {
            return Ok(None);
        };
        converter.duplicate().map(Rc::new).map(Some).ok_or_else(|| interp.error("Failed to clone UConverter"))
    };
    let value = State {
        source: RefCell::new(copy(&original.value.source)?),
        destination: RefCell::new(copy(&original.value.destination)?),
        depth: Cell::new(0),
    };
    object.set_internal(Rc::new(Instance { error: Default::default(), value }));
    Ok(Value::Null)
}

type Slot = fn(&State) -> &RefCell<Option<Rc<Converter>>>;

fn set_encoding_method(interp: &Interp, args: &mut Args, slot: Slot) -> Result<Value> {
    let this = this(interp, args)?;
    let Some(converter) = open(interp, args, Some(&this), &args.str(0))? else {
        return Ok(Value::Bool(false));
    };
    slot(&this.value).replace(Some(Rc::new(converter)));
    Ok(Value::Bool(true))
}

fn encoding_name(interp: &Interp, args: &mut Args, slot: Slot) -> Result<Value> {
    let this = this(interp, args)?;
    let Some(converter) = slot(&this.value).borrow().clone() else {
        return Ok(Value::Null);
    };
    match converter.name() {
        Ok(name) => Ok(Value::str(name)),
        Err(status) => {
            icu_failure(interp, args, Some(&this), status)?;
            Ok(Value::Bool(false))
        }
    }
}

fn encoding_type(interp: &Interp, args: &mut Args, slot: Slot) -> Result<Value> {
    let this = this(interp, args)?;
    let converter = slot(&this.value).borrow().clone();
    Ok(converter.map_or(Value::Null, |converter| Value::Int(converter.kind().into())))
}

fn substitute(interp: &Interp, args: &mut Args) -> Result<Value> {
    let this = this(interp, args)?;
    let Some(converter) = this.value.source.borrow().clone() else {
        return Ok(Value::Null);
    };
    match converter.substitute() {
        Ok(chars) => Ok(Value::str(chars)),
        Err(status) => {
            icu_failure(interp, args, Some(&this), status)?;
            Ok(Value::Bool(false))
        }
    }
}

fn set_substitute(interp: &Interp, args: &mut Args) -> Result<Value> {
    let this = this(interp, args)?;
    let chars = args.str(0);
    let mut done = true;
    for (slot, side) in [(&this.value.source, "Source"), (&this.value.destination, "Destination")] {
        let converter = slot.borrow().clone();
        match converter {
            Some(converter) => {
                if let Err(status) = converter.set_substitute(&chars) {
                    icu_failure(interp, args, Some(&this), status)?;
                    done = false;
                }
            }
            None => {
                let message = format!("{side} Converter has not been initialized yet");
                fail(interp, args, Some(&this), INVALID_STATE_ERROR, &message)?;
                done = false;
            }
        }
    }
    Ok(Value::Bool(done))
}

/// What the class does about input that cannot be converted: it gives the
/// substitution characters of the source.
fn default_callback(interp: &Interp, args: &mut Args) -> Result<Value> {
    if !(0..=2).contains(&args.int(0)) {
        return Ok(Value::Null);
    }
    let this = instance(interp, args.this.as_ref())?;
    let converter = this.value.source.borrow().clone();
    let (chars, status) = match converter {
        None => {
            let message = "Source Converter has not been initialized yet";
            fail(interp, args, Some(&this), INVALID_STATE_ERROR, message)?;
            (vec![0x1A], INVALID_STATE_ERROR)
        }
        Some(converter) => match converter.substitute() {
            Ok(chars) => (chars, ZERO_ERROR),
            Err(status) => {
                icu_failure(interp, args, Some(&this), status)?;
                (vec![0x1A], status)
            }
        },
    };
    let old = args.cell(3).replace(Value::Int(status.into()));
    drop(old);
    Ok(Value::str(chars))
}

fn to_u_callback(interp: &Interp, args: &mut Args) -> Result<Value> {
    default_callback(interp, args)
}

fn from_u_callback(interp: &Interp, args: &mut Args) -> Result<Value> {
    default_callback(interp, args)
}

/// The callbacks of a subclass, run as methods of its object.
struct Methods<'a> {
    interp: &'a Interp,
    args: &'a Args,
    this: &'a This,
    object: Object,
    /// The first exception, after which nothing more is called.
    outcome: Result<()>,
}

impl Methods<'_> {
    /// Calls a method with a last argument by reference, which holds the
    /// status. `None` once something has been thrown.
    fn call(&mut self, name: &[u8], values: [Value; 3], status: &mut Status) -> Option<Value> {
        if self.outcome.is_err() {
            return None;
        }
        let class = self.interp.class_of(&self.object);
        let method = class.method(name).cloned()?;
        let cell = Value::Int((*status).into()).cell();
        let mut passed: Vec<Passed> = values.into_iter().map(Passed::value).collect();
        passed.push(Passed { name: None, value: PassedValue::Ref(cell.clone()) });
        let result = self.interp.call_method(&method, Some(self.object.clone()), class.id, passed);
        if let Value::Int(told) = *cell.borrow() {
            *status = told as Status;
        }
        match result {
            Ok((value, _)) => Some(value),
            Err(thrown) => {
                self.outcome = Err(thrown);
                None
            }
        }
    }

    fn refuse(&mut self, status: Status, message: &str) {
        if let Err(thrown) = fail(self.interp, self.args, Some(self.this), status, message) {
            self.outcome = Err(thrown);
        }
    }

    fn room<T: Copy>(&mut self, out: &Output<T>, needed: usize) -> bool {
        let fits = needed <= out.room();
        if !fits {
            let message = format!("Buffer overrun {needed} bytes needed, {} available", out.room());
            self.refuse(BUFFER_OVERFLOW_ERROR, &message);
        }
        fits
    }

    /// Appends what `toUCallback` returned.
    fn append_units(&mut self, value: &Value, out: &mut Output<u16>) {
        match value {
            Value::Null => {}
            &Value::Int(code) => match u32::try_from(code).ok().filter(|&code| code <= 0x10FFFF) {
                None => self.refuse(ILLEGAL_ARGUMENT_ERROR, &format!("Invalid codepoint U+{code:04x}")),
                Some(code) => {
                    let mut pair = [0; 2];
                    let units = match char::from_u32(code) {
                        Some(character) => &*character.encode_utf16(&mut pair),
                        None => {
                            pair[0] = code as u16;
                            &pair[..1]
                        }
                    };
                    if self.room(out, units.len()) {
                        out.push(units);
                    }
                }
            },
            // Each character becomes one unit; a broken one becomes U+FFFF.
            Value::String(text) => {
                for chunk in text.utf8_chunks() {
                    let broken = (!chunk.invalid().is_empty()).then_some(0xFFFF);
                    for unit in chunk.valid().chars().map(|c| u32::from(c) as u16).chain(broken) {
                        if !self.room(out, 1) {
                            return;
                        }
                        out.push(&[unit]);
                    }
                }
            }
            Value::Array(items) => {
                for (_, item) in items.iter() {
                    self.append_units(&item.get(), out);
                }
            }
            _ => self.refuse(ILLEGAL_ARGUMENT_ERROR, "toUCallback() specified illegal type for substitution character"),
        }
    }

    /// Appends what `fromUCallback` returned.
    fn append_bytes(&mut self, value: &Value, out: &mut Output<u8>) {
        match value {
            Value::Null => {}
            &Value::Int(byte) => {
                if self.room(out, 1) {
                    out.push(&[byte as u8]);
                }
            }
            Value::String(bytes) => {
                if self.room(out, bytes.len()) {
                    out.push(bytes);
                }
            }
            Value::Array(items) => {
                for (_, item) in items.iter() {
                    self.append_bytes(&item.get(), out);
                }
            }
            _ => {
                let message = "fromUCallback() specified illegal type for substitution character";
                self.refuse(ILLEGAL_ARGUMENT_ERROR, message);
            }
        }
    }
}

impl Callbacks for Methods<'_> {
    fn to_unicode(&mut self, reason: i32, source: &[u8], units: &[u8], mut out: Output<u16>, status: &mut Status) {
        let values = [Value::Int(reason.into()), Value::str(source.to_vec()), Value::str(units.to_vec())];
        if let Some(value) = self.call(b"toucallback", values, status) {
            self.append_units(&value, &mut out);
        }
    }

    fn from_unicode(&mut self, reason: i32, units: &[u16], code: i32, mut out: Output<u8>, status: &mut Status) {
        let points = char::decode_utf16(units.iter().copied()).map(|decoded| match decoded {
            Ok(character) => u32::from(character),
            Err(lone) => lone.unpaired_surrogate().into(),
        });
        let points = Array::from_values(points.map(|point| Value::Int(point.into())));
        let values = [Value::Int(reason.into()), Value::array(points), Value::Int(code.into())];
        if let Some(value) = self.call(b"fromucallback", values, status) {
            self.append_bytes(&value, &mut out);
        }
    }
}

fn convert(interp: &Interp, args: &mut Args) -> Result<Value> {
    let this = this(interp, args)?;
    let (text, reverse) = (args.str(0), args.len() > 1 && args.bool(1));
    let (source, destination) = (this.value.source.borrow().clone(), this.value.destination.borrow().clone());
    let (Some(mut source), Some(mut destination)) = (source, destination) else {
        fail(interp, args, Some(&this), INVALID_STATE_ERROR, "Internal converters not initialized")?;
        return Ok(Value::Bool(false));
    };
    if reverse {
        std::mem::swap(&mut source, &mut destination);
    }
    let Some(object) = args.this.clone() else {
        return Ok(Value::Bool(false));
    };
    this.value.depth.set(this.value.depth.get() + 1);
    // The class's own callbacks do what ICU does by itself.
    let own = interp.class_of(&object).name.as_slice() == CLASS.as_bytes();
    let (converted, outcome) = if own {
        (converter::convert(&destination, &source, &text), Ok(()))
    } else {
        let mut callbacks = Methods { interp, args, this: &this, object, outcome: Ok(()) };
        let converted = converter::with_callbacks(&source, &destination, &mut callbacks, || {
            converter::convert(&destination, &source, &text)
        });
        (converted, callbacks.outcome)
    };
    this.value.depth.set(this.value.depth.get() - 1);
    outcome?;
    match converted {
        Ok(bytes) => Ok(Value::str(bytes)),
        Err(status) => {
            icu_failure(interp, args, Some(&this), status)?;
            Ok(Value::Bool(false))
        }
    }
}

fn transcode(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    let text = args.str(0);
    let (to, from) = (args.str(1), args.str(2));
    let Some(source) = open(interp, args, None, &from)? else {
        return Ok(Value::Bool(false));
    };
    let Some(destination) = open(interp, args, None, &to)? else {
        return Ok(Value::Bool(false));
    };
    if let Some(Value::Array(options)) = args.non_null(3) {
        for (converter, option) in [(&source, "from_subst"), (&destination, "to_subst")] {
            if let Some(Value::String(chars)) = options.get_str(option)
                && let Err(status) = converter.set_substitute(&chars)
            {
                icu_failure(interp, args, None, status)?;
                return Ok(Value::Bool(false));
            }
        }
    }
    match converter::convert(&destination, &source, &text) {
        Ok(bytes) => Ok(Value::str(bytes)),
        Err(status) => {
            icu_failure(interp, args, None, status)?;
            Ok(Value::Bool(false))
        }
    }
}

/// The object asked about its error, which stays.
fn asked(interp: &Interp, args: &Args) -> Result<This> {
    instance(interp, args.this.as_ref())
}

fn error_code(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Int(asked(interp, args)?.error.borrow().code.into()))
}

fn error_message(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::str(asked(interp, args)?.error.borrow().full_message()))
}

fn reason_text(interp: &Interp, args: &mut Args) -> Result<Value> {
    const REASONS: [&str; 6] = ["UNASSIGNED", "ILLEGAL", "IRREGULAR", "RESET", "CLOSE", "CLONE"];
    reset(interp);
    let reason = usize::try_from(args.int(0)).ok().and_then(|reason| REASONS.get(reason));
    match reason {
        Some(reason) => Ok(Value::str(format!("REASON_{reason}").into_bytes())),
        None => Err(argument_value(interp, args, 0, "must be a UConverter::REASON_* constant")),
    }
}

fn words(words: Vec<Vec<u8>>) -> Value {
    Value::array(Array::from_values(words.into_iter().map(Value::str)))
}

fn available(interp: &Interp, _: &mut Args) -> Result<Value> {
    reset(interp);
    Ok(words(converter::available()))
}

fn aliases(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    match converter::aliases(&terminated(&args.str(0))) {
        Ok(aliases) => Ok(words(aliases)),
        Err(status) => {
            icu_failure(interp, args, None, status)?;
            Ok(Value::Bool(false))
        }
    }
}

fn standards(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    match converter::standards() {
        Ok(standards) => Ok(words(standards)),
        Err(status) => {
            icu_failure(interp, args, None, status)?;
            Ok(Value::Null)
        }
    }
}
