//! Compressing output: `ob_gzhandler`, `zlib.output_compression` and the
//! handlers behind them, after php-src ext/zlib/zlib.c.

use super::codec::{size_guess, DEFLATE, GZIP};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use crate::output::{Buffer, Handled, Handler, HANDLER_CLEAN, HANDLER_FINAL, HANDLER_FLUSH, HANDLER_START, HANDLER_STDFLAGS};
use crate::web::response::{add_line, header};
use blitz_runtime::Value;
use blitz_zlib::Deflate;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const HANDLER_NAME: &str = "zlib output compression";
const DEFAULT_SIZE: i64 = 0x4000;

#[derive(Default)]
struct State {
    /// The encoding the client takes, 0 while unknown.
    coding: Cell<i64>,
    /// What `zlib.output_compression` has come to, once something set it.
    compression: Cell<Option<i64>>,
    /// What `ob_gzhandler()` called by the script compresses with.
    called: RefCell<Option<Compression>>,
}

/// A compressor and what it has not taken yet.
#[derive(Default)]
struct Compression {
    deflate: Option<Deflate>,
    waiting: Vec<u8>,
}

impl Compression {
    /// One run of the handler; `None` if it gave up.
    fn run(&mut self, interp: &Interp, data: &[u8], mode: i64) -> Option<Vec<u8>> {
        let coding = encoding(interp);
        let level = interp.ini.get_int("zlib.output_compression_level") as i32;
        let new = || Deflate::new(level, coding as i32, blitz_zlib::MAX_MEM_LEVEL, blitz_zlib::DEFAULT_STRATEGY).ok();
        if mode & HANDLER_START != 0 {
            self.deflate = Some(new()?);
            self.waiting.clear();
        }
        if mode & HANDLER_CLEAN != 0 {
            self.deflate = None;
            if mode & HANDLER_FINAL == 0 {
                self.deflate = Some(new()?);
                self.waiting.clear();
            }
            return Some(Vec::new());
        }
        self.waiting.extend_from_slice(data);
        let deflate = self.deflate.as_mut()?;
        let flush = match () {
            () if mode & HANDLER_FINAL != 0 => blitz_zlib::FINISH,
            () if mode & HANDLER_FLUSH != 0 => blitz_zlib::FULL_FLUSH,
            () => blitz_zlib::SYNC_FLUSH,
        };
        let mut out = vec![0; size_guess(data.len())];
        let step = deflate.run(&self.waiting, &mut out, flush);
        let good = step.status == blitz_zlib::STREAM_END || (step.status == blitz_zlib::OK && flush != blitz_zlib::FINISH);
        if !good || mode & HANDLER_FINAL != 0 {
            self.deflate = None;
        }
        if !good {
            return None;
        }
        self.waiting.drain(..step.consumed);
        out.truncate(step.produced);
        Some(out)
    }
}

/// The handler of an output buffer.
#[derive(Default)]
struct BufferHandler(Compression);

impl Handler for BufferHandler {
    fn handle(&mut self, interp: &Interp, data: &[u8], mode: i64) -> Result<Option<Handled>> {
        let first = mode & HANDLER_START != 0;
        let discarded = HANDLER_START | HANDLER_CLEAN | HANDLER_FINAL;
        if encoding(interp) == 0 {
            // Said unless all of it is thrown away.
            if first && mode != discarded {
                add_line(interp, b"Vary: Accept-Encoding".to_vec(), false);
            }
            return Ok(None);
        }
        let Some(out) = self.0.run(interp, data, mode) else {
            return Ok(None);
        };
        let mut immutable = false;
        let kept = mode & HANDLER_CLEAN == 0 || (first && mode & HANDLER_FINAL == 0);
        if kept && first {
            if interp.output.sent.get() || compression(interp) == 0 {
                self.0.deflate = None;
                return Ok(None);
            }
            announce(interp)?;
            immutable = true;
        }
        Ok(Some(Handled { out, immutable }))
    }
}

/// The headers that say the body is compressed.
fn announce(interp: &Interp) -> Result<()> {
    let state = interp.state::<State>();
    let line: &[u8] = match state.coding.get() {
        GZIP => b"Content-Encoding: gzip",
        _ => b"Content-Encoding: deflate",
    };
    header(interp, line, true, 0)?;
    add_line(interp, b"Vary: Accept-Encoding".to_vec(), false);
    Ok(())
}

/// The encoding the request says it takes, or 0.
fn encoding(interp: &Interp) -> i64 {
    let state = interp.state::<State>();
    if state.coding.get() == 0
        && let Some(accepted) = crate::ext::session::global_entry(interp, b"_SERVER", b"HTTP_ACCEPT_ENCODING")
        && let Ok(accepted) = interp.to_string(&accepted)
    {
        let has = |word: &[u8]| accepted.windows(word.len()).any(|w| w == word);
        if has(b"gzip") {
            state.coding.set(GZIP);
        } else if has(b"deflate") {
            state.coding.set(DEFLATE);
        }
    }
    state.coding.get()
}

/// `zlib.output_compression` as a number: `On` is 1, a size is a size.
fn number(value: &[u8]) -> i64 {
    match value.to_ascii_lowercase().as_slice() {
        b"off" => 0,
        b"on" => 1,
        _ => crate::ini::parse_quantity(value),
    }
}

fn compression(interp: &Interp) -> i64 {
    let set = interp.state::<State>().compression.get();
    set.unwrap_or_else(|| number(&interp.ini.get("zlib.output_compression").unwrap_or_default()))
}

/// Whether a buffer may be added under this name; warns if not.
fn may_start(interp: &Interp, name: &str) -> Result<bool> {
    let taken = interp.output.buffers.borrow().iter().find_map(|buffer| {
        [HANDLER_NAME, "ob_gzhandler", "mb_output_handler", "URL-Rewriter"]
            .into_iter()
            .find(|other| buffer.name == other.as_bytes())
    });
    let Some(other) = taken else {
        return Ok(true);
    };
    match other == name {
        true => interp.warning(format!("ob_start(): Output handler '{name}' cannot be used twice"))?,
        false => interp.warning(format!("ob_start(): Output handler '{name}' conflicts with '{other}'"))?,
    }
    interp.notice("ob_start(): Failed to create buffer")?;
    Ok(false)
}

/// Adds a compressing output buffer, as `ob_start('ob_gzhandler')` does.
pub fn start_handler(interp: &Interp, name: &str, chunk_size: usize, flags: i64) -> Result<bool> {
    let state = interp.state::<State>();
    if compression(interp) == 0 {
        state.compression.set(Some(if chunk_size > 0 { chunk_size as i64 } else { DEFAULT_SIZE }));
    }
    if !may_start(interp, name)? {
        return Ok(false);
    }
    interp.output.buffers.borrow_mut().push(Buffer {
        data: Vec::new(),
        handler: None,
        rewriter: None,
        native: Some(Rc::new(RefCell::new(BufferHandler::default()))),
        name: name.as_bytes().to_vec(),
        chunk_size,
        flags,
    });
    Ok(true)
}

/// The buffer `zlib.output_compression` asks for, if the client takes it.
fn start_wanted(interp: &Interp) -> Result<()> {
    let size = match compression(interp) {
        0 => return Ok(()),
        1 => DEFAULT_SIZE,
        size => size,
    };
    interp.state::<State>().compression.set(Some(size));
    if encoding(interp) == 0 || !start_handler(interp, HANDLER_NAME, size.max(0) as usize, HANDLER_STDFLAGS)? {
        return Ok(());
    }
    let handler = interp.ini.get("zlib.output_handler").unwrap_or_default();
    if !handler.is_empty() {
        interp.output.buffers.borrow_mut().push(Buffer {
            data: Vec::new(),
            handler: Some(Value::str(handler.clone())),
            rewriter: None,
            native: None,
            name: handler,
            chunk_size: size.max(0) as usize,
            flags: HANDLER_STDFLAGS,
        });
    }
    Ok(())
}

/// At the start of a script or request.
pub fn start_compression(interp: &Interp) -> Result<()> {
    let state = interp.state::<State>();
    state.coding.set(0);
    state.compression.set(None);
    state.called.replace(None);
    start_wanted(interp)
}

/// What setting one of the settings from a script does; `false` refuses it.
pub fn alter(interp: &Interp, name: &str, value: &[u8]) -> Result<bool> {
    if name == "zlib.output_handler" && interp.output.sent.get() {
        interp.warning("ini_set(): Cannot change zlib.output_handler - headers already sent")?;
        return Ok(false);
    }
    if name != "zlib.output_compression" {
        return Ok(true);
    }
    if interp.output.started.borrow().is_some() {
        interp.warning("ini_set(): Cannot change zlib.output_compression - headers already sent")?;
        return Ok(false);
    }
    let wanted = number(value);
    interp.state::<State>().compression.set(Some(wanted));
    let running = interp.output.buffers.borrow().iter().any(|buffer| buffer.name == HANDLER_NAME.as_bytes());
    if wanted != 0 && !running {
        start_wanted(interp)?;
    }
    Ok(true)
}

pub fn register(table: &mut Table) {
    table.add("ob_gzhandler", ob_gzhandler);
    table.add("zlib_get_coding_type", zlib_get_coding_type);
}

/// The handler as a function a script calls itself.
fn ob_gzhandler(interp: &Interp, args: &mut Args) -> Result<Value> {
    if encoding(interp) == 0 {
        return Ok(Value::Bool(false));
    }
    let data = args.str(0);
    let mode = args.int(1);
    if mode & HANDLER_START != 0 {
        announce(interp)?;
    }
    let state = interp.state::<State>();
    let out = state.called.borrow_mut().get_or_insert_with(Compression::default).run(interp, &data, mode);
    Ok(match out {
        Some(out) => Value::str(out),
        None => {
            state.called.replace(None);
            Value::Bool(false)
        }
    })
}

fn zlib_get_coding_type(interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(match interp.state::<State>().coding.get() {
        GZIP => Value::from("gzip"),
        DEFLATE => Value::from("deflate"),
        _ => Value::Bool(false),
    })
}
