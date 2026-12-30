//! Stream filters: the chains a stream's data goes through, the built-in
//! filters and those a `php_user_filter` class is. Follows php-src
//! `main/streams/filter.c`, `ext/standard/filters.c` and `user_filters.c`
//! (BSD-3-Clause, The PHP Group and Contributors; see
//! THIRD_PARTY_NOTICES.md).

use super::stream::{with_stream, Stream};
use super::userstream::{self, call_passed, Called};
use super::convert::Convert;
use crate::builtin::{Args, Table};
use crate::call::{Passed, PassedValue};
use crate::control::{Result, Unwind};
use crate::interp::Interp;
use blitz_syntax::ast::CastKind;
use blitz_runtime::{convert, Array, Object, Resource, Str, Value};
use indexmap::IndexMap;
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

const ERR_FATAL: i64 = 0;
const FEED_ME: i64 = 1;
const PASS_ON: i64 = 2;

const FLAG_NORMAL: i64 = 0;
const FLAG_FLUSH_INC: i64 = 1;
const FLAG_FLUSH_CLOSE: i64 = 2;

const READ: i64 = 1;
const WRITE: i64 = 2;

const BRIGADE: &str = "userfilter.bucket brigade";

const BUILT_IN: &[&str] = &[
    #[cfg(feature = "zlib")]
    "zlib.*",
    #[cfg(feature = "bz2")]
    "bzip2.*",
    "string.rot13",
    "string.toupper",
    "string.tolower",
    "convert.iconv.*",
    "convert.*",
    "consumed",
    "dechunk",
];

/// `php_stream_filter_seekable_t`.
#[derive(Clone, Copy, PartialEq)]
pub enum Seekable {
    /// Any position; the filter keeps its state.
    Always,
    /// Only the start, where the filter starts over.
    Start,
    Never,
}

/// The `write_seek_mode` of a filter's parameters, what a seek does to what a
/// writing filter holds; `None` after a warning.
pub fn write_seek_mode(interp: &Interp, params: Option<&Array>) -> Result<Option<Seekable>> {
    let Some(mode) = params.and_then(|params| params.get(&blitz_runtime::Key::from_bytes(b"write_seek_mode"))) else {
        return Ok(Some(Seekable::Always));
    };
    Ok(match interp.to_string(&mode)?.as_slice() {
        b"preserve" => Some(Seekable::Always),
        b"reset" => Some(Seekable::Start),
        b"strict" => Some(Seekable::Never),
        _ => {
            interp.warning(
                "stream_filter_append(): \"write_seek_mode\" filter parameter must be one of \"preserve\", \"reset\", or \"strict\"",
            )?;
            None
        }
    })
}

/// A filter an extension provides.
pub trait Transform {
    /// What comes out for `input`; `flush` asks for what is held back, and
    /// `closing` for the end of it. An error is what to warn about.
    fn transform(&mut self, input: &[u8], flush: bool, closing: bool) -> std::result::Result<Vec<u8>, String>;
    /// Starts over, as after a seek; `false` if that cannot be done.
    fn reset(&mut self) -> bool;
    /// The name in messages, and which seeks it allows on a chain.
    fn label(&self) -> &'static str;
    fn seekable(&self, reading: bool) -> Seekable;
    /// Whether what goes wrong is a warning and not a notice.
    fn warns(&self) -> bool {
        false
    }
}

pub fn register(table: &mut Table) {
    table.add("stream_get_filters", stream_get_filters);
    table.add("stream_filter_register", stream_filter_register);
    table.add("stream_filter_append", stream_filter_append);
    table.add("stream_filter_prepend", stream_filter_prepend);
    table.add("stream_filter_remove", stream_filter_remove);
    table.add("stream_bucket_new", stream_bucket_new);
    table.add("stream_bucket_make_writeable", stream_bucket_make_writeable);
    table.add("stream_bucket_append", stream_bucket_append);
    table.add("stream_bucket_prepend", stream_bucket_prepend);
}

/// The classes `stream_filter_register` was given, by filter name.
#[derive(Default)]
struct Registry {
    classes: RefCell<IndexMap<Vec<u8>, Str>>,
    /// Set at the end of the script: PHP has dropped the classes when it
    /// closes what is left open, so no new object of one is made.
    shut_down: Cell<bool>,
}

/// From here on the streams left open are closed.
pub fn shutting_down(interp: &Interp) {
    interp.state::<Registry>().shut_down.set(true);
}

/// What a filter class sees of the stream it is at work on, which is busy
/// until the filter returns.
#[derive(Default)]
struct Working {
    /// The filter methods running.
    running: Cell<usize>,
    /// The reading under the filters has come to its end.
    ended: Cell<bool>,
    /// The busy stream's chunk size, and whether a method has changed it.
    chunk_size: Cell<i64>,
    chunk_changed: Cell<bool>,
}

/// What `feof` says of a busy stream, if a filter is what keeps it.
pub fn ended_under_filter(interp: &Interp) -> Option<bool> {
    let working = interp.state::<Working>();
    (working.running.get() > 0).then(|| working.ended.get())
}

/// `stream_set_chunk_size` on a busy stream, if a filter is what keeps it:
/// the size it had.
pub fn chunk_size_under_filter(interp: &Interp, size: i64) -> Option<i64> {
    let working = interp.state::<Working>();
    (working.running.get() > 0).then(|| {
        working.chunk_changed.set(true);
        working.chunk_size.replace(size)
    })
}

enum Kind {
    Rot13,
    Upper,
    Lower,
    Consumed,
    Convert(RefCell<Convert>),
    Transform(RefCell<Box<dyn Transform>>),
    User(Object),
}

/// One filter on a chain.
pub struct Filter {
    kind: Kind,
    /// The resource of the stream it is on, for a class's `$stream`.
    stream: RefCell<Weak<Resource>>,
    /// The filter's own resource, which dies with the filter.
    handle: RefCell<Weak<Resource>>,
    /// What a class left on its input when it asked for more.
    held: RefCell<Brigade>,
}

/// What a stream's data goes through.
#[derive(Default)]
pub struct Filters {
    pub read: Vec<Rc<Filter>>,
    pub write: Vec<Rc<Filter>>,
    /// Filtered and not yet read by the script.
    pub pending: Vec<u8>,
    /// The stream under the read filters has nothing more.
    pub ended: bool,
    /// A read filter failed: lines are no longer to be had.
    pub failed: bool,
    /// Where reading under the filters stands, if not at the position.
    pub under: Option<u64>,
}

/// What a filter resource stands for.
struct Handle {
    stream: Weak<Resource>,
    filter: Rc<Filter>,
}

/// The buckets of a brigade, each with the number of its resource.
type Brigade = Vec<(i64, Vec<u8>)>;

fn joined(brigade: &Brigade) -> Vec<u8> {
    brigade.iter().flat_map(|(_, data)| data.iter().copied()).collect()
}

impl Filter {
    pub fn set_stream(&self, resource: &Rc<Resource>) {
        *self.stream.borrow_mut() = Rc::downgrade(resource);
    }

    pub fn is_class(&self) -> bool {
        matches!(self.kind, Kind::User(_))
    }
}

/// The warning for input a class neither took nor asked to have again.
fn warn_unprocessed(interp: &Interp) {
    let function = interp.stack.borrow().last().map(|entry| entry.function.clone());
    let function = match function {
        Some(name) => format!("{}()", String::from_utf8_lossy(&name)),
        None => "PHP Request Shutdown".to_string(),
    };
    let _ = interp.warning(format!("{function}: Unprocessed filter buckets remaining on input brigade"));
}

/// Writes a property as the object's own class would, private ones too.
fn write_inside(interp: &Interp, object: &Object, name: &Str, value: Value) -> Result<()> {
    let scope = Some(object.class_id());
    let outer = interp.scope.replace((scope, None, scope));
    let written = interp.write_property(object, name, value);
    drop(interp.scope.replace(outer));
    written
}

/// Why the chain runs: it tells the filters different things.
#[derive(Clone, Copy, PartialEq)]
enum Run {
    Read,
    Write,
    /// A filter is being removed; only it is told to flush.
    Flush,
}

/// Puts data through `chain`: what comes out, or the status that stopped it.
/// `taken` gets what a class as the first write filter says it consumed.
fn run(
    interp: &Interp,
    chain: &[Rc<Filter>],
    data: Vec<u8>,
    flags: i64,
    why: Run,
    taken: &mut usize,
) -> std::result::Result<Vec<u8>, i64> {
    let mut brigade: Brigade = if data.is_empty() { Vec::new() } else { vec![(0, data)] };
    for (index, filter) in chain.iter().enumerate() {
        // The first write filter is asked how much it took.
        let counted = why == Run::Write && index == 0;
        let flags = if index > 0 && why == Run::Flush { FLAG_NORMAL } else { flags };
        brigade = filter.apply(interp, brigade, flags, counted.then_some(&mut *taken))?;
    }
    Ok(joined(&brigade))
}

impl Filter {
    fn apply(&self, interp: &Interp, input: Brigade, flags: i64, counted: Option<&mut usize>) -> std::result::Result<Brigade, i64> {
        let closing = flags == FLAG_FLUSH_CLOSE;
        let each = |change: fn(u8) -> u8| {
            Ok(input.iter().map(|(id, data)| (*id, data.iter().map(|&b| change(b)).collect())).collect())
        };
        match &self.kind {
            Kind::Rot13 => each(|b| match b {
                b'a'..=b'z' => (b - b'a' + 13) % 26 + b'a',
                b'A'..=b'Z' => (b - b'A' + 13) % 26 + b'A',
                _ => b,
            }),
            Kind::Upper => each(|b| b.to_ascii_uppercase()),
            Kind::Lower => each(|b| b.to_ascii_lowercase()),
            Kind::Consumed => Ok(input),
            Kind::Convert(state) => {
                let out = state.borrow_mut().convert(&joined(&input), closing);
                match out {
                    Ok(out) if out.is_empty() && !closing => Err(FEED_ME),
                    Ok(out) => Ok(vec![(0, out)]),
                    Err(message) => {
                        let function = interp.stack.borrow().last().map(|entry| entry.function.clone());
                        let function = String::from_utf8_lossy(&function.unwrap_or_default()).into_owned();
                        let _ = interp.warning(format!("{function}(): {message}"));
                        Err(ERR_FATAL)
                    }
                }
            }
            Kind::Transform(state) => {
                let out = state.borrow_mut().transform(&joined(&input), flags == FLAG_FLUSH_INC, closing);
                match out {
                    Ok(out) if out.is_empty() && !closing => Err(FEED_ME),
                    Ok(out) => Ok(vec![(0, out)]),
                    Err(message) => {
                        let function = interp.stack.borrow().last().map(|entry| entry.function.clone());
                        let function = String::from_utf8_lossy(&function.unwrap_or_default()).into_owned();
                        let message = format!("{function}(): {message}");
                        let _ = match state.borrow().warns() {
                            true => interp.warning(message),
                            false => interp.notice(message),
                        };
                        Err(ERR_FATAL)
                    }
                }
            }
            Kind::User(object) => self.apply_user(interp, object, input, closing, counted),
        }
    }

    fn apply_user(
        &self,
        interp: &Interp,
        object: &Object,
        input: Brigade,
        closing: bool,
        counted: Option<&mut usize>,
    ) -> std::result::Result<Brigade, i64> {
        let mut all = self.held.take();
        all.extend(input);
        let input = Rc::new(RefCell::new(all));
        let output: Rc<RefCell<Brigade>> = Rc::default();
        let resource = |data: &Rc<RefCell<Brigade>>| Value::Resource(interp.new_resource(BRIGADE, Box::new(data.clone())));
        let consumed = if counted.is_some() { Value::Int(0) } else { Value::Null }.cell();
        let mut args: Vec<Passed> = vec![Passed::value(resource(&input)), Passed::value(resource(&output))];
        args.push(Passed { name: None, value: PassedValue::Ref(consumed.clone()) });
        args.push(Passed::value(Value::Bool(closing)));
        let called = self.with_stream_property(interp, object, |interp| call_passed(interp, object, "filter", args));
        let Some(called) = called else {
            // `userfilter_filter` does not run a filter whose `$stream`
            // cannot take the stream.
            if !input.borrow().is_empty() {
                warn_unprocessed(interp);
            }
            return Err(ERR_FATAL);
        };
        // `convert_to_long`, which warns of an object.
        let to_long = |value: Value| match interp.cast(CastKind::Int, value) {
            Ok(value) => convert::to_int(&value),
            Err(unwind) => {
                userstream::keep(interp, unwind);
                0
            }
        };
        let status = match &called {
            Called::Returned(value) => to_long(value.clone()),
            Called::Missing | Called::Threw => ERR_FATAL,
        };
        if let Some(taken) = counted {
            let consumed = consumed.borrow().clone();
            *taken = usize::try_from(to_long(consumed)).unwrap_or(0);
        }
        let missing = matches!(called, Called::Missing);
        let left = input.take();
        if !left.is_empty() {
            if status == FEED_ME && !closing {
                *self.held.borrow_mut() = left;
            } else {
                warn_unprocessed(interp);
            }
        }
        // As `call_user_func` would say it, after the warning.
        if missing {
            let callable = Value::array(Array::from_values([Value::Object(object.clone()), Value::from("filter")]));
            if let Ok(Err(reason)) = interp.resolve_callable(&callable) {
                let class = String::from_utf8_lossy(&interp.class_of(object).name).into_owned();
                let reason = crate::builtin::callback_reason(&callable, &reason);
                let message = format!("Invalid callback {class}::filter, {reason}");
                // With no frame left, as at the end of the script,
                // `zend_throw_error` is a fatal error.
                let outside = interp.stack.borrow().is_empty();
                let unwind = match outside {
                    true => interp.fatal(message),
                    false => interp.error(message),
                };
                userstream::keep(interp, unwind);
            }
        }
        match status {
            PASS_ON => Ok(output.take()),
            status => Err(status),
        }
    }

    /// Which seeks a built-in filter allows on a chain, and its name in
    /// messages.
    fn seek_rule(&self, reading: bool) -> Option<(Seekable, &'static str)> {
        match &self.kind {
            Kind::Transform(state) => {
                let state = state.borrow();
                Some((state.seekable(reading), state.label()))
            }
            Kind::Convert(state) => {
                let rule = if reading { Seekable::Start } else { state.borrow().write_seekable };
                Some((rule, "convert.*"))
            }
            _ => None,
        }
    }

    /// Calls a method with the object's `stream` property set; `None` if
    /// the property cannot take the stream, as `userfilter_assign_stream`.
    fn with_stream_property<T>(&self, interp: &Interp, object: &Object, call: impl FnOnce(&Interp) -> T) -> Option<T> {
        let name = Rc::new(b"stream".to_vec());
        let declared = object.props.borrow().get_str("stream").is_some();
        let stream = self.stream.borrow().upgrade();
        if declared && let Some(stream) = stream {
            if let Err(unwind) = write_inside(interp, object, &name, Value::Resource(stream)) {
                userstream::keep(interp, unwind);
                return None;
            }
        }
        let working = interp.state::<Working>();
        working.running.set(working.running.get() + 1);
        let result = call(interp);
        working.running.set(working.running.get() - 1);
        if declared {
            let _ = write_inside(interp, object, &name, Value::Null);
        }
        Some(result)
    }

    /// The end of a filter: `onClose`.
    fn close(&self, interp: &Interp) {
        if let Some(handle) = self.handle.borrow().upgrade() {
            let old = handle.data.borrow_mut().take();
            drop(old);
        }
        if let Kind::User(object) = &self.kind {
            call_passed(interp, object, "onClose", Vec::new());
        }
    }
}

impl Stream {
    pub fn has_class_filter(&self) -> bool {
        self.filters.read.iter().chain(&self.filters.write).any(|filter| filter.is_class())
    }

    /// Also what a filter gave up as it was removed is still to be read.
    pub fn reads_filtered(&self) -> bool {
        !self.filters.read.is_empty() || !self.filters.pending.is_empty()
    }

    /// Reads from under the filters until something comes out of them or
    /// there is nothing more.
    pub fn fill_filtered(&mut self, interp: &Interp, wanted: usize) -> std::io::Result<()> {
        let wanted = wanted.min(self.chunk_size as usize);
        while self.filters.pending.len() < wanted && !self.filters.ended {
            let chain = std::mem::take(&mut self.filters.read);
            let data = self.read_unfiltered(interp, self.chunk_size as usize);
            self.filters.read = chain.clone();
            let data = data?;
            let ended = self.eof;
            self.eof = false;
            // A read that gives nothing without the end waits for more.
            let flags = match (ended, data.is_empty()) {
                (true, _) => FLAG_FLUSH_CLOSE,
                (false, true) => FLAG_FLUSH_INC,
                (false, false) => FLAG_NORMAL,
            };
            let waiting = data.is_empty() && !ended;
            self.filters.ended = ended;
            interp.state::<Working>().ended.set(ended);
            match self.run_chain(interp, &chain, data, flags, Run::Read, &mut 0) {
                Ok(out) => self.filters.pending.extend(out),
                Err(FEED_ME) => {}
                // Nothing can be read once a filter has failed.
                Err(_) => {
                    self.filters.ended = true;
                    self.filters.failed = true;
                    self.filters.pending.clear();
                    self.eof = true;
                    return Err(std::io::Error::other(""));
                }
            }
            if waiting {
                break;
            }
        }
        Ok(())
    }

    /// [`run`] with the stream's chunk size at hand for the methods.
    fn run_chain(
        &mut self,
        interp: &Interp,
        chain: &[Rc<Filter>],
        data: Vec<u8>,
        flags: i64,
        why: Run,
        taken: &mut usize,
    ) -> std::result::Result<Vec<u8>, i64> {
        let working = interp.state::<Working>();
        working.chunk_size.set(self.chunk_size);
        working.chunk_changed.set(false);
        let out = run(interp, chain, data, flags, why, taken);
        if working.chunk_changed.take() {
            self.chunk_size = working.chunk_size.get();
        }
        out
    }

    /// What a new read filter does with what had been read ahead of the
    /// script (`php_stream_filter_append_ex`); `false` if it fails on that.
    /// PHP reads a chunk at a time, so after a read it holds the rest of it.
    pub fn filter_buffered(&mut self, interp: &Interp, filter: &Rc<Filter>) -> bool {
        let read_ahead = std::mem::take(&mut self.read_ahead);
        let data = if !self.filters.pending.is_empty() {
            std::mem::take(&mut self.filters.pending)
        } else if read_ahead && self.filters.read.is_empty() {
            let data = self.read_unfiltered(interp, self.chunk_size as usize).unwrap_or_default();
            self.eof = false;
            data
        } else {
            return true;
        };
        if data.is_empty() {
            return true;
        }
        match self.run_chain(interp, std::slice::from_ref(filter), data.clone(), FLAG_NORMAL, Run::Read, &mut 0) {
            Ok(out) => self.filters.pending = out,
            Err(FEED_ME) => {}
            Err(_) => {
                self.filters.pending = data;
                return false;
            }
        }
        true
    }

    /// Takes at most `buffer` of the filtered bytes.
    pub fn take_filtered(&mut self, buffer: &mut [u8]) -> usize {
        let count = buffer.len().min(self.filters.pending.len());
        buffer[..count].copy_from_slice(&self.filters.pending[..count]);
        self.filters.pending.drain(..count);
        self.position += count as u64;
        self.eof = self.filters.ended && self.filters.pending.is_empty();
        // With the last filter gone, the stream stands where reading under
        // it came to.
        if !self.reads_filtered()
            && let Some(under) = self.filters.under.take()
        {
            self.position = under;
        }
        count
    }

    /// Writes through the write filters; all of `data` counts as written
    /// unless a filter failed.
    pub fn write_filtered(&mut self, interp: &Interp, data: &[u8]) -> std::io::Result<usize> {
        self.through_write_filters(interp, data, FLAG_NORMAL, 0, Run::Write)
    }

    /// Lets the write filters give up what they hold, as `fflush`, a seek and
    /// `fclose` do after writing.
    pub fn flush_filters(&mut self, interp: &Interp, closing: bool) {
        if !self.filters.write.is_empty() {
            let flags = if closing { FLAG_FLUSH_CLOSE } else { FLAG_FLUSH_INC };
            let _ = self.through_write_filters(interp, &[], flags, 0, Run::Write);
        }
    }

    /// Puts `data` through the write filters from number `from` on, and writes
    /// what comes out.
    fn through_write_filters(
        &mut self,
        interp: &Interp,
        data: &[u8],
        flags: i64,
        from: usize,
        why: Run,
    ) -> std::io::Result<usize> {
        interp.state::<Working>().ended.set(false);
        let chain = self.filters.write.clone();
        let mut taken = data.len();
        match self.run_chain(interp, &chain[from..], data.to_vec(), flags, why, &mut taken) {
            Ok(out) => {
                if !out.is_empty() {
                    let kept = std::mem::take(&mut self.filters.write);
                    let written = self.write(interp, &out);
                    self.filters.write = kept;
                    written?;
                }
                Ok(taken)
            }
            Err(FEED_ME) => Ok(taken),
            Err(_) => Err(std::io::Error::other("")),
        }
    }

    /// Leaves a class's `$stream` null from now on: PHP does not give it a
    /// stream that is being destroyed with its resource.
    pub fn leave_filters_unattached(&mut self) {
        for filter in self.filters.read.iter().chain(&self.filters.write) {
            *filter.stream.borrow_mut() = Weak::new();
        }
    }

    /// Flushes what the write filters hold and ends all filters.
    pub fn close_filters(&mut self, interp: &Interp) {
        self.flush_filters(interp, true);
        let filters = std::mem::take(&mut self.filters);
        for filter in filters.read.iter().chain(&filters.write) {
            filter.close(interp);
        }
    }

    /// A seek starts the filters over; `false` if a class refuses.
    pub fn seek_filters(&mut self, interp: &Interp, offset: i64, whence: i64) -> bool {
        self.flush_filters(interp, false);
        let to_start = offset == 0 && whence == 0;
        let chains = [(false, &self.filters.write), (true, &self.filters.read)];
        for (reading, filters) in chains {
            for filter in filters {
                let Some((rule, label)) = filter.seek_rule(reading) else { continue };
                let why = match rule {
                    Seekable::Never => "is never seekable",
                    Seekable::Start if !to_start => "is seekable only to start position",
                    _ => continue,
                };
                let function = interp.stack.borrow().last().map(|entry| entry.function.clone());
                let function = String::from_utf8_lossy(&function.unwrap_or_default()).into_owned();
                let _ = interp.warning(format!("{function}(): Stream filter {label} {why}"));
                return false;
            }
        }
        self.filters.under = None;
        self.filters.pending.clear();
        self.filters.ended = false;
        let chains = [(READ, self.filters.read.clone()), (WRITE, self.filters.write.clone())];
        for (chain, filters) in chains {
            for filter in filters {
                if filter.seek_rule(chain == READ).is_some_and(|(rule, _)| rule == Seekable::Start) {
                    match &filter.kind {
                        Kind::Transform(state) if !state.borrow_mut().reset() => return false,
                        Kind::Convert(state) => state.borrow_mut().reset(),
                        _ => {}
                    }
                }
                let Kind::User(object) = &filter.kind else { continue };
                let args = [offset, whence, chain].map(|v| Passed::value(Value::Int(v))).into_iter().collect();
                let called = filter.with_stream_property(interp, object, |interp| call_passed(interp, object, "seek", args));
                let refused = |called: &Called| matches!(called, Called::Returned(value) if !convert::to_bool(value));
                if called.as_ref().is_some_and(&refused) {
                    let function = interp.stack.borrow().last().map(|entry| entry.function.clone());
                    let function = String::from_utf8_lossy(&function.unwrap_or_default()).into_owned();
                    let _ = interp.warning(format!("{function}(): Stream filter seeking for user-filter failed"));
                }
                // `userfilter_seek` fails as well if `$stream` cannot be set.
                if called.is_none_or(|called| refused(&called)) {
                    return false;
                }
            }
        }
        true
    }
}

/// The class registered for `name`, or for a wildcard that covers it.
fn registered(interp: &Interp, name: &[u8]) -> Option<Str> {
    let registry = interp.state::<Registry>();
    let classes = registry.classes.borrow();
    if let Some(class) = classes.get(name) {
        return Some(class.clone());
    }
    let mut prefix = name;
    while let Some(period) = prefix.iter().rposition(|&b| b == b'.') {
        prefix = &prefix[..period];
        if let Some(class) = classes.get(&[prefix, b".*"].concat()) {
            return Some(class.clone());
        }
    }
    None
}

/// The function a warning of a filter that was not made names. In `include`,
/// once something is thrown, PHP has left that opcode and names the script.
pub(super) fn warner<'a>(interp: &Interp, function: &'a str) -> &'a str {
    let including = function.starts_with("include") || function.starts_with("require");
    if including && userstream::has_thrown(interp) { "main" } else { function }
}

/// A new filter of this name; `None` after a warning.
pub fn create(interp: &Interp, function: &str, name: &[u8], params: &Value) -> Result<Option<Rc<Filter>>> {
    let shown = String::from_utf8_lossy(name).into_owned();
    let kind = match name {
        b"string.rot13" => Some(Kind::Rot13),
        b"string.toupper" => Some(Kind::Upper),
        b"string.tolower" => Some(Kind::Lower),
        b"consumed" => Some(Kind::Consumed),
        b"dechunk" => Some(Kind::Convert(RefCell::new(Convert::dechunk()))),
        _ if name.starts_with(b"convert.iconv.") => {
            let params = match params {
                Value::Array(array) => Some(&**array),
                _ => None,
            };
            crate::ext::iconv::filter(interp, name, params)?.map(|filter| Kind::Transform(RefCell::new(filter)))
        }
        _ if name.starts_with(b"convert.") => {
            let options = match params {
                Value::Array(options) => Some(options.as_ref()),
                _ => None,
            };
            match (write_seek_mode(interp, options)?, Convert::named(&name[8..], params)) {
                (Some(mode), Some(mut made)) => {
                    made.write_seekable = mode;
                    Some(Kind::Convert(RefCell::new(made)))
                }
                _ => None,
            }
        }
        #[cfg(feature = "bz2")]
        _ if name.starts_with(b"bzip2.") => {
            crate::ext::bz2::filter(interp, name, params)?.map(|filter| Kind::Transform(RefCell::new(filter)))
        }
        #[cfg(feature = "zlib")]
        _ if name.starts_with(b"zlib.") => {
            crate::ext::zlib::filter(interp, name, params)?.map(|filter| Kind::Transform(RefCell::new(filter)))
        }
        _ => match registered(interp, name) {
            Some(_) if interp.state::<Registry>().shut_down.get() => None,
            Some(class) => user_filter(interp, &class, name, params)?.map(Kind::User),
            None => {
                interp.warning(format!("{function}(): Unable to locate filter \"{shown}\""))?;
                return Ok(None);
            }
        },
    };
    let Some(kind) = kind else {
        let function = warner(interp, function);
        interp.warning(format!("{function}(): Unable to create or locate filter \"{shown}\""))?;
        return Ok(None);
    };
    Ok(Some(Rc::new(Filter { kind, stream: RefCell::default(), handle: RefCell::default(), held: RefCell::default() })))
}

/// The object of a filter class, unless its `onCreate` refuses.
fn user_filter(interp: &Interp, class: &[u8], name: &[u8], params: &Value) -> Result<Option<Object>> {
    let Some(class) = interp.autoload_class(class)? else {
        return Ok(None);
    };
    // A class that cannot be made refuses the filter, and the caller warns
    // before what was thrown goes on, as after `object_init_ex`.
    let object = match interp.instantiate(&class) {
        Ok(object) => object,
        Err(unwind) => {
            userstream::keep(interp, unwind);
            return Ok(None);
        }
    };
    // `add_property_*` writes them as the caller would, so a class that only
    // imitates `php_user_filter` can refuse them. PHP goes on after that: the
    // filter is made, and what was thrown is raised once it is on the stream.
    let mut refused: Option<Object> = None;
    for (property, value) in [("filtername", Value::str(name)), ("params", params.clone())] {
        match interp.write_property(&object, &Rc::new(property.as_bytes().to_vec()), value) {
            Ok(()) => {}
            Err(Unwind::Throw(thrown)) => {
                if let Some(first) = refused.take() {
                    interp.chain_previous(&thrown, first);
                }
                refused = Some(thrown);
            }
            Err(other) => return Err(other),
        }
    }
    if let Some(thrown) = refused {
        userstream::keep(interp, Unwind::Throw(thrown));
        return Ok(Some(object));
    }
    let called = call_passed(interp, &object, "onCreate", Vec::new());
    userstream::raise(interp)?;
    Ok(match called {
        Called::Returned(Value::Bool(false)) => None,
        _ => Some(object),
    })
}

fn stream_get_filters(interp: &Interp, _args: &mut Args) -> Result<Value> {
    let registry = interp.state::<Registry>();
    let user = registry.classes.borrow();
    let names = BUILT_IN.iter().map(|name| Value::from(*name)).chain(user.keys().map(|name| Value::str(name.clone())));
    Ok(Value::array(Array::from_values(names.collect::<Vec<_>>())))
}

fn stream_filter_register(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = args.str(0).to_vec();
    if name.is_empty() {
        return Err(interp.value_error("stream_filter_register(): Argument #1 ($filter_name) must be a non-empty string"));
    }
    let given = args.str(1);
    let Some(class) = interp.autoload_class(&given)? else {
        let given = String::from_utf8_lossy(&given);
        return Err(interp.type_error(format!(
            "stream_filter_register(): Argument #2 ($class) must be a valid class name, \"{given}\" given"
        )));
    };
    let registry = interp.state::<Registry>();
    let taken = registry.classes.borrow().contains_key(&name) || BUILT_IN.iter().any(|b| b.as_bytes() == name.as_slice());
    if class.is_abstract || class.is_interface() {
        return Err(interp.value_error("stream_filter_register(): Argument #2 ($class) must be a concrete class"));
    }
    if !taken {
        registry.classes.borrow_mut().insert(name, class.name.clone());
    }
    Ok(Value::Bool(!taken))
}

/// Puts a filter on a stream that is already open; `Ok(None)` after a warning.
fn attach(
    interp: &Interp,
    function: &str,
    resource: &Rc<Resource>,
    chain: i64,
    name: &[u8],
    params: &Value,
    append: bool,
) -> Result<Option<Rc<Filter>>> {
    let Some(filter) = create(interp, function, name, params)? else {
        return Ok(None);
    };
    *filter.stream.borrow_mut() = Rc::downgrade(resource);
    // Before the filter runs: what it throws must not leave the stream unclosed.
    userstream::track(interp, &Value::Resource(resource.clone()));
    let added = with_stream(interp, function, "stream", Some(resource.clone()), |stream| {
        if append && chain == READ && !stream.filter_buffered(interp, &filter) {
            return false;
        }
        let filters = match chain {
            READ => &mut stream.filters.read,
            _ => &mut stream.filters.write,
        };
        match append {
            true => filters.push(filter.clone()),
            false => filters.insert(0, filter.clone()),
        }
        true
    })?;
    if !added {
        interp.warning(format!("{function}(): Filter failed to process pre-buffered data"))?;
        filter.close(interp);
        userstream::raise(interp)?;
        return Ok(None);
    }
    Ok(Some(filter))
}

fn add(interp: &Interp, args: &mut Args, append: bool) -> Result<Value> {
    let function = args.function.name.clone();
    let resource = args.resource(0);
    let mode = with_stream(interp, &function, "stream", resource.clone(), |s| s.mode.clone())?;
    let Some(resource) = resource else {
        return Ok(Value::Bool(false));
    };
    let name = args.str(1).to_vec();
    let mut chains = args.int_or(2, 0) & (READ | WRITE);
    // Without a choice, the chains the stream's mode uses.
    if chains == 0 {
        if mode.contains('r') || mode.contains('+') {
            chains |= READ;
        }
        if mode.contains(['w', '+', 'a']) {
            chains |= WRITE;
        }
    }
    let params = args.get(3);
    let mut added = None;
    for chain in [READ, WRITE] {
        if chains & chain != 0 {
            added = attach(interp, &function, &resource, chain, &name, &params, append)?;
            if added.is_none() {
                break;
            }
        }
    }
    userstream::raise(interp)?;
    Ok(added.map_or(Value::Bool(false), |filter| {
        let handle = Handle { stream: Rc::downgrade(&resource), filter: filter.clone() };
        let handle = interp.new_resource("stream filter", Box::new(handle));
        *filter.handle.borrow_mut() = Rc::downgrade(&handle);
        Value::Resource(handle)
    }))
}

fn stream_filter_append(interp: &Interp, args: &mut Args) -> Result<Value> {
    add(interp, args, true)
}

fn stream_filter_prepend(interp: &Interp, args: &mut Args) -> Result<Value> {
    add(interp, args, false)
}

fn stream_filter_remove(interp: &Interp, args: &mut Args) -> Result<Value> {
    let resource = args.resource(0);
    let found = resource.as_ref().and_then(|resource| {
        let data = resource.data.borrow();
        let handle = data.as_ref()?.downcast_ref::<Handle>()?;
        Some((handle.stream.upgrade(), handle.filter.clone()))
    });
    let Some((stream, filter)) = found else {
        return Err(interp.type_error("stream_filter_remove(): supplied resource is not a valid stream filter resource"));
    };
    if let Some(stream) = &stream
        && stream.data.try_borrow_mut().is_err()
    {
        interp.warning("stream_filter_remove(): Cannot remove filter while it is being applied")?;
        return Ok(Value::Bool(false));
    }
    if let Some(stream) = stream
        && let Ok(mut data) = stream.data.try_borrow_mut()
        && let Some(stream) = data.as_mut().and_then(|d| d.downcast_mut::<Stream>())
    {
        let same = |other: &Rc<Filter>| Rc::ptr_eq(other, &filter);
        let mut flushed = true;
        if let Some(at) = stream.filters.write.iter().position(same) {
            flushed = stream.through_write_filters(interp, &[], FLAG_FLUSH_CLOSE, at, Run::Flush).is_ok();
            if flushed {
                stream.filters.write.remove(at);
            }
        }
        if let Some(at) = stream.filters.read.iter().position(same) {
            match run(interp, &stream.filters.read[at..], Vec::new(), FLAG_FLUSH_CLOSE, Run::Flush, &mut 0) {
                Ok(out) => stream.filters.pending.extend(out),
                Err(status) => flushed = status == FEED_ME,
            }
            if flushed {
                stream.filters.read.remove(at);
            }
        }
        if !flushed {
            userstream::raise(interp)?;
            interp.warning("stream_filter_remove(): Unable to flush filter, not removing")?;
            return Ok(Value::Bool(false));
        }
        filter.close(interp);
    }
    userstream::raise(interp)?;
    if let Some(resource) = resource {
        let old = resource.data.borrow_mut().take();
        drop(old);
    }
    Ok(Value::Bool(true))
}

fn bucket(interp: &Interp, data: Vec<u8>) -> Result<Value> {
    let Some(class) = interp.autoload_class(b"StreamBucket")? else {
        return Ok(Value::Null);
    };
    let object = interp.instantiate(&class)?;
    let length = Value::Int(data.len() as i64);
    let handle = interp.new_resource("userfilter.bucket", Box::new(()));
    let handle = Value::Resource(handle);
    for (name, value) in
        [("bucket", handle), ("data", Value::str(data)), ("datalen", length.clone()), ("dataLength", length)]
    {
        interp.write_property(&object, &Rc::new(name.as_bytes().to_vec()), value)?;
    }
    Ok(Value::Object(object))
}

fn stream_bucket_new(interp: &Interp, args: &mut Args) -> Result<Value> {
    // The stream is not looked into: a filter names the one it is working on.
    if args.resource(0).is_none() {
        let given = blitz_runtime::Value::type_name(&args.get(0));
        return Err(interp.type_error(format!(
            "stream_bucket_new(): Argument #1 ($stream) must be of type resource, {given} given"
        )));
    }
    bucket(interp, args.str(1).to_vec())
}

fn brigade(interp: &Interp, args: &Args) -> Result<Rc<RefCell<Brigade>>> {
    let found = args.resource(0).and_then(|resource| {
        resource.data.borrow().as_ref()?.downcast_ref::<Rc<RefCell<Brigade>>>().cloned()
    });
    found.ok_or_else(|| {
        let function = &args.function.name;
        interp.type_error(format!("{function}(): supplied resource is not a valid {BRIGADE} resource"))
    })
}

fn stream_bucket_make_writeable(interp: &Interp, args: &mut Args) -> Result<Value> {
    let brigade = brigade(interp, args)?;
    let first = {
        let mut buckets = brigade.borrow_mut();
        (!buckets.is_empty()).then(|| buckets.remove(0))
    };
    first.map_or(Ok(Value::Null), |(_, data)| bucket(interp, data))
}

fn attach_bucket(interp: &Interp, args: &mut Args, append: bool) -> Result<Value> {
    let brigade = brigade(interp, args)?;
    let Value::Object(object) = args.get(1) else {
        return Ok(Value::Null);
    };
    // The class types it as a string.
    let data = object.props.borrow().get_str("data");
    if data.as_ref().is_none_or(|value| matches!(value, Value::Uninit)) {
        return Err(interp.error("Typed property StreamBucket::$data must not be accessed before initialization"));
    }
    let number = match object.props.borrow().get_str("bucket") {
        Some(Value::Resource(resource)) => resource.id,
        _ => 0,
    };
    let data = match data {
        Some(value) => interp.to_string(&value)?.to_vec(),
        None => Vec::new(),
    };
    let mut buckets = brigade.borrow_mut();
    // A bucket is on a brigade once: putting it again moves it.
    buckets.retain(|(id, _)| *id != number);
    match append {
        true => buckets.push((number, data)),
        false => buckets.insert(0, (number, data)),
    }
    Ok(Value::Null)
}

fn stream_bucket_append(interp: &Interp, args: &mut Args) -> Result<Value> {
    attach_bucket(interp, args, true)
}

fn stream_bucket_prepend(interp: &Interp, args: &mut Args) -> Result<Value> {
    attach_bucket(interp, args, false)
}
