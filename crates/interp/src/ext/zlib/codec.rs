//! `gzencode`, `gzinflate` and the rest of the functions that compress or
//! decompress a whole string.
//!
//! Follows `ext/zlib/zlib.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::Value;
use blitz_zlib::{Deflate, Inflate};

pub const RAW: i64 = -15;
pub const GZIP: i64 = 31;
pub const DEFLATE: i64 = 15;
/// Either header, or none.
const ANY: i64 = 47;

pub fn register(table: &mut Table) {
    table.add("zlib_encode", zlib_encode);
    table.add("zlib_decode", zlib_decode);
    table.add("gzdeflate", gzdeflate);
    table.add("gzencode", gzencode);
    table.add("gzcompress", gzcompress);
    table.add("gzinflate", gzinflate);
    table.add("gzdecode", gzdecode);
    table.add("gzuncompress", gzuncompress);
}

/// How much room PHP makes for the compressed form of `length` bytes.
pub fn size_guess(length: usize) -> usize {
    (length as f64 * 1.015) as usize + 10 + 8 + 4 + 1
}

/// Whether `encoding` is one of the three that can be written.
pub fn is_encoding(encoding: i64) -> bool {
    matches!(encoding, RAW | GZIP | DEFLATE)
}

fn encode(interp: &Interp, args: &Args, data: &[u8], level: i64, encoding: i64, positions: (u32, u32)) -> Result<Value> {
    let name = &args.function.name;
    let (level_at, encoding_at) = positions;
    if !(-1..=9).contains(&level) {
        return Err(interp.value_error(format!("{name}(): Argument #{level_at} ($level) must be between -1 and 9")));
    }
    if !is_encoding(encoding) {
        return Err(interp.value_error(format!(
            "{name}(): Argument #{encoding_at} ($encoding) must be one of ZLIB_ENCODING_RAW, ZLIB_ENCODING_GZIP, or ZLIB_ENCODING_DEFLATE"
        )));
    }
    let status = match Deflate::new(level as i32, encoding as i32, blitz_zlib::MAX_MEM_LEVEL, blitz_zlib::DEFAULT_STRATEGY) {
        Ok(mut deflate) => {
            interp.check_allocation(size_guess(data.len()))?;
            let mut out = vec![0; size_guess(data.len())];
            let step = deflate.run(data, &mut out, blitz_zlib::FINISH);
            if step.status == blitz_zlib::STREAM_END {
                out.truncate(step.produced);
                return Ok(Value::str(out));
            }
            step.status
        }
        Err(status) => status,
    };
    interp.warning(format!("{name}(): {}", blitz_zlib::error_text(status)))?;
    Ok(Value::Bool(false))
}

fn zlib_encode(interp: &Interp, args: &mut Args) -> Result<Value> {
    let data = args.str(0);
    encode(interp, args, &data, args.int_or(2, -1), args.int(1), (3, 2))
}

fn encode_as(interp: &Interp, args: &mut Args, encoding: i64) -> Result<Value> {
    let data = args.str(0);
    encode(interp, args, &data, args.int_or(1, -1), args.int_or(2, encoding), (2, 3))
}

fn gzdeflate(interp: &Interp, args: &mut Args) -> Result<Value> {
    encode_as(interp, args, RAW)
}

fn gzencode(interp: &Interp, args: &mut Args) -> Result<Value> {
    encode_as(interp, args, GZIP)
}

fn gzcompress(interp: &Interp, args: &mut Args) -> Result<Value> {
    encode_as(interp, args, DEFLATE)
}

/// `php_zlib_inflate_rounds`: the whole of a stream, in at most 100 rounds of
/// a buffer that grows by an eighth; with `max`, no round starts once that
/// much has come out.
fn inflate_rounds(interp: &Interp, inflate: &mut Inflate, mut data: &[u8], max: usize) -> Result<std::result::Result<Vec<u8>, i32>> {
    let mut size = if max > 0 && max < data.len() { max } else { data.len() };
    let mut out: Vec<u8> = Vec::new();
    let mut used = 0;
    let mut round = 0;
    let status = loop {
        if max > 0 && max <= used {
            break blitz_zlib::MEM_ERROR;
        }
        interp.check_allocation(size)?;
        out.resize(size, 0);
        let step = inflate.run(data, &mut out[used..], blitz_zlib::NO_FLUSH);
        data = &data[step.consumed..];
        used += step.produced;
        size += (size >> 3) + 1;
        let more = step.status == blitz_zlib::BUF_ERROR || (step.status == blitz_zlib::OK && !data.is_empty());
        round += 1;
        if !more || round >= 100 {
            break step.status;
        }
    };
    Ok(match status {
        blitz_zlib::STREAM_END => {
            out.truncate(used);
            Ok(out)
        }
        // A stream that stops short is bad data.
        blitz_zlib::OK => Err(blitz_zlib::DATA_ERROR),
        status => Err(status),
    })
}

fn decode_as(interp: &Interp, args: &mut Args, mut encoding: i64) -> Result<Value> {
    let data = args.str(0);
    let max = args.int_or(1, 0);
    let name = args.function.name.clone();
    if max < 0 {
        return Err(interp.value_error(format!("{name}(): Argument #2 ($max_length) must be greater than or equal to 0")));
    }
    let mut status = blitz_zlib::DATA_ERROR;
    if !data.is_empty() {
        // PHP gives zlib the string's terminating NUL too.
        let mut input = data.to_vec();
        input.push(0);
        loop {
            let mut inflate = match Inflate::new(encoding as i32) {
                Ok(inflate) => inflate,
                Err(failed) => {
                    status = failed;
                    break;
                }
            };
            match inflate_rounds(interp, &mut inflate, &input, max as usize)? {
                Ok(out) => return Ok(Value::str(out)),
                // Perhaps there is no header.
                Err(blitz_zlib::DATA_ERROR) if encoding == ANY => encoding = RAW,
                Err(failed) => {
                    status = failed;
                    break;
                }
            }
        }
    }
    interp.warning(format!("{name}(): {}", blitz_zlib::error_text(status)))?;
    Ok(Value::Bool(false))
}

fn zlib_decode(interp: &Interp, args: &mut Args) -> Result<Value> {
    decode_as(interp, args, ANY)
}

fn gzinflate(interp: &Interp, args: &mut Args) -> Result<Value> {
    decode_as(interp, args, RAW)
}

fn gzdecode(interp: &Interp, args: &mut Args) -> Result<Value> {
    decode_as(interp, args, GZIP)
}

fn gzuncompress(interp: &Interp, args: &mut Args) -> Result<Value> {
    decode_as(interp, args, DEFLATE)
}
