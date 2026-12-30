//! The methods of the engines and of the `Randomizer`.
//!
//! Ported from php-src `ext/random/random.c, randomizer.c and engine_*.c` (PHP 8.6).
//! Authors: Go Kudo, Tim Düsterhus, Sammy Kaye Powers.
//! Licence: Modified BSD License (BSD-3-Clause), see THIRD_PARTY_NOTICES.md.

use super::engine::{broken, system_bytes, Engine, ATTEMPTS};
use super::functions::scaled_range;
use super::gamma::{self, Bounds};
use super::mt19937::STATE_WORDS;
use super::sampling;
use crate::builtin::{declared, Args, Builtin, Handler};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::array::Slot;
use blitz_runtime::{Array, Key, Object, Value};
use indexmap::IndexMap;
use std::rc::Rc;

const MT19937: &str = "Random\\Engine\\Mt19937";
const PCG: &str = "Random\\Engine\\PcgOneseq128XslRr64";
const XOSHIRO: &str = "Random\\Engine\\Xoshiro256StarStar";

pub fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    let mut add = |class: &str, method: &str, handler: Handler| {
        let name = format!("{class}::{method}");
        table.insert(name.clone(), Rc::new(declared(&name, handler)));
    };
    add(MT19937, "__construct", construct_mt19937);
    add(PCG, "__construct", construct_pcg);
    add(PCG, "jump", jump_pcg);
    add(XOSHIRO, "__construct", construct_xoshiro);
    add(XOSHIRO, "jump", jump_short);
    add(XOSHIRO, "jumpLong", jump_long);
    for class in [MT19937, PCG, XOSHIRO] {
        add(class, "generate", generate);
        add(class, "__serialize", serialize);
        add(class, "__unserialize", unserialize);
        add(class, "__debugInfo", debug_info);
    }
    add("Random\\Engine\\Secure", "generate", generate);
    let randomizer: [(&str, Handler); 9] = [
        ("nextInt", next_int),
        ("nextFloat", next_float),
        ("getFloat", get_float),
        ("getInt", get_int),
        ("getBytes", get_bytes),
        ("getBytesFromString", get_bytes_from_string),
        ("shuffleArray", shuffle_array),
        ("shuffleBytes", shuffle_bytes),
        ("pickArrayKeys", pick_array_keys),
    ];
    for (method, handler) in randomizer {
        add("Random\\Randomizer", method, handler);
    }
}

fn this(interp: &Interp, args: &Args) -> Result<Object> {
    args.this.clone().ok_or_else(|| interp.error("Using $this when not in object context"))
}

/// The state of a built-in engine. One that was never constructed starts
/// from zeros, as PHP's does.
fn state_of(object: &Object) -> Option<Rc<Engine>> {
    if let Some(engine) = object.internal::<Engine>() {
        return Some(engine);
    }
    let engine = Rc::new(match &object.class_name()[..] {
        b"Random\\Engine\\Mt19937" => {
            let engine = Engine::mt19937(0, false);
            if let Engine::Mt19937(mt) = &engine {
                let mut mt = mt.borrow_mut();
                mt.state = [0; STATE_WORDS];
                mt.count = 0;
            }
            engine
        }
        b"Random\\Engine\\PcgOneseq128XslRr64" => Engine::Pcg(Default::default()),
        b"Random\\Engine\\Xoshiro256StarStar" => Engine::Xoshiro(Default::default()),
        b"Random\\Engine\\Secure" => Engine::Secure,
        _ => return None,
    });
    object.set_internal(engine.clone());
    Some(engine)
}

fn this_engine(interp: &Interp, args: &Args) -> Result<Rc<Engine>> {
    let object = this(interp, args)?;
    state_of(&object).ok_or_else(|| interp.error("Not a random engine"))
}

/// A clone of an engine goes its own way.
pub fn clone_state(original: &Object, copy: &Object) {
    if let Some(engine) = original.internal::<Engine>() {
        copy.set_internal(Rc::new(engine.duplicate()));
    }
}

fn set_engine(interp: &Interp, args: &Args, engine: Engine) -> Result<Value> {
    this(interp, args)?.set_internal(Rc::new(engine));
    Ok(Value::Null)
}

fn construct_mt19937(interp: &Interp, args: &mut Args) -> Result<Value> {
    let legacy = match args.int_or(1, 0) {
        0 => false,
        1 => {
            interp.deprecated("The MT_RAND_PHP variant of Mt19937 is deprecated")?;
            true
        }
        _ => {
            return Err(interp.value_error(format!(
                "{}(): Argument #2 ($mode) must be either MT_RAND_MT19937 or MT_RAND_PHP",
                args.function.name
            )));
        }
    };
    let seed = match args.non_null(0) {
        Some(seed) => blitz_runtime::convert::to_int(&seed) as u32,
        None => super::engine::system_word(interp)? as u32,
    };
    set_engine(interp, args, Engine::mt19937(seed, legacy))
}

/// The seed of a wider engine: `None` for one from the system, else the words
/// of a number or of a string of exactly `N` 64 bit words.
fn seed_words<const N: usize>(interp: &Interp, args: &Args, length: &str) -> Result<Option<std::result::Result<[u64; N], u64>>> {
    Ok(match args.non_null(0) {
        None => None,
        Some(Value::String(text)) => {
            if text.len() != N * 8 {
                return Err(interp.value_error(format!("{}(): Argument #1 ($seed) must be a {length} string", args.function.name)));
            }
            Some(Ok(std::array::from_fn(|i| {
                let mut word = [0; 8];
                word.copy_from_slice(&text[i * 8..i * 8 + 8]);
                u64::from_le_bytes(word)
            })))
        }
        Some(number) => Some(Err(blitz_runtime::convert::to_int(&number) as u64)),
    })
}

fn system_words<const N: usize>(interp: &Interp) -> Result<[u64; N]> {
    let bytes = system_bytes(interp, N * 8)?;
    Ok(std::array::from_fn(|i| {
        let mut word = [0; 8];
        word.copy_from_slice(&bytes[i * 8..i * 8 + 8]);
        u64::from_le_bytes(word)
    }))
}

fn construct_pcg(interp: &Interp, args: &mut Args) -> Result<Value> {
    let seed = match seed_words::<2>(interp, args, "16 byte (128 bit)")? {
        // The first word of a string is the high half.
        Some(Ok([high, low])) => (u128::from(high) << 64) | u128::from(low),
        Some(Err(number)) => u128::from(number),
        None => {
            let [high, low] = system_words(interp)?;
            (u128::from(high) << 64) | u128::from(low)
        }
    };
    set_engine(interp, args, Engine::pcg(seed))
}

fn construct_xoshiro(interp: &Interp, args: &mut Args) -> Result<Value> {
    let words = match seed_words::<4>(interp, args, "32 byte (256 bit)")? {
        Some(Ok(words)) if words == [0; 4] => {
            return Err(interp.value_error(format!(
                "{}(): Argument #1 ($seed) must not consist entirely of NUL bytes",
                args.function.name
            )));
        }
        Some(Ok(words)) => words,
        Some(Err(number)) => Engine::xoshiro_words(number),
        None => system_words(interp)?,
    };
    set_engine(interp, args, Engine::Xoshiro(words.into()))
}

fn jump_pcg(interp: &Interp, args: &mut Args) -> Result<Value> {
    let advance = args.int(0);
    if advance < 0 {
        return Err(interp.value_error(format!(
            "{}(): Argument #1 ($advance) must be greater than or equal to 0",
            args.function.name
        )));
    }
    this_engine(interp, args)?.advance(advance as u64);
    Ok(Value::Null)
}

fn jump_short(interp: &Interp, args: &mut Args) -> Result<Value> {
    this_engine(interp, args)?.jump(false);
    Ok(Value::Null)
}

fn jump_long(interp: &Interp, args: &mut Args) -> Result<Value> {
    this_engine(interp, args)?.jump(true);
    Ok(Value::Null)
}

fn generate(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (value, size) = this_engine(interp, args)?.generate(interp)?;
    Ok(Value::str(value.to_le_bytes()[..size].to_vec()))
}

fn hex(bytes: &[u8]) -> Value {
    let text: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    Value::str(text.into_bytes())
}

fn from_hex<const N: usize>(value: &Value) -> Option<[u8; N]> {
    let Value::String(text) = value else { return None };
    if text.len() != N * 2 || !text.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    let mut bytes = [0; N];
    for (byte, pair) in bytes.iter_mut().zip(text.chunks(2)) {
        *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(bytes)
}

/// The state as the list that `__serialize` and `__debugInfo` show.
fn states(engine: &Engine) -> Array {
    let list: Vec<Value> = match engine {
        Engine::Mt19937(mt) => {
            let mt = mt.borrow();
            let words = mt.state.iter().map(|word| hex(&word.to_le_bytes()));
            words.chain([Value::Int(mt.count as i64), Value::Int(i64::from(mt.legacy))]).collect()
        }
        Engine::Pcg(state) => {
            let state = state.get();
            vec![hex(&((state >> 64) as u64).to_le_bytes()), hex(&(state as u64).to_le_bytes())]
        }
        Engine::Xoshiro(state) => state.get().iter().map(|word| hex(&word.to_le_bytes())).collect(),
        Engine::Secure | Engine::User(_) => Vec::new(),
    };
    Array::from_values(list)
}

/// Reads what `states` wrote; false when it is not that.
fn restore(engine: &Engine, list: &Array) -> bool {
    let at = |i: usize| list.get(&Key::Int(i as i64));
    let word = |i: usize| at(i).and_then(|v| from_hex::<8>(&v)).map(u64::from_le_bytes);
    match engine {
        Engine::Mt19937(mt) => {
            if list.len() != STATE_WORDS + 2 {
                return false;
            }
            let mut mt = mt.borrow_mut();
            for i in 0..STATE_WORDS {
                let Some(bytes) = at(i).and_then(|v| from_hex::<4>(&v)) else { return false };
                mt.state[i] = u32::from_le_bytes(bytes);
            }
            match (at(STATE_WORDS), at(STATE_WORDS + 1)) {
                (Some(Value::Int(count)), Some(Value::Int(mode @ (0 | 1)))) if (0..=STATE_WORDS as i64).contains(&count) => {
                    mt.count = count as usize;
                    mt.legacy = mode == 1;
                    true
                }
                _ => false,
            }
        }
        Engine::Pcg(state) => match (list.len(), word(0), word(1)) {
            (2, Some(high), Some(low)) => {
                state.set((u128::from(high) << 64) | u128::from(low));
                true
            }
            _ => false,
        },
        Engine::Xoshiro(state) => {
            let words = [word(0), word(1), word(2), word(3)];
            match words {
                [Some(a), Some(b), Some(c), Some(d)] if list.len() == 4 && [a, b, c, d] != [0; 4] => {
                    state.set([a, b, c, d]);
                    true
                }
                _ => false,
            }
        }
        Engine::Secure | Engine::User(_) => false,
    }
}

fn serialize(interp: &Interp, args: &mut Args) -> Result<Value> {
    let engine = this_engine(interp, args)?;
    let properties = this(interp, args)?.props.borrow().clone();
    Ok(Value::array(Array::from_values([Value::array(properties), Value::array(states(&engine))])))
}

fn unserialize(interp: &Interp, args: &mut Args) -> Result<Value> {
    let object = this(interp, args)?;
    let engine = this_engine(interp, args)?;
    let data = args.array(0);
    let invalid = || {
        let class = String::from_utf8_lossy(&object.class_name()).into_owned();
        interp.throw_new("Exception", format!("Invalid serialization data for {class} object"))
    };
    let (Some(Value::Array(properties)), Some(Value::Array(list))) = (data.get(&Key::Int(0)), data.get(&Key::Int(1))) else {
        return Err(invalid());
    };
    // The classes have no properties of their own and take no others.
    if data.len() != 2 || !properties.is_empty() || !restore(&engine, &list) {
        return Err(invalid());
    }
    Ok(Value::Null)
}

fn debug_info(interp: &Interp, args: &mut Args) -> Result<Value> {
    let engine = this_engine(interp, args)?;
    let mut shown = this(interp, args)?.props.borrow().clone();
    shown.set_slot(Key::from_bytes(b"__states"), Slot::Value(Value::array(states(&engine))));
    Ok(Value::array(shown))
}

/// The engine of the `Randomizer` the call is for.
fn source(interp: &Interp, args: &Args) -> Result<Rc<Engine>> {
    let Some(Value::Object(engine)) = this(interp, args)?.props.borrow().get_str("engine") else {
        return Err(interp.error("Typed property Random\\Randomizer::$engine must not be accessed before initialization"));
    };
    Ok(state_of(&engine).unwrap_or_else(|| Rc::new(Engine::User(engine))))
}

fn next_int(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (value, _) = source(interp, args)?.generate(interp)?;
    Ok(Value::Int((value >> 1) as i64))
}

fn next_float(interp: &Interp, args: &mut Args) -> Result<Value> {
    let value = source(interp, args)?.draw(interp, 8)?;
    // The upper 53 bits: the lower ones of some engines are weaker.
    Ok(Value::Float((value >> 11) as f64 * (1.0 / (1u64 << 53) as f64)))
}

fn get_float(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (min, max) = (args.float(0), args.float(1));
    for (position, (value, name)) in [(min, "min"), (max, "max")].into_iter().enumerate() {
        if !value.is_finite() {
            return Err(interp.value_error(format!(
                "{}(): Argument #{} (${name}) must be finite",
                args.function.name,
                position + 1
            )));
        }
    }
    let case = match args.non_null(2) {
        Some(Value::Object(case)) => case.props.borrow().get_str("name"),
        _ => None,
    };
    let bounds = match case {
        Some(Value::String(name)) => match &name[..] {
            b"ClosedClosed" => Bounds::ClosedClosed,
            b"OpenClosed" => Bounds::OpenClosed,
            b"OpenOpen" => Bounds::OpenOpen,
            _ => Bounds::ClosedOpen,
        },
        _ => Bounds::ClosedOpen,
    };
    let bad = if bounds == Bounds::ClosedClosed { max < min } else { max <= min };
    if bad {
        let than = if bounds == Bounds::ClosedClosed { "greater than or equal to" } else { "greater than" };
        return Err(interp.value_error(format!(
            "{}(): Argument #2 ($max) must be {than} argument #1 ($min)",
            args.function.name
        )));
    }
    let value = gamma::draw(interp, &*source(interp, args)?, min, max, bounds)?;
    if value.is_nan() {
        return Err(interp.value_error(
            "The given interval is empty, there are no floats between argument #1 ($min) and argument #2 ($max)",
        ));
    }
    Ok(Value::Float(value))
}

fn get_int(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (min, max) = (args.int(0), args.int(1));
    if max < min {
        return Err(interp.value_error(format!(
            "{}(): Argument #2 ($max) must be greater than or equal to argument #1 ($min)",
            args.function.name
        )));
    }
    let engine = source(interp, args)?;
    Ok(Value::Int(scaled_range(interp, &engine, min, max)?))
}

fn positive_length(interp: &Interp, args: &Args, index: usize) -> Result<usize> {
    let length = args.int(index);
    if length < 1 {
        return Err(interp.value_error(format!(
            "{}(): Argument #{} ($length) must be greater than 0",
            args.function.name,
            index + 1
        )));
    }
    interp.check_allocation(length as usize)?;
    Ok(length as usize)
}

fn get_bytes(interp: &Interp, args: &mut Args) -> Result<Value> {
    let length = positive_length(interp, args, 0)?;
    let engine = source(interp, args)?;
    let mut bytes = Vec::with_capacity(length);
    while bytes.len() < length {
        let (value, size) = engine.generate(interp)?;
        bytes.extend_from_slice(&value.to_le_bytes()[..size.min(length - bytes.len())]);
    }
    Ok(Value::str(bytes))
}

fn get_bytes_from_string(interp: &Interp, args: &mut Args) -> Result<Value> {
    let from = args.str(0).to_vec();
    if from.is_empty() {
        return Err(interp.value_error(format!("{}(): Argument #1 ($string) must not be empty", args.function.name)));
    }
    let length = positive_length(interp, args, 1)?;
    let engine = source(interp, args)?;
    let highest = from.len() as u64 - 1;
    let mut bytes = Vec::with_capacity(length);
    if highest > 0xff {
        while bytes.len() < length {
            bytes.push(from[engine.range(interp, 0, highest as i64)? as usize]);
        }
    } else {
        // Each byte of an output is one position, cut to the bits needed.
        let mask = highest.next_power_of_two();
        let mask = if mask == highest { mask * 2 - 1 } else { mask - 1 };
        let mut failures = 0;
        while bytes.len() < length {
            let (value, size) = engine.generate(interp)?;
            for &byte in &value.to_le_bytes()[..size] {
                let position = u64::from(byte) & mask;
                if position > highest {
                    failures += 1;
                    if failures > ATTEMPTS {
                        return Err(broken(interp));
                    }
                    continue;
                }
                bytes.push(from[position as usize]);
                failures = 0;
                if bytes.len() >= length {
                    break;
                }
            }
        }
    }
    Ok(Value::str(bytes))
}

fn shuffle_array(interp: &Interp, args: &mut Args) -> Result<Value> {
    let array = args.array(0);
    let mut values: Vec<Slot> = array
        .iter()
        .map(|(_, slot)| match slot {
            Slot::Value(value) => Slot::Value(value.clone()),
            Slot::Ref(cell) => Slot::Ref(cell.clone()),
        })
        .collect();
    sampling::shuffle(interp, &*source(interp, args)?, &mut values)?;
    let mut shuffled = Array::new();
    for slot in values {
        shuffled.push_slot(slot);
    }
    Ok(Value::array(shuffled))
}

fn shuffle_bytes(interp: &Interp, args: &mut Args) -> Result<Value> {
    let mut bytes = args.str(0).to_vec();
    sampling::shuffle(interp, &*source(interp, args)?, &mut bytes)?;
    Ok(Value::str(bytes))
}

fn pick_array_keys(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (array, wanted) = (args.array(0), args.int(1));
    let engine = source(interp, args)?;
    let picked = sampling::pick_keys(interp, &engine, &array, wanted, &args.function.name)?;
    Ok(match picked {
        Value::Array(_) => picked,
        key => Value::array(Array::from_values([key])),
    })
}
