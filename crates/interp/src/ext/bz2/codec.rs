//! `bzcompress` and `bzdecompress`, after php-src ext/bz2/bz2.c. A failure
//! is the number libbzip2 gives it.

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::Value;
use bzip2::{Action, Compress, Compression, Decompress, Error, Status};

pub const SEQUENCE_ERROR: i32 = -1;
pub const PARAM_ERROR: i32 = -2;
pub const MEM_ERROR: i32 = -3;
pub const DATA_ERROR: i32 = -4;
pub const DATA_ERROR_MAGIC: i32 = -5;
pub const IO_ERROR: i32 = -6;
pub const UNEXPECTED_EOF: i32 = -7;

pub fn number(error: Error) -> i32 {
    match error {
        Error::Sequence => SEQUENCE_ERROR,
        Error::Data => DATA_ERROR,
        Error::DataMagic => DATA_ERROR_MAGIC,
        Error::Param => PARAM_ERROR,
    }
}

/// libbzip2's name of an error number.
pub fn name(number: i32) -> &'static str {
    const NAMES: [&str; 10] = [
        "OK",
        "SEQUENCE_ERROR",
        "PARAM_ERROR",
        "MEM_ERROR",
        "DATA_ERROR",
        "DATA_ERROR_MAGIC",
        "IO_ERROR",
        "UNEXPECTED_EOF",
        "OUTBUFF_FULL",
        "CONFIG_ERROR",
    ];
    NAMES.get(number.unsigned_abs() as usize).copied().unwrap_or("???")
}

pub fn register(table: &mut Table) {
    table.add("bzcompress", compress);
    table.add("bzdecompress", decompress);
}

fn compress(interp: &Interp, args: &mut Args) -> Result<Value> {
    let data = args.str(0);
    let block_size = args.int_or(1, 4);
    let work_factor = args.int(2);
    if !(1..=9).contains(&block_size) {
        return Err(interp.argument_value_error(args, 1, "must be between 1 and 9"));
    }
    if !(0..=250).contains(&work_factor) {
        return Err(interp.argument_value_error(args, 2, "must be between 0 and 250"));
    }
    // The most that libbzip2 says the result can take.
    let bound = data.len() + data.len() / 100 + 600;
    interp.check_room(bound)?;
    let mut compress = Compress::new(Compression::new(block_size as u32), work_factor as u32);
    let mut out = Vec::with_capacity(bound);
    // The room for the result counts against what the script already holds.
    interp.check_growth(bound)?;
    loop {
        let taken = compress.total_in() as usize;
        match compress.compress_vec(&data[taken..], &mut out, Action::Finish) {
            Ok(Status::StreamEnd) => return Ok(Value::str(out)),
            Ok(_) => out.reserve(600),
            Err(error) => return Ok(Value::Int(i64::from(number(error)))),
        }
    }
}

fn decompress(interp: &Interp, args: &mut Args) -> Result<Value> {
    let data = args.str(0);
    if u32::try_from(data.len()).is_err() {
        return Err(interp.argument_value_error(args, 0, &format!("must have a length less than or equal to {}", u32::MAX)));
    }
    let mut decompress = Decompress::new(args.bool(1));
    // Room for twice the input, and then for as much again each time.
    let mut out = Vec::new();
    let mut room = data.len() * 2;
    loop {
        let made = decompress.total_out() as usize;
        interp.check_allocation(made + room)?;
        out.resize(made + room, 0);
        let taken = decompress.total_in() as usize;
        let status = decompress.decompress(&data[taken..], &mut out[made..]);
        let input_left = (decompress.total_in() as usize) < data.len();
        match status {
            Ok(Status::Ok) if input_left => room = data.len(),
            Ok(Status::Ok | Status::StreamEnd) => {
                out.truncate(decompress.total_out() as usize);
                return Ok(Value::str(out));
            }
            Ok(Status::MemNeeded) => return Ok(Value::Int(i64::from(MEM_ERROR))),
            Ok(_) => return Ok(Value::Int(i64::from(SEQUENCE_ERROR))),
            Err(error) => return Ok(Value::Int(i64::from(number(error)))),
        }
    }
}
