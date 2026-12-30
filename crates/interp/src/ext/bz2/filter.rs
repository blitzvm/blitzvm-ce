//! The `bzip2.compress` and `bzip2.decompress` stream filters, after
//! php-src ext/bz2/bz2_filter.c.

use crate::control::Result;
use crate::ext::standard::file::{Seekable, Transform, write_seek_mode};
use crate::interp::Interp;
use blitz_runtime::{convert, Array, Key, Value};
use bzip2::{Action, Compress, Compression, Decompress, Status};

const BUFFER: usize = 2048;

struct Compressing {
    compress: Compress,
    block_size: u32,
    work_factor: u32,
    /// Nothing given since the last flush is held back.
    flushed: bool,
    seeking: Seekable,
}

struct Decompressing {
    /// None between two streams.
    decompress: Option<Decompress>,
    /// The one stream that was to be read has ended.
    finished: bool,
    concatenated: bool,
    small: bool,
    seeking: Seekable,
}

impl Compressing {
    /// One step, adding what comes out; the input it used and its status.
    fn step(&mut self, input: &[u8], out: &mut Vec<u8>, action: Action) -> std::result::Result<(usize, Status), String> {
        let mut buffer = [0; BUFFER];
        let (taken, made) = (self.compress.total_in(), self.compress.total_out());
        let status = self.compress.compress(input, &mut buffer, action).map_err(|_| failure("compression"))?;
        out.extend_from_slice(&buffer[..(self.compress.total_out() - made) as usize]);
        Ok(((self.compress.total_in() - taken) as usize, status))
    }
}

fn failure(what: &str) -> String {
    format!("bzip2 {what} failed")
}

impl Transform for Compressing {
    fn transform(&mut self, mut input: &[u8], flush: bool, closing: bool) -> std::result::Result<Vec<u8>, String> {
        let mut out = Vec::new();
        while !input.is_empty() {
            let action = if flush { Action::Flush } else { Action::Run };
            self.flushed = flush;
            let piece = &input[..input.len().min(BUFFER)];
            let (taken, _) = self.step(piece, &mut out, action)?;
            input = &input[taken..];
        }
        if closing || (flush && !self.flushed) {
            let (action, more) = match closing {
                true => (Action::Finish, Status::FinishOk),
                false => (Action::Flush, Status::FlushOk),
            };
            loop {
                let (_, status) = self.step(&[], &mut out, action)?;
                self.flushed = true;
                if status != more {
                    break;
                }
            }
        }
        Ok(out)
    }

    fn reset(&mut self) -> bool {
        self.compress = Compress::new(Compression::new(self.block_size), self.work_factor);
        self.flushed = true;
        true
    }

    fn label(&self) -> &'static str {
        "bzip2.compress"
    }

    fn seekable(&self, reading: bool) -> Seekable {
        if reading { Seekable::Start } else { self.seeking }
    }
}

impl Decompressing {
    /// One step, adding what comes out; the input it used and the bytes made.
    fn step(&mut self, input: &[u8], out: &mut Vec<u8>) -> std::result::Result<(usize, usize), String> {
        let decompress = self.decompress.get_or_insert_with(|| Decompress::new(self.small));
        let mut buffer = [0; BUFFER];
        let (taken, made) = (decompress.total_in(), decompress.total_out());
        let status = decompress.decompress(input, &mut buffer).map_err(|_| failure("decompression"))?;
        let used = (decompress.total_in() - taken) as usize;
        let made = (decompress.total_out() - made) as usize;
        out.extend_from_slice(&buffer[..made]);
        if status == Status::StreamEnd {
            self.decompress = None;
            self.finished = !self.concatenated;
        }
        Ok((used, made))
    }
}

impl Transform for Decompressing {
    fn transform(&mut self, mut input: &[u8], _flush: bool, closing: bool) -> std::result::Result<Vec<u8>, String> {
        let mut out = Vec::new();
        while !input.is_empty() && !self.finished {
            let piece = &input[..input.len().min(BUFFER)];
            let (used, _) = self.step(piece, &mut out)?;
            input = &input[used..];
        }
        // What is still inside comes out at the end.
        while closing && self.decompress.is_some() && self.step(&[], &mut out)?.1 > 0 {}
        Ok(out)
    }

    fn reset(&mut self) -> bool {
        self.decompress = None;
        self.finished = false;
        true
    }

    fn label(&self) -> &'static str {
        "bzip2.decompress"
    }

    fn seekable(&self, reading: bool) -> Seekable {
        if reading { Seekable::Start } else { self.seeking }
    }
}

/// `blocks` or `work` of the compressor, if it lies within its range.
fn setting(
    interp: &Interp,
    params: &Array,
    name: &str,
    what: (&str, &str),
    range: std::ops::RangeInclusive<i64>,
    default: u32,
) -> Result<Option<u32>> {
    let Some(value) = params.get(&Key::from_bytes(name.as_bytes())) else {
        return Ok(Some(default));
    };
    let numeric = match &value {
        Value::String(text) => blitz_runtime::numeric::parse(text).is_some(),
        Value::Array(_) | Value::Object(_) => false,
        _ => true,
    };
    if !numeric {
        interp.warning(format!("stream_filter_append(): {} must be of type int, {} given", what.0, value.type_name()))?;
        return Ok(None);
    }
    let value = convert::to_int(&value);
    if !range.contains(&value) {
        let (low, high) = (range.start(), range.end());
        interp.warning(format!("stream_filter_append(): {} must be between {low} and {high}, {value} given", what.1))?;
        return Ok(None);
    }
    Ok(Some(value as u32))
}

/// The filter `name`, one of the `bzip2.` ones.
pub fn filter(interp: &Interp, name: &[u8], params: &Value) -> Result<Option<Box<dyn Transform>>> {
    let decompressing = name.eq_ignore_ascii_case(b"bzip2.decompress");
    if !decompressing && !name.eq_ignore_ascii_case(b"bzip2.compress") {
        return Ok(None);
    }
    let shown = if decompressing { "bzip2.decompress" } else { "bzip2.compress" };
    let list = match params {
        Value::Array(array) => Some((**array).clone()),
        Value::Object(object) => {
            interp.deprecated(format!(
                "stream_filter_append(): Passing an object for filter parameters for {shown} is deprecated, call get_object_vars() first instead"
            ))?;
            Some(object.props.borrow().clone())
        }
        _ => None,
    };
    let allowed = match params {
        Value::Null | Value::Array(_) | Value::Object(_) => true,
        Value::Bool(_) => decompressing,
        _ => false,
    };
    if !allowed {
        let types = if decompressing { "array|object|bool" } else { "array|object" };
        interp.warning(format!(
            "stream_filter_append(): Filter parameters for {shown} filter must be of type {types}, {} given",
            params.type_name()
        ))?;
        return Ok(None);
    }
    let Some(seeking) = write_seek_mode(interp, list.as_ref())? else {
        return Ok(None);
    };
    let flag = |name: &str| list.as_ref().and_then(|list| list.get(&Key::from_bytes(name.as_bytes()))).map(|v| convert::to_bool(&v));
    if decompressing {
        let small = flag("small").unwrap_or(matches!(params, Value::Bool(true)));
        let concatenated = flag("concatenated").unwrap_or(false);
        let filter = Decompressing { decompress: None, finished: false, concatenated, small, seeking };
        return Ok(Some(Box::new(filter)));
    }
    let (mut block_size, mut work_factor) = (4, 0);
    if let Some(list) = &list {
        let blocks = ("Number of blocks parameter", "Number of blocks to allocate");
        let work = ("Work factor parameter", "Work factor");
        let Some(value) = setting(interp, list, "blocks", blocks, 1..=9, block_size)? else {
            return Ok(None);
        };
        block_size = value;
        let Some(value) = setting(interp, list, "work", work, 0..=250, work_factor)? else {
            return Ok(None);
        };
        work_factor = value;
    }
    let compress = Compress::new(Compression::new(block_size), work_factor);
    Ok(Some(Box::new(Compressing { compress, block_size, work_factor, flushed: true, seeking })))
}
