//! The `zlib.deflate` and `zlib.inflate` stream filters, after
//! php-src ext/zlib/zlib_filter.c.

use crate::control::Result;
use crate::ext::standard::file::{Seekable, Transform, write_seek_mode};
use crate::interp::Interp;
use blitz_runtime::{convert, Array, Key, Value};
use blitz_zlib::{Deflate, Inflate};

const BUFFER: usize = 0x8000;

struct Compressing {
    deflate: Deflate,
    /// Set once what was given has been flushed out.
    finished: bool,
    /// What `write_seek_mode` asks for.
    seeking: Seekable,
}

struct Decompressing {
    inflate: Inflate,
    finished: bool,
    seeking: Seekable,
}

/// Runs `step` for as long as it says to go on, gathering what comes out.
fn gather(out: &mut Vec<u8>, mut step: impl FnMut(&mut [u8]) -> blitz_zlib::Step) -> blitz_zlib::Step {
    let mut buffer = vec![0; BUFFER];
    let done = step(&mut buffer);
    out.extend_from_slice(&buffer[..done.produced]);
    done
}

impl Transform for Compressing {
    fn transform(&mut self, mut input: &[u8], flush: bool, closing: bool) -> std::result::Result<Vec<u8>, String> {
        let mut out = Vec::new();
        while !input.is_empty() {
            let mode = match (closing, flush) {
                (true, _) => blitz_zlib::FULL_FLUSH,
                (false, true) => blitz_zlib::SYNC_FLUSH,
                (false, false) => blitz_zlib::NO_FLUSH,
            };
            self.finished = mode != blitz_zlib::NO_FLUSH;
            let piece = &input[..input.len().min(BUFFER)];
            let done = gather(&mut out, |buffer| self.deflate.run(piece, buffer, mode));
            if done.status != blitz_zlib::OK {
                return Err(String::new());
            }
            input = &input[done.consumed..];
        }
        if closing || (flush && !self.finished) {
            let mode = if closing { blitz_zlib::FINISH } else { blitz_zlib::SYNC_FLUSH };
            loop {
                let done = gather(&mut out, |buffer| self.deflate.run(&[], buffer, mode));
                self.finished = true;
                if done.status != blitz_zlib::OK {
                    break;
                }
            }
        }
        Ok(out)
    }

    fn reset(&mut self) -> bool {
        self.deflate.reset();
        self.finished = true;
        true
    }

    fn label(&self) -> &'static str {
        "zlib.deflate"
    }

    fn seekable(&self, reading: bool) -> Seekable {
        if reading { Seekable::Start } else { self.seeking }
    }
}

impl Transform for Decompressing {
    fn transform(&mut self, mut input: &[u8], _flush: bool, closing: bool) -> std::result::Result<Vec<u8>, String> {
        let mut out = Vec::new();
        while !input.is_empty() && !self.finished {
            let mode = if closing { blitz_zlib::FINISH } else { blitz_zlib::SYNC_FLUSH };
            let piece = &input[..input.len().min(BUFFER)];
            let done = gather(&mut out, |buffer| self.inflate.run(piece, buffer, mode));
            match done.status {
                blitz_zlib::STREAM_END => self.finished = true,
                blitz_zlib::OK | blitz_zlib::BUF_ERROR => {}
                status => return Err(format!("zlib: {}", blitz_zlib::error_text(status))),
            }
            input = &input[done.consumed..];
        }
        if !self.finished && closing {
            loop {
                let done = gather(&mut out, |buffer| self.inflate.run(&[], buffer, blitz_zlib::FINISH));
                if done.status != blitz_zlib::OK {
                    break;
                }
            }
        }
        Ok(out)
    }

    fn reset(&mut self) -> bool {
        self.inflate.reset();
        self.finished = false;
        true
    }

    fn label(&self) -> &'static str {
        "zlib.inflate"
    }

    fn seekable(&self, reading: bool) -> Seekable {
        if reading { Seekable::Start } else { self.seeking }
    }
}

fn parameters(params: &Value) -> Option<Array> {
    match params {
        Value::Array(array) => Some((**array).clone()),
        Value::Object(object) => Some(object.props.borrow().clone()),
        _ => None,
    }
}

/// A number in `params` that lies within `range`; another is warned about.
fn setting(
    interp: &Interp,
    params: &Array,
    name: &str,
    what: &str,
    range: std::ops::RangeInclusive<i64>,
) -> Result<Option<i64>> {
    let Some(value) = params.get(&Key::from_bytes(name.as_bytes())) else {
        return Ok(None);
    };
    let value = convert::to_int(&value);
    if !range.contains(&value) {
        interp.warning(format!("stream_filter_append(): Invalid parameter given for {what} ({value})"))?;
        return Ok(None);
    }
    Ok(Some(value))
}

/// The filter `name`, one of the `zlib.` ones.
pub fn filter(interp: &Interp, name: &[u8], params: &Value) -> Result<Option<Box<dyn Transform>>> {
    if let Value::Object(_) = params {
        interp.deprecated(format!(
            "stream_filter_append(): Passing an object for filter parameters for {} is deprecated, call get_object_vars() first instead",
            String::from_utf8_lossy(name)
        ))?;
    }
    let Some(seeking) = write_seek_mode(interp, parameters(params).as_ref())? else {
        return Ok(None);
    };
    if name.eq_ignore_ascii_case(b"zlib.inflate") {
        let mut window = -15;
        if let Some(params) = parameters(params) {
            window = setting(interp, &params, "window", "window size", -15..=15 + 32)?.unwrap_or(window);
        }
        let inflate = Inflate::new(window as i32).ok();
        return Ok(inflate.map(|inflate| Box::new(Decompressing { inflate, finished: false, seeking }) as Box<dyn Transform>));
    }
    if !name.eq_ignore_ascii_case(b"zlib.deflate") {
        return Ok(None);
    }
    let (mut level, mut window, mut memory) = (-1, -15, 9);
    let given = match parameters(params) {
        Some(params) => {
            memory = setting(interp, &params, "memory", "memory level", 1..=9)?.unwrap_or(memory);
            window = setting(interp, &params, "window", "window size", -15..=15 + 16)?.unwrap_or(window);
            params.get(&Key::from_bytes(b"level"))
        }
        None => match params {
            Value::Null => None,
            Value::String(_) | Value::Int(_) | Value::Float(_) => Some(params.clone()),
            _ => {
                interp.warning("stream_filter_append(): Invalid filter parameter, ignored")?;
                None
            }
        },
    };
    if let Some(value) = given {
        let value = convert::to_int(&value);
        if (-1..=9).contains(&value) {
            level = value;
        } else {
            interp.warning(format!("stream_filter_append(): Invalid compression level specified ({value})"))?;
        }
    }
    let deflate = Deflate::new(level as i32, window as i32, memory as i32, blitz_zlib::DEFAULT_STRATEGY).ok();
    Ok(deflate.map(|deflate| Box::new(Compressing { deflate, finished: true, seeking }) as Box<dyn Transform>))
}
