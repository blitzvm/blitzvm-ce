//! `sprintf`, `printf`, `fprintf` and the `v` forms.
//!
//! A specification is `%[argnum$][flags][width][.precision]type`. The rules
//! follow ext/standard/formatted_print.c of php-src (Copyright
//! The PHP Group and Contributors, Stig Sæther Bakken), Modified BSD License (BSD-3-Clause).

mod float_text;

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{convert, Value};
use blitz_syntax::ast::CastKind;

pub fn register(table: &mut Table) {
    table.add("sprintf", sprintf);
    table.add("printf", printf);
    table.add("vsprintf", vsprintf);
    table.add("vprintf", vprintf);
    table.add("fprintf", fprintf);
    table.add("vfprintf", vfprintf);
}

/// Where the values came from, which decides how "too few" is reported.
enum Source {
    /// Variadic arguments, after this many other ones.
    Arguments(usize),
    /// An array, for the `v` functions.
    Array,
}

fn sprintf(interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = format(interp, &args.str(0), &args.rest(1), Source::Arguments(1))?;
    Ok(Value::str(text))
}

fn printf(interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = format(interp, &args.str(0), &args.rest(1), Source::Arguments(1))?;
    print(interp, text)
}

fn vsprintf(interp: &Interp, args: &mut Args) -> Result<Value> {
    let values: Vec<Value> = args.array(1).values().collect();
    Ok(Value::str(format(interp, &args.str(0), &values, Source::Array)?))
}

fn vprintf(interp: &Interp, args: &mut Args) -> Result<Value> {
    let values: Vec<Value> = args.array(1).values().collect();
    let text = format(interp, &args.str(0), &values, Source::Array)?;
    print(interp, text)
}

/// The first argument must be an open stream; the message names the function.
fn check_stream(interp: &Interp, args: &Args) -> Result<()> {
    let function = &args.function.name;
    match args.get(0) {
        Value::Resource(resource) if !resource.is_closed() => Ok(()),
        Value::Resource(_) => Err(interp.type_error(format!(
            "{function}(): Argument #1 ($stream) must be an open stream resource"
        ))),
        other => Err(interp.type_error(format!(
            "{function}(): Argument #1 ($stream) must be of type resource, {} given",
            other.type_name()
        ))),
    }
}

fn fprintf(interp: &Interp, args: &mut Args) -> Result<Value> {
    check_stream(interp, args)?;
    let text = format(interp, &args.str(1), &args.rest(2), Source::Arguments(2))?;
    write_to_stream(interp, args.get(0), text)
}

fn vfprintf(interp: &Interp, args: &mut Args) -> Result<Value> {
    check_stream(interp, args)?;
    let values: Vec<Value> = args.array(2).values().collect();
    let text = format(interp, &args.str(1), &values, Source::Array)?;
    write_to_stream(interp, args.get(0), text)
}

fn print(interp: &Interp, text: Vec<u8>) -> Result<Value> {
    interp.echo(&text)?;
    Ok(Value::Int(text.len() as i64))
}

/// Writing is left to `fwrite`, which knows every kind of stream.
fn write_to_stream(interp: &Interp, stream: Value, text: Vec<u8>) -> Result<Value> {
    let length = text.len() as i64;
    interp.call_value(&Value::from("fwrite"), vec![stream, Value::str(text)])?;
    Ok(Value::Int(length))
}

/// The flags, width and precision of one specification.
struct Spec {
    pad: u8,
    left: bool,
    plus: bool,
    width: usize,
    precision: Option<i64>,
}

/// The format string being read.
struct Reader<'a> {
    text: &'a [u8],
    position: usize,
}

impl Reader<'_> {
    fn peek(&self) -> u8 {
        self.text.get(self.position).copied().unwrap_or(0)
    }

    fn at_end(&self) -> bool {
        self.position >= self.text.len()
    }

    fn take(&mut self) -> u8 {
        let byte = self.peek();
        self.position += 1;
        byte
    }

    /// Digits as a number; `None` when it does not fit PHP's limit.
    fn number(&mut self) -> Option<usize> {
        let mut number: u64 = 0;
        while self.peek().is_ascii_digit() {
            number = number.saturating_mul(10).saturating_add(u64::from(self.take() - b'0'));
        }
        (number < i32::MAX as u64).then_some(number as usize)
    }

    /// An `N$` argument number, as an index from 0, if one is next.
    fn argument_number(&mut self, interp: &Interp) -> Result<Option<usize>> {
        let digits = self.text[self.position.min(self.text.len())..].iter().take_while(|b| b.is_ascii_digit()).count();
        if self.text.get(self.position + digits) != Some(&b'$') {
            return Ok(None);
        }
        if digits == 0 {
            return Err(interp.value_error("Argument number specifier must not be empty"));
        }
        let number = self.number().filter(|n| *n > 0);
        let Some(number) = number else {
            return Err(interp.value_error(format!(
                "Argument number specifier must be greater than zero and less than {}",
                i32::MAX
            )));
        };
        self.position += 1;
        Ok(Some(number - 1))
    }
}

/// The values, handed out in order unless a specification names one.
struct Values<'a> {
    values: &'a [Value],
    next: usize,
    /// The highest index asked for that was not there.
    missing: Option<usize>,
}

impl Values<'_> {
    fn index(&mut self, named: Option<usize>) -> usize {
        named.unwrap_or_else(|| {
            self.next += 1;
            self.next - 1
        })
    }

    fn get(&mut self, index: usize) -> Option<Value> {
        let value = self.values.get(index).cloned();
        if value.is_none() {
            self.missing = self.missing.max(Some(index));
        }
        value
    }

    /// The value of a `*` width or precision, which must be an int.
    fn star(&mut self, interp: &Interp, reader: &mut Reader, what: &str) -> Result<Option<i64>> {
        let named = reader.argument_number(interp)?;
        let index = self.index(named);
        match self.get(index) {
            None => Ok(None),
            Some(Value::Int(i)) => Ok(Some(i)),
            Some(_) => Err(interp.value_error(format!("{what} must be an integer"))),
        }
    }
}

fn format(interp: &Interp, format: &[u8], values: &[Value], source: Source) -> Result<Vec<u8>> {
    let mut reader = Reader { text: format, position: 0 };
    let mut values = Values { values, next: 0, missing: None };
    let mut out = Vec::new();
    while !reader.at_end() {
        let byte = reader.take();
        if byte != b'%' {
            out.push(byte);
        } else if reader.peek() == b'%' {
            out.push(reader.take());
        } else {
            specification(interp, &mut reader, &mut values, &mut out)?;
        }
    }
    if let Some(missing) = values.missing {
        let count = values.values.len();
        return Err(match source {
            Source::Array => interp.value_error(format!(
                "The arguments array must contain {} items, {count} given",
                missing + 1
            )),
            Source::Arguments(others) => interp.argument_count_error(format!(
                "{} arguments are required, {} given",
                missing + others + 1,
                count + others
            )),
        });
    }
    Ok(out)
}

/// Reads what follows a `%` and appends the formatted value. When a value is
/// missing nothing is appended; the caller reports it at the end.
fn specification(interp: &Interp, reader: &mut Reader, values: &mut Values, out: &mut Vec<u8>) -> Result<()> {
    let mut spec = Spec { pad: b' ', left: false, plus: false, width: 0, precision: None };
    let mut named = None;
    // A letter directly after the % means there is nothing else to read.
    if !reader.peek().is_ascii_alphabetic() {
        named = reader.argument_number(interp)?;
        loop {
            match reader.peek() {
                b' ' | b'0' => spec.pad = reader.peek(),
                b'-' => spec.left = true,
                b'+' => spec.plus = true,
                b'\'' => {
                    if reader.position + 1 >= reader.text.len() {
                        return Err(interp.value_error("Missing padding character"));
                    }
                    reader.take();
                    spec.pad = reader.peek();
                }
                _ => break,
            }
            reader.take();
        }
        if reader.peek() == b'*' {
            reader.take();
            let Some(width) = values.star(interp, reader, "Width")? else {
                return Ok(());
            };
            if !(0..=i64::from(i32::MAX)).contains(&width) {
                return Err(interp.value_error(format!("Width must be between 0 and {}", i32::MAX)));
            }
            spec.width = width as usize;
        } else if reader.peek().is_ascii_digit() {
            let Some(width) = reader.number() else {
                return Err(interp.value_error(format!("Width must be between 0 and {}", i32::MAX)));
            };
            spec.width = width;
        }
        if reader.peek() == b'.' {
            reader.take();
            if reader.peek() == b'*' {
                reader.take();
                let Some(precision) = values.star(interp, reader, "Precision")? else {
                    return Ok(());
                };
                if !(-1..=i64::from(i32::MAX)).contains(&precision) {
                    return Err(interp.value_error(format!("Precision must be between -1 and {}", i32::MAX)));
                }
                spec.precision = Some(precision);
            } else if reader.peek().is_ascii_digit() {
                let Some(precision) = reader.number() else {
                    return Err(interp.value_error(format!("Precision must be between 0 and {}", i32::MAX)));
                };
                spec.precision = Some(precision as i64);
            } else {
                // A lone dot: precision 0, but strings are not cut.
                spec.precision = Some(-2);
            }
        }
    }
    if reader.peek() == b'l' {
        reader.take();
    }
    let index = values.index(named);
    let Some(value) = values.get(index) else {
        return Ok(());
    };
    let kind = reader.peek();
    if spec.precision == Some(-1) && !matches!(kind, b'g' | b'G' | b'h' | b'H') {
        return Err(interp.value_error("Precision -1 is only supported for %g, %G, %h and %H"));
    }
    match kind {
        b's' => {
            let text = interp.to_string(&value)?;
            let length = match spec.precision {
                Some(p) if p >= 0 => text.len().min(p as usize),
                _ => text.len(),
            };
            pad(&spec, &text[..length], false, out);
        }
        b'd' => {
            let number = integer(interp, &value)?;
            let sign = if number >= 0 && spec.plus { "+" } else { "" };
            pad_integer(&spec, format!("{sign}{number}"), number < 0, spec.plus, out);
        }
        b'u' => {
            let number = integer(interp, &value)? as u64;
            pad_integer(&spec, number.to_string(), false, false, out);
        }
        b'e' | b'E' | b'f' | b'F' | b'g' | b'G' | b'h' | b'H' => {
            let number = float(interp, &value)?;
            float_text::append(interp, &spec, number, kind, out)?;
        }
        b'c' => out.push(integer(interp, &value)? as u8),
        b'o' | b'x' | b'X' | b'b' => {
            let number = integer(interp, &value)? as u64;
            let text = match kind {
                b'o' => format!("{number:o}"),
                b'x' => format!("{number:x}"),
                b'X' => format!("{number:X}"),
                _ => format!("{number:b}"),
            };
            // PHP quirk: these print no digits at all when a precision is
            // written out.
            let length = if matches!(spec.precision, Some(p) if p >= -1) { 0 } else { text.len() };
            pad(&spec, &text.as_bytes()[..length], false, out);
        }
        b'%' => out.push(b'%'),
        0 if reader.at_end() => return Err(interp.value_error("Missing format specifier at end of string")),
        other => {
            let mut message = b"Unknown format specifier \"".to_vec();
            message.extend([other, b'"']);
            return Err(interp.value_error(message));
        }
    }
    reader.take();
    Ok(())
}

fn integer(interp: &Interp, value: &Value) -> Result<i64> {
    // An object converts as `(int)` converts it (zval_get_long).
    if let Value::Object(_) = value {
        return Ok(convert::to_int(&interp.cast(CastKind::Int, value.clone())?));
    }
    if let Value::Float(float) = value {
        interp.check_int_range(*float)?;
    }
    Ok(convert::to_int(value))
}

fn float(interp: &Interp, value: &Value) -> Result<f64> {
    if let Value::Object(_) = value {
        return Ok(convert::to_float(&interp.cast(CastKind::Float, value.clone())?));
    }
    Ok(convert::to_float(value))
}

/// Numbers cannot be padded with zeros on the right.
fn pad_integer(spec: &Spec, text: String, negative: bool, plus: bool, out: &mut Vec<u8>) {
    let pad_byte = if spec.left && spec.pad == b'0' { b' ' } else { spec.pad };
    let spec = Spec { pad: pad_byte, plus, ..*spec };
    pad(&spec, text.as_bytes(), negative, out);
}

/// Appends `text` padded to the width. With zero padding on the left, the sign
/// stays in front of the zeros.
fn pad(spec: &Spec, text: &[u8], negative: bool, out: &mut Vec<u8>) {
    let padding = spec.width.saturating_sub(text.len());
    let mut text = text;
    if spec.left {
        out.extend_from_slice(text);
        out.resize(out.len() + padding, spec.pad);
        return;
    }
    let signed = matches!(text.first(), Some(b'-' | b'+'));
    if (negative || spec.plus) && spec.pad == b'0' && signed {
        out.push(text[0]);
        text = &text[1..];
    }
    out.resize(out.len() + padding, spec.pad);
    out.extend_from_slice(text);
}
