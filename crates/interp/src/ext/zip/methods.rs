//! The methods of `ZipArchive`.

use super::archive::{self, er, file_data, Archive, AFL_KEEP_EMPTY, AFL_RDONLY, FL_COMPRESSED, FL_OPEN_FILE_NOW, FL_OVERWRITE};
use super::format::{self, Data};
use super::stream;
use crate::builtin::{Args, Handler};
use crate::control::{Result, Unwind};
use crate::ext::pcre;
use crate::ext::standard::file::{basedir, glob_paths, make_directories, open_with_context, resource, Stream};
use crate::interp::Interp;
use blitz_runtime::{convert, Array, Key, Object, Value};
use std::cell::{Cell, RefCell};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::rc::Rc;

pub(super) const METHODS: &[(&str, Handler)] = &[
    ("open", open),
    ("openString", open_string),
    ("setPassword", set_password),
    ("close", close),
    ("closeString", close_string),
    ("count", count),
    ("getStatusString", get_status_string),
    ("clearError", clear_error),
    ("addEmptyDir", add_empty_dir),
    ("addFromString", add_from_string),
    ("addFile", add_file),
    ("replaceFile", replace_file),
    ("addGlob", add_glob),
    ("addPattern", add_pattern),
    ("renameIndex", |interp, args| on_index(interp, args, |a, i, args| a.rename(i, &args.str(1)))),
    ("renameName", |interp, args| on_name(interp, args, 0, |a, i, args| a.rename(i, &args.str(1)))),
    ("setArchiveComment", set_archive_comment),
    ("getArchiveComment", get_archive_comment),
    ("setArchiveFlag", set_archive_flag),
    ("getArchiveFlag", get_archive_flag),
    ("setCommentIndex", |interp, args| {
        comment_fits(interp, args)?;
        on_index(interp, args, set_comment)
    }),
    ("setCommentName", |interp, args| {
        comment_fits(interp, args)?;
        on_name(interp, args, 0, set_comment)
    }),
    ("setMtimeIndex", |interp, args| on_index(interp, args, set_mtime)),
    ("setMtimeName", |interp, args| on_name(interp, args, 0, set_mtime)),
    ("getCommentIndex", get_comment_index),
    ("getCommentName", get_comment_name),
    ("deleteIndex", |interp, args| on_index(interp, args, |a, i, _| a.delete(i))),
    ("deleteName", |interp, args| on_name(interp, args, 0, |a, i, _| a.delete(i))),
    ("statName", stat_name),
    ("statIndex", stat_index),
    ("locateName", locate_name),
    ("getNameIndex", get_name_index),
    ("unchangeArchive", unchange_archive),
    ("unchangeAll", unchange_all),
    ("unchangeIndex", |interp, args| on_index(interp, args, |a, i, _| a.unchange(i))),
    ("unchangeName", |interp, args| on_name(interp, args, 0, |a, i, _| a.unchange(i))),
    ("extractTo", extract_to),
    ("getFromName", get_from_name),
    ("getFromIndex", get_from_index),
    ("getStreamIndex", get_stream_index),
    ("getStreamName", get_stream_name),
    ("getStream", get_stream_name),
    ("setExternalAttributesName", |interp, args| on_name(interp, args, 0, set_attributes)),
    ("setExternalAttributesIndex", |interp, args| on_index(interp, args, set_attributes)),
    ("getExternalAttributesName", get_attributes_name),
    ("getExternalAttributesIndex", get_attributes_index),
    ("setCompressionName", |interp, args| {
        method_in_range(interp, args)?;
        on_name(interp, args, 0, set_compression)
    }),
    ("setCompressionIndex", |interp, args| {
        method_in_range(interp, args)?;
        on_index(interp, args, set_compression)
    }),
    ("setEncryptionName", |interp, args| on_name(interp, args, 0, set_encryption)),
    ("setEncryptionIndex", |interp, args| on_index(interp, args, set_encryption)),
    ("registerProgressCallback", register_progress_callback),
    ("registerCancelCallback", register_cancel_callback),
    ("isCompressionMethodSupported", |_, args| Ok(Value::Bool(matches!(args.int(0), -1 | 0 | 8)))),
    ("isEncryptionMethodSupported", |_, args| Ok(Value::Bool(matches!(args.int(0), 0 | 1 | 257..=259)))),
];

const CREATE: i64 = 1;
const EXCL: i64 = 2;
const CHECKCONS: i64 = 4;
const OVERWRITE: i64 = 8;
const RDONLY: i64 = 16;
/// The longest path the system takes.
const MAXPATHLEN: usize = 4096;

/// What a `ZipArchive` object holds.
pub(super) struct Zip {
    archive: Option<Archive>,
    /// Where it is written; none for one opened from a string.
    path: Option<PathBuf>,
    from_string: bool,
    last_id: i64,
    error: i64,
    system: i64,
    progress: Option<(f64, Value)>,
    cancel: Option<Value>,
    /// Set while the archive is being written, when its callbacks run.
    closing: bool,
    /// Set when the object went while streams still read the archive.
    orphaned: bool,
    /// Set when the archive is closed, for the streams taken from it.
    closed: Rc<Cell<bool>>,
}

impl Default for Zip {
    fn default() -> Zip {
        Zip {
            archive: None,
            path: None,
            from_string: false,
            last_id: -1,
            error: 0,
            system: 0,
            progress: None,
            cancel: None,
            closing: false,
            orphaned: false,
            closed: Rc::default(),
        }
    }
}

/// An archive still open when its object goes is written then. The callbacks
/// are not run for it.
impl Drop for Zip {
    fn drop(&mut self) {
        if let Some(archive) = self.archive.take() {
            let mut bytes = Vec::new();
            // Nobody is left to tell of a failure.
            let _ = store(&archive, self.path.as_deref(), self.from_string, &mut bytes);
        }
    }
}

pub(super) type State = Rc<RefCell<Zip>>;

/// The object is going. The archive is written now, or when the last stream
/// reading it is closed.
pub(super) fn release(interp: &Interp, object: &Object) -> Result<()> {
    let Some(state) = object.internal::<RefCell<Zip>>() else {
        return Ok(());
    };
    // The object holds one handle, this function another.
    if Rc::strong_count(&state) > 2 {
        state.borrow_mut().orphaned = true;
        return Ok(());
    }
    destroy(interp, &state)
}

/// A stream lets go of the archive it was taken from.
pub(super) fn let_go(interp: &Interp, state: State) -> Result<()> {
    if Rc::strong_count(&state) == 1 && state.borrow().orphaned {
        return destroy(interp, &state);
    }
    Ok(())
}

/// Writes an archive whose object is gone.
fn destroy(interp: &Interp, state: &State) -> Result<()> {
    if state.borrow().closing {
        return Ok(());
    }
    let function = match interp.shutting_down.get() {
        true => {
            interp.outside_script();
            "PHP Request Shutdown".to_string()
        }
        false => {
            let stack = interp.stack.borrow();
            let name = stack.last().map_or_else(|| "main".into(), |e| String::from_utf8_lossy(&e.function).into_owned());
            format!("{name}()")
        }
    };
    finish(interp, &format!("{function}: Cannot destroy the zip context: "), &None, state)?;
    Ok(())
}

fn state(args: &Args) -> (Option<Object>, State) {
    let object = args.this.clone();
    let existing = object.as_ref().and_then(|o| o.internal::<RefCell<Zip>>());
    let state = existing.unwrap_or_else(|| {
        let state = State::default();
        if let Some(object) = &object {
            object.set_internal(state.clone());
        }
        state
    });
    (object, state)
}

/// Writes what the object's properties show.
fn show(object: &Option<Object>, zip: &Zip) {
    let Some(object) = object else {
        return;
    };
    let (count, comment) = zip.archive.as_ref().map_or((0, Vec::new()), |a| (a.slots.len(), a.comment.clone()));
    let path = zip.path.as_ref().filter(|_| zip.archive.is_some());
    let path = path.map_or_else(Vec::new, |p| p.as_os_str().as_bytes().to_vec());
    let values = [
        ("lastId", Value::Int(zip.last_id)),
        ("status", Value::Int(zip.error)),
        ("statusSys", Value::Int(zip.system)),
        ("numFiles", Value::Int(count as i64)),
        ("filename", Value::str(path)),
        ("comment", Value::str(comment)),
    ];
    for (name, value) in values {
        object.props.borrow_mut().set_str(name, value);
    }
}

fn invalid(interp: &Interp) -> Unwind {
    interp.value_error("Invalid or uninitialized Zip object")
}

/// Runs `action` on the open archive; its error is kept and gives `false`.
fn with(
    interp: &Interp,
    args: &mut Args,
    action: impl FnOnce(&mut Zip, &Args) -> std::result::Result<Value, i64>,
) -> Result<Value> {
    let (object, state) = open_state(interp, args)?;
    let mut zip = state.borrow_mut();
    let value = action(&mut zip, args).unwrap_or_else(|error| {
        zip.error = error;
        Value::Bool(false)
    });
    show(&object, &zip);
    Ok(value)
}

fn archive(zip: &mut Zip) -> &mut Archive {
    zip.archive.as_mut().expect("an open archive")
}

/// A change to the entry at the index given first.
fn on_index(
    interp: &Interp,
    args: &mut Args,
    change: impl FnOnce(&mut Archive, i64, &Args) -> std::result::Result<(), i64>,
) -> Result<Value> {
    with(interp, args, |zip, args| change(archive(zip), args.int(0), args).map(|()| Value::Bool(true)))
}

/// A change to the entry of the name given first.
fn on_name(
    interp: &Interp,
    args: &mut Args,
    flags: i64,
    change: impl FnOnce(&mut Archive, i64, &Args) -> std::result::Result<(), i64>,
) -> Result<Value> {
    if args.str(0).is_empty() {
        let function = &args.function.name;
        let name = args.function.params.first().map_or("", |p| p.name.as_str());
        return Err(interp.value_error(format!("{function}(): Argument #1 (${name}) must not be empty")));
    }
    with(interp, args, |zip, args| {
        let archive = archive(zip);
        let index = archive.locate(&args.str(0), flags)? as i64;
        change(archive, index, args).map(|()| Value::Bool(true))
    })
}

fn must_not_be_empty(interp: &Interp, args: &Args, index: usize) -> Result<()> {
    if args.str(index).is_empty() {
        let function = &args.function.name;
        let name = args.function.params.get(index).map_or("", |p| p.name.as_str());
        let message = format!("{function}(): Argument #{} (${name}) must not be empty", index + 1);
        return Err(interp.value_error(message));
    }
    Ok(())
}

/// Reads the archive at `path` as the flags of `open` ask.
fn load(path: &Path, flags: i64) -> std::result::Result<Archive, (i64, i64)> {
    let system = |e: &std::io::Error| i64::from(e.raw_os_error().unwrap_or(0));
    let mut archive = match std::fs::metadata(path) {
        Ok(_) if flags & EXCL != 0 => return Err((er::EXISTS, 0)),
        Ok(_) if flags & OVERWRITE != 0 => Archive::truncated(),
        Ok(_) => {
            let data = std::fs::read(path).map_err(|e| (5, system(&e)))?;
            Archive::open(data).map_err(|error| (error, 0))?
        }
        Err(_) if flags & CREATE != 0 => Archive::empty(),
        Err(e) => return Err((er::NOENT, system(&e))),
    };
    prepare(&mut archive, flags).map_err(|error| (error, 0))?;
    Ok(archive)
}

/// What the flags of `open` and `openString` ask of an archive just read.
fn prepare(archive: &mut Archive, flags: i64) -> std::result::Result<(), i64> {
    if flags & CHECKCONS != 0 && !archive.source.is_empty() {
        let entries: Vec<_> = archive.slots.iter().map(|slot| slot.entry.clone()).collect();
        format::check(&archive.source, &entries, &archive.comment)?;
    }
    archive.opened_readonly = flags & RDONLY != 0;
    if archive.opened_readonly {
        archive.flags |= AFL_RDONLY;
    }
    Ok(())
}

/// What a warning about the method begins with.
fn named(args: &Args) -> String {
    format!("{}(): ", args.function.name)
}

fn not_closing(interp: &Interp, state: &State) -> Result<()> {
    if state.borrow().closing {
        return Err(interp.error("Already being closed"));
    }
    Ok(())
}

/// Closes what the object had open, before it opens something else.
fn discard(interp: &Interp, args: &Args, object: &Option<Object>, state: &State) -> Result<()> {
    not_closing(interp, state)?;
    finish(interp, &named(args), object, state)?;
    let mut zip = state.borrow_mut();
    (zip.last_id, zip.error, zip.system) = (-1, 0, 0);
    Ok(())
}

fn open(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = args.str(0);
    must_not_be_empty(interp, args, 0)?;
    // The full name is made here and only that one is used afterwards, so an
    // error handler cannot lead the archive elsewhere.
    let Some(full) = basedir::expanded(interp, &args.function.name, &name)? else {
        return Ok(Value::Bool(false));
    };
    let (object, state) = state(args);
    discard(interp, args, &object, &state)?;
    let path = PathBuf::from(std::ffi::OsString::from_vec(full));
    let mut flags = args.int(1);
    if flags & (OVERWRITE | RDONLY) == 0 && std::fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() == 0) {
        interp.deprecated("ZipArchive::open(): Using empty file as ZipArchive is deprecated")?;
        flags |= OVERWRITE;
    }
    let mut zip = state.borrow_mut();
    let value = match load(&path, flags) {
        Ok(archive) => {
            zip.archive = Some(archive);
            zip.path = Some(path);
            zip.from_string = false;
            Value::Bool(true)
        }
        Err((error, system)) => {
            (zip.error, zip.system) = (error, system);
            Value::Int(error)
        }
    };
    show(&object, &zip);
    Ok(value)
}

fn open_string(interp: &Interp, args: &mut Args) -> Result<Value> {
    let data = args.str(0).to_vec();
    let flags = args.int(1);
    let (object, state) = state(args);
    discard(interp, args, &object, &state)?;
    let mut zip = state.borrow_mut();
    let opened = match flags & EXCL != 0 && !data.is_empty() {
        true => Err(er::EXISTS),
        false => Archive::open(data).and_then(|mut archive| prepare(&mut archive, flags).map(|()| archive)),
    };
    let value = match opened {
        Ok(archive) => {
            zip.archive = Some(archive);
            zip.path = None;
            zip.from_string = true;
            Value::Bool(true)
        }
        Err(error) => {
            zip.error = error;
            Value::Int(error)
        }
    };
    show(&object, &zip);
    Ok(value)
}

/// Replaces `path` with `data`, keeping the permissions it had.
fn save(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let mut temporary = path.as_os_str().to_os_string();
    temporary.push(format!(".{}.part", std::process::id()));
    let temporary = PathBuf::from(temporary);
    let permissions = std::fs::metadata(path).map(|m| m.permissions()).ok();
    let written = std::fs::write(&temporary, data)
        .and_then(|()| permissions.map_or(Ok(()), |p| std::fs::set_permissions(&temporary, p)))
        .and_then(|()| std::fs::rename(&temporary, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    written
}

/// The callbacks of a close, and what has come of them. libzip asks to stop
/// before it starts and at each entry, and tells how far it is.
struct Callbacks {
    progress: Option<(f64, Value)>,
    cancel: Option<Value>,
    told: f64,
    cancelled: bool,
    /// What a callback threw, which is thrown on once the archive is closed.
    thrown: Option<Unwind>,
}

impl Callbacks {
    fn tell(&mut self, interp: &Interp, done: f64) {
        let Some((rate, callback)) = &self.progress else {
            return;
        };
        // The start is told, the end once, and between them what has moved on
        // by more than the rate.
        let small = done > 0.0 && (done <= self.told || (done < 1.0 && done - self.told <= *rate));
        if self.thrown.is_some() || self.cancelled || small {
            return;
        }
        self.told = done;
        self.thrown = interp.call_value(callback, vec![Value::Float(done)]).err();
    }

    fn ask(&mut self, interp: &Interp) {
        let Some(callback) = &self.cancel else {
            return;
        };
        if self.cancelled {
            return;
        }
        // Nothing is called once something is thrown, which stops the writing.
        if self.thrown.is_some() {
            self.cancelled = true;
            return;
        }
        match interp.call_value(callback, Vec::new()).and_then(|answer| cancel_answer(interp, &answer)) {
            Ok(cancel) => self.cancelled = cancel,
            Err(error) => {
                self.cancelled = true;
                self.thrown = Some(error);
            }
        }
    }
}

/// Writes the changes and closes. The bytes of an archive from a string, and
/// whether all went well; `None` when nothing was open. A warning begins with
/// `said`.
fn finish(interp: &Interp, said: &str, object: &Option<Object>, state: &State) -> Result<Option<(bool, Vec<u8>)>> {
    let (mut callbacks, entries) = {
        let mut zip = state.borrow_mut();
        let Some(archive) = &zip.archive else {
            return Ok(None);
        };
        // Nothing is written of an archive that has not changed or has nothing.
        let entries = (archive.is_changed() && !archive.is_emptied()).then(|| archive.copied());
        zip.closing = true;
        let callbacks = Callbacks {
            progress: zip.progress.take(),
            cancel: zip.cancel.take(),
            told: 0.0,
            cancelled: false,
            thrown: None,
        };
        (callbacks, entries)
    };
    if let Some(copied) = &entries {
        let part = |done: usize| done as f64 / copied.len() as f64;
        callbacks.tell(interp, 0.0);
        callbacks.ask(interp);
        for (index, &copied) in copied.iter().enumerate() {
            if index > 0 {
                callbacks.tell(interp, part(index));
            }
            callbacks.ask(interp);
            // Copying what the archive already had reports once more.
            if copied {
                callbacks.tell(interp, part(index + 1));
                callbacks.ask(interp);
            }
        }
    }
    let (written, bytes) = {
        let mut zip = state.borrow_mut();
        let Some(archive) = zip.archive.take() else {
            return Ok(None);
        };
        zip.closed.set(true);
        zip.closed = Rc::default();
        let path = zip.path.take();
        let mut bytes = Vec::new();
        let written = match callbacks.cancelled {
            true => Err((er::CANCELLED, None)),
            false => store(&archive, path.as_deref(), zip.from_string, &mut bytes),
        };
        match written {
            Ok(()) => {
                (zip.error, zip.system) = (0, 0);
                (Ok(()), bytes)
            }
            Err((error, system)) => {
                zip.error = error;
                zip.system = system.unwrap_or(0);
                let mut text = archive::message(error).to_string();
                if let Some(system) = system {
                    text = format!("{text}: {}", system_message(system));
                }
                (Err(text), bytes)
            }
        }
    };
    if entries.is_some() && !callbacks.cancelled && written.is_ok() {
        callbacks.tell(interp, 1.0);
        // Asked once more, too late to matter.
        let cancelled = callbacks.cancelled;
        callbacks.ask(interp);
        callbacks.cancelled = cancelled;
    }
    show(object, &state.borrow());
    // What a callback threw at shutdown has ended the request, without a word
    // about the archive.
    let silent = interp.shutting_down.get() && callbacks.thrown.is_some();
    let warned = match &written {
        Err(message) if !silent => interp.warning(format!("{said}{message}")),
        _ => Ok(()),
    };
    // Still being closed while the error handler runs.
    state.borrow_mut().closing = false;
    warned?;
    match callbacks.thrown {
        Some(error) => Err(error),
        None => Ok(Some((written.is_ok(), bytes))),
    }
}

/// Whether what the cancel callback returned asks to stop.
fn cancel_answer(interp: &Interp, answer: &Value) -> Result<bool> {
    let number = match answer {
        Value::Null | Value::Bool(_) | Value::Int(_) | Value::Float(_) => true,
        Value::String(text) => blitz_runtime::numeric::number_prefix(text).is_some(),
        _ => false,
    };
    // A number with something after it is taken, with a warning.
    if let Value::String(text) = answer
        && number
        && blitz_runtime::numeric::parse(text).is_none()
    {
        interp.warning("A non-numeric value encountered")?;
    }
    if !number {
        // At shutdown the error ends the request, so the value's destructor
        // is not reached.
        if let Value::Object(object) = answer
            && interp.shutting_down.get()
        {
            object.disable_destructor();
        }
        let message = format!(
            "Return value of callback provided to ZipArchive::registerCancelCallback() must be of type int, {} returned",
            answer.type_name()
        );
        return Err(interp.type_error(message));
    }
    Ok(convert::to_int(answer) != 0)
}

/// An error number of the system and the archive's own, on a failed write.
type Failure = (i64, Option<i64>);

/// Writes the archive to its file, or to `bytes` if it has none.
fn store(archive: &Archive, path: Option<&Path>, from_string: bool, bytes: &mut Vec<u8>) -> std::result::Result<(), Failure> {
    let write = || archive.write().map_err(|error| (error, archive.missing_file()));
    match path {
        None if !from_string => {}
        None if !archive.is_changed() => *bytes = archive.source.to_vec(),
        None if archive.is_emptied() && archive.flags & AFL_KEEP_EMPTY == 0 => {}
        None => *bytes = write()?,
        Some(_) if !archive.is_changed() => {}
        // An archive with nothing in it is no file, unless it is to be kept.
        Some(path) if archive.is_emptied() && archive.flags & AFL_KEEP_EMPTY == 0 => {
            let _ = std::fs::remove_file(path);
        }
        Some(path) => save(path, &write()?).map_err(|e| (er::OPEN, e.raw_os_error().map(i64::from)))?,
    }
    Ok(())
}

fn system_message(system: i64) -> String {
    let text = std::io::Error::from_raw_os_error(system as i32).to_string();
    text.split(" (os error").next().unwrap_or_default().to_string()
}

fn close(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, state) = state(args);
    not_closing(interp, &state)?;
    match finish(interp, &named(args), &object, &state)? {
        Some((written, _)) => Ok(Value::Bool(written)),
        None => Err(invalid(interp)),
    }
}

fn close_string(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, state) = state(args);
    if state.borrow().archive.is_some() && !state.borrow().from_string {
        return Err(interp.error("ZipArchive::closeString can only be called on an archive opened with ZipArchive::openString"));
    }
    not_closing(interp, &state)?;
    match finish(interp, &named(args), &object, &state)? {
        Some((true, bytes)) => Ok(Value::str(bytes)),
        Some((false, _)) => Ok(Value::Bool(false)),
        None => Err(invalid(interp)),
    }
}

fn count(interp: &Interp, args: &mut Args) -> Result<Value> {
    with(interp, args, |zip, _| Ok(Value::Int(archive(zip).slots.len() as i64)))
}

fn set_password(interp: &Interp, args: &mut Args) -> Result<Value> {
    with(interp, args, |zip, args| {
        let password = args.str(0);
        if password.is_empty() {
            return Ok(Value::Bool(false));
        }
        archive(zip).password = password.to_vec();
        Ok(Value::Bool(true))
    })
}

fn get_status_string(_: &Interp, args: &mut Args) -> Result<Value> {
    let (_, state) = state(args);
    let zip = state.borrow();
    let mut text = archive::message(zip.error).to_string();
    if zip.system != 0 {
        text = format!("{text}: {}", system_message(zip.system));
    }
    Ok(Value::str(text))
}

fn clear_error(_: &Interp, args: &mut Args) -> Result<Value> {
    let (object, state) = state(args);
    let mut zip = state.borrow_mut();
    (zip.error, zip.system) = (0, 0);
    show(&object, &zip);
    Ok(Value::Null)
}

/// Notes a new entry: its index, and no error.
fn added(zip: &mut Zip, index: usize) -> std::result::Result<Value, i64> {
    zip.last_id = index as i64;
    (zip.error, zip.system) = (0, 0);
    Ok(Value::Bool(true))
}

fn add_empty_dir(interp: &Interp, args: &mut Args) -> Result<Value> {
    with(interp, args, |zip, args| {
        let mut name = args.str(0).to_vec();
        if name.is_empty() {
            return Ok(Value::Bool(false));
        }
        if !name.ends_with(b"/") {
            name.push(b'/');
        }
        let data = Data::Bytes(Rc::default());
        let added_at = archive(zip).add(&name, data, 0, archive::now(), 0o40777, args.int(1));
        match added_at {
            Ok(index) => added(zip, index),
            Err(error) => {
                zip.last_id = -1;
                Err(error)
            }
        }
    })
}

fn add_from_string(interp: &Interp, args: &mut Args) -> Result<Value> {
    with(interp, args, |zip, args| {
        let content = Rc::new(args.str(1).to_vec());
        let size = content.len() as u64;
        let flags = args.int_or(2, FL_OVERWRITE);
        let added_at = archive(zip).add(&args.str(0), Data::Bytes(content), size, archive::now(), 0o100666, flags);
        match added_at {
            Ok(index) => added(zip, index),
            Err(error) => {
                zip.last_id = -1;
                Err(error)
            }
        }
    })
}

/// Adds the file at `path`, or puts it in place of the entry at `replace`.
/// `false` after a warning.
#[allow(clippy::too_many_arguments)]
fn put_file(
    interp: &Interp,
    function: &str,
    zip: &State,
    path: &[u8],
    name: &[u8],
    (start, length): (i64, i64),
    replace: Option<i64>,
    flags: i64,
) -> Result<bool> {
    let Some(path) = basedir::expanded(interp, function, path)? else {
        return Ok(false);
    };
    let found = file_data(basedir::Later::new(interp), &path, start, length).and_then(|(data, size, mtime, mode)| match &data {
        Data::File { path, start, length, restriction } if flags & FL_OPEN_FILE_NOW != 0 => {
            let bytes = archive::read_part(restriction, path, *start, *length).ok()?;
            Some((Data::Bytes(Rc::new(bytes)), size, mtime, mode))
        }
        _ => Some((data, size, mtime, mode)),
    });
    let Some((data, size, mtime, mode)) = found else {
        interp.warning(format!("{function}(): No such file or directory"))?;
        return Ok(false);
    };
    let mut zip = zip.borrow_mut();
    let done = match replace {
        Some(index) => archive(&mut zip).replace(index, data, size, mtime).map(|()| None),
        None => archive(&mut zip).add(name, data, size, mtime, mode, flags).map(Some),
    };
    Ok(match done {
        Ok(index) => {
            if let Some(index) = index {
                zip.last_id = index as i64;
            }
            (zip.error, zip.system) = (0, 0);
            true
        }
        Err(error) => {
            zip.error = error;
            false
        }
    })
}

/// The state of an object whose archive is open.
fn open_state(interp: &Interp, args: &Args) -> Result<(Option<Object>, State)> {
    let (object, state) = state(args);
    not_closing(interp, &state)?;
    if state.borrow().archive.is_none() {
        return Err(invalid(interp));
    }
    Ok((object, state))
}

fn add_file(interp: &Interp, args: &mut Args) -> Result<Value> {
    must_not_be_empty(interp, args, 0)?;
    let (object, state) = open_state(interp, args)?;
    let path = args.str(0);
    let name = match args.str(1) {
        name if name.is_empty() => path.clone(),
        name => name,
    };
    let part = (args.int(2), args.int(3));
    let flags = args.int_or(4, FL_OVERWRITE);
    let done = put_file(interp, &args.function.name, &state, &path, &name, part, None, flags)?;
    show(&object, &state.borrow());
    Ok(Value::Bool(done))
}

fn replace_file(interp: &Interp, args: &mut Args) -> Result<Value> {
    must_not_be_empty(interp, args, 0)?;
    if args.int(1) < 0 {
        let message = "ZipArchive::replaceFile(): Argument #2 ($index) must be greater than or equal to 0";
        return Err(interp.value_error(message));
    }
    let (object, state) = open_state(interp, args)?;
    let part = (args.int(2), args.int(3));
    let replace = Some(args.int(1));
    let done = put_file(interp, &args.function.name, &state, &args.str(0), b"", part, replace, args.int(4))?;
    show(&object, &state.borrow());
    Ok(Value::Bool(done))
}

/// What the `$options` of `addGlob` and `addPattern` ask.
#[derive(Default)]
struct Options {
    remove_all_path: bool,
    remove_path: Vec<u8>,
    add_path: Vec<u8>,
    method: Option<(i64, i64)>,
    encryption: Option<(i64, Vec<u8>)>,
    flags: Option<i64>,
}

fn options(interp: &Interp, args: &Args, array: &Array) -> Result<Options> {
    let mut options = Options::default();
    let get = |name: &str| array.get(&Key::from(name));
    let wrong = |name: &str, kind: &str, value: &Value| {
        let message = format!("Option \"{name}\" must be of type {kind}, {} given", value.type_name());
        interp.type_error(message)
    };
    if let Some(value) = get("remove_all_path") {
        let Value::Bool(all) = value else {
            return Err(wrong("remove_all_path", "bool", &value));
        };
        options.remove_all_path = all;
    }
    if let Some(value) = get("comp_method") {
        let method = convert::to_int(&value);
        let warn = |name: &str, most: i64| {
            let function = &args.function.name;
            interp.warning(format!("{function}(): Option \"{name}\" must be between 0 and {most}"))
        };
        if !(0..=i64::from(i32::MAX)).contains(&method) {
            warn("comp_method", i64::from(i32::MAX))?;
        }
        let level = get("comp_flags").map_or(0, |v| convert::to_int(&v));
        if !(0..=i64::from(u16::MAX)).contains(&level) {
            warn("comp_flags", i64::from(u16::MAX))?;
        }
        options.method = Some((method, level));
    }
    if let Some(value) = get("enc_method") {
        let password = match get("enc_password") {
            Some(Value::String(password)) => password.to_vec(),
            Some(value) => return Err(wrong("enc_password", "string", &value)),
            None => Vec::new(),
        };
        options.encryption = Some((convert::to_int(&value), password));
    }
    for (name, into) in [("remove_path", &mut options.remove_path), ("add_path", &mut options.add_path)] {
        if let Some(value) = get(name) {
            let Value::String(path) = &value else {
                return Err(wrong(name, "string", &value));
            };
            if path.is_empty() {
                return Err(interp.value_error(format!("Option \"{name}\" must not be empty")));
            }
            *into = path.to_vec();
        }
    }
    options.flags = get("flags").map(|v| convert::to_int(&v));
    Ok(options)
}

/// Adds each of the files found, as the options say.
fn add_found(interp: &Interp, args: &Args, files: Vec<Vec<u8>>, options: Options) -> Result<Value> {
    let (object, state) = open_state(interp, args)?;
    let mut found = Array::new();
    for file in files {
        let mut name = &file[..];
        if options.remove_all_path {
            name = name.rsplit(|&b| b == b'/').next().unwrap_or(name);
        } else if !options.remove_path.is_empty()
            && name.len() > options.remove_path.len()
            && let Some(rest) = name.strip_prefix(&options.remove_path[..])
        {
            name = rest.strip_prefix(b"/").unwrap_or(rest);
        }
        let length = options.add_path.len() + name.len();
        if !options.add_path.is_empty() && length > MAXPATHLEN {
            let message = format!("Entry name too long (max: {}, {length} given)", MAXPATHLEN - 1);
            interp.warning(format!("{}(): {message}", args.function.name))?;
            return Ok(Value::Bool(false));
        }
        let name = [&options.add_path[..], name].concat();
        let flags = options.flags.unwrap_or(FL_OVERWRITE);
        if !put_file(interp, &args.function.name, &state, &file, &name, (0, 0), None, flags)? {
            show(&object, &state.borrow());
            return Ok(Value::Bool(false));
        }
        let mut zip = state.borrow_mut();
        let index = zip.last_id;
        if let Ok(slot) = archive(&mut zip).change(index) {
            if let Some((method, level)) = options.method {
                slot.method = method;
                slot.level = level as u32;
            }
            slot.encryption = options.encryption.clone().filter(|e| e.0 != 0);
        }
        found.push(Value::str(file));
    }
    show(&object, &state.borrow());
    Ok(Value::Array(Rc::new(found)))
}

fn strings(value: &Value) -> Vec<Vec<u8>> {
    let Value::Array(array) = value else {
        return Vec::new();
    };
    array.values().filter_map(|v| if let Value::String(s) = v { Some(s.to_vec()) } else { None }).collect()
}

fn add_glob(interp: &Interp, args: &mut Args) -> Result<Value> {
    must_not_be_empty(interp, args, 0)?;
    let options = options(interp, args, &args.array(2))?;
    open_state(interp, args)?;
    // Unlike `glob()`, `open_basedir` is left to the adding of each file.
    let Some(found) = glob_paths(&args.str(0), args.int(1)) else {
        let message = "At least one of the passed flags is invalid or not supported on this platform";
        interp.warning(format!("{}(): {message}", args.function.name))?;
        return Ok(Value::Bool(false));
    };
    add_found(interp, args, found, options)
}

fn add_pattern(interp: &Interp, args: &mut Args) -> Result<Value> {
    must_not_be_empty(interp, args, 0)?;
    let options = options(interp, args, &args.array(2))?;
    open_state(interp, args)?;
    let directory = args.non_null(1).map_or_else(|| Value::str("."), |_| args.get(1));
    let listed = interp.call_value(&Value::str("scandir"), vec![directory.clone()])?;
    let directory = interp.to_string(&directory)?;
    if !matches!(listed, Value::Array(_)) {
        return Ok(Value::Bool(false));
    }
    let names = strings(&listed);
    if names.is_empty() {
        return Ok(Value::array(Array::new()));
    }
    let Some(pattern) = pcre::compile(interp, &args.function.name, &args.str(0))? else {
        interp.warning(format!("{}(): Invalid expression", args.function.name))?;
        return Ok(Value::Bool(false));
    };
    let mut files = Vec::new();
    for name in names {
        let path = [&directory[..], b"/", &name].concat();
        if !std::fs::metadata(std::ffi::OsStr::from_bytes(&path)).is_ok_and(|m| m.is_file()) {
            continue;
        }
        // The expression is matched against the name alone.
        if pcre::Search::new(pattern.clone(), &name, 0).next(interp).is_ok_and(|found| found.is_some()) {
            files.push(path);
        }
    }
    add_found(interp, args, files, options)
}

fn set_archive_comment(interp: &Interp, args: &mut Args) -> Result<Value> {
    if args.str(0).len() > 0xffff {
        let message = "ZipArchive::setArchiveComment(): Argument #1 ($comment) must be less than 65535 bytes";
        return Err(interp.value_error(message));
    }
    with(interp, args, |zip, args| {
        let archive = archive(zip);
        archive.writable()?;
        archive.comment = args.str(0).to_vec();
        Ok(Value::Bool(true))
    })
}

fn get_archive_comment(interp: &Interp, args: &mut Args) -> Result<Value> {
    with(interp, args, |zip, _| {
        let comment = &archive(zip).comment;
        Ok(if comment.is_empty() { Value::str("") } else { Value::str(comment.clone()) })
    })
}

fn set_archive_flag(interp: &Interp, args: &mut Args) -> Result<Value> {
    with(interp, args, |zip, args| {
        archive(zip).set_flag(args.int(0), args.int(1) != 0)?;
        Ok(Value::Bool(true))
    })
}

fn get_archive_flag(interp: &Interp, args: &mut Args) -> Result<Value> {
    with(interp, args, |zip, args| Ok(Value::Int(i64::from(archive(zip).flags & args.int(0) != 0))))
}

fn set_comment(archive: &mut Archive, index: i64, args: &Args) -> std::result::Result<(), i64> {
    let comment = args.str(1);
    if comment.len() > 0xffff {
        return Err(er::INVAL);
    }
    archive.change(index)?.entry.comment = comment.to_vec();
    Ok(())
}

fn set_mtime(archive: &mut Archive, index: i64, args: &Args) -> std::result::Result<(), i64> {
    let (time, date) = archive::dos_time(args.int(1));
    let entry = &mut archive.change(index)?.entry;
    (entry.time, entry.date) = (time, date);
    Ok(())
}

fn set_attributes(archive: &mut Archive, index: i64, args: &Args) -> std::result::Result<(), i64> {
    let (system, attributes) = (args.int(1), args.int(2));
    let entry = &mut archive.change(index)?.entry;
    entry.made_by = (system as u16) << 8 | (entry.made_by & 0xff);
    entry.external = attributes as u32;
    Ok(())
}

/// Refused before the object is looked at.
fn method_in_range(interp: &Interp, args: &Args) -> Result<()> {
    if !(-1..=i64::from(i32::MAX)).contains(&args.int(1)) {
        let function = &args.function.name;
        let message = format!("{function}(): Argument #2 ($method) must be between -1 and {}", i32::MAX);
        return Err(interp.value_error(message));
    }
    Ok(())
}

fn comment_fits(interp: &Interp, args: &Args) -> Result<()> {
    if args.str(1).len() > 0xffff {
        let function = &args.function.name;
        let message = format!("{function}(): Argument #2 ($comment) must be less than 65535 bytes");
        return Err(interp.value_error(message));
    }
    Ok(())
}

fn set_compression(archive: &mut Archive, index: i64, args: &Args) -> std::result::Result<(), i64> {
    let method = args.int(1);
    if !matches!(method, -1 | 0 | 8) {
        return Err(er::COMPNOTSUPP);
    }
    let slot = archive.change(index)?;
    slot.method = method;
    slot.level = args.int(2).clamp(0, 9) as u32;
    Ok(())
}

fn set_encryption(archive: &mut Archive, index: i64, args: &Args) -> std::result::Result<(), i64> {
    let method = args.int(1);
    let password = args.non_null(2).map_or_else(|| archive.password.clone(), |_| args.str(2).to_vec());
    match method {
        archive::EM_NONE => archive.change(index)?.encryption = Some((method, Vec::new())),
        archive::EM_PKWARE | archive::EM_AES_128..=archive::EM_AES_256 if password.is_empty() => {
            return Err(er::NOPASSWD);
        }
        archive::EM_PKWARE | archive::EM_AES_128..=archive::EM_AES_256 => {
            archive.change(index)?.encryption = Some((method, password));
        }
        _ => return Err(er::ENCRNOTSUPP),
    }
    Ok(())
}

fn comment_of(zip: &mut Zip, index: i64, flags: i64) -> std::result::Result<Value, i64> {
    Ok(Value::str(archive(zip).entry(index, flags)?.comment.clone()))
}

fn get_comment_index(interp: &Interp, args: &mut Args) -> Result<Value> {
    with(interp, args, |zip, args| comment_of(zip, args.int(0), args.int(1)))
}

fn get_comment_name(interp: &Interp, args: &mut Args) -> Result<Value> {
    must_not_be_empty(interp, args, 0)?;
    with(interp, args, |zip, args| {
        let index = archive(zip).locate(&args.str(0), 0)? as i64;
        comment_of(zip, index, args.int(1))
    })
}

fn stat(zip: &mut Zip, index: i64, flags: i64) -> std::result::Result<Value, i64> {
    let stat = archive(zip).stat(index, flags)?;
    let mut array = Array::new();
    array.set(Key::from("name"), Value::str(stat.name));
    let numbers = [
        ("index", stat.index as i64),
        ("crc", i64::from(stat.crc)),
        ("size", stat.size as i64),
        ("mtime", stat.mtime),
        ("comp_size", stat.compressed as i64),
        ("comp_method", i64::from(stat.method)),
        ("encryption_method", stat.encryption),
    ];
    for (name, number) in numbers {
        array.set(Key::from(name), Value::Int(number));
    }
    Ok(Value::Array(Rc::new(array)))
}

fn stat_index(interp: &Interp, args: &mut Args) -> Result<Value> {
    with(interp, args, |zip, args| stat(zip, args.int(0), args.int(1)))
}

fn stat_name(interp: &Interp, args: &mut Args) -> Result<Value> {
    with(interp, args, |zip, args| {
        let index = archive(zip).locate(&args.str(0), args.int(1))? as i64;
        stat(zip, index, args.int(1))
    })
}

fn locate_name(interp: &Interp, args: &mut Args) -> Result<Value> {
    with(interp, args, |zip, args| {
        let name = args.str(0);
        if name.is_empty() {
            return Ok(Value::Bool(false));
        }
        Ok(Value::Int(archive(zip).locate(&name, args.int(1))? as i64))
    })
}

fn get_name_index(interp: &Interp, args: &mut Args) -> Result<Value> {
    with(interp, args, |zip, args| Ok(Value::str(archive(zip).entry(args.int(0), args.int(1))?.name.clone())))
}

fn unchange_archive(interp: &Interp, args: &mut Args) -> Result<Value> {
    with(interp, args, |zip, _| {
        archive(zip).unchange_comment();
        Ok(Value::Bool(true))
    })
}

fn unchange_all(interp: &Interp, args: &mut Args) -> Result<Value> {
    with(interp, args, |zip, _| {
        let archive = archive(zip);
        archive.unchange_comment();
        for index in 0..archive.slots.len() {
            archive.unchange(index as i64)?;
        }
        Ok(Value::Bool(true))
    })
}

/// At most `length` bytes of an entry; zero and below mean all.
fn read(
    interp: &Interp,
    args: &mut Args,
    index: impl FnOnce(&Archive, &Args) -> std::result::Result<i64, i64>,
) -> Result<Value> {
    let (object, state) = open_state(interp, args)?;
    let read = {
        let mut zip = state.borrow_mut();
        let archive = archive(&mut zip);
        let flags = args.int(2);
        let read = index(archive, args).and_then(|i| {
            let entry = archive.entry(i, flags)?;
            let all = if flags & FL_COMPRESSED != 0 { entry.compressed } else { entry.size };
            let length = u64::try_from(args.int(1)).ok().filter(|&l| l > 0).unwrap_or(all);
            let length = usize::try_from(length).unwrap_or(usize::MAX);
            Ok((archive.contents(i, flags, None)?, length, usize::try_from(all).unwrap_or(usize::MAX)))
        });
        read.map_err(|error| zip.error = error)
    };
    show(&object, &state.borrow());
    let Ok((mut contents, length, size)) = read else {
        return Ok(Value::Bool(false));
    };
    // What is wrong shows only when the end is reached: by asking for more
    // than there is, or for all the entry says it has, after which PHP looks
    // for one byte more.
    let held = contents.data.len();
    if let Some(damage) = contents.damage
        && (length > held || (length == held && held == size))
    {
        interp.warning(format!("{}(): Cannot read entry: {damage}", args.function.name))?;
        return Ok(Value::Bool(false));
    }
    contents.data.truncate(length);
    Ok(Value::str(contents.data))
}

fn get_from_index(interp: &Interp, args: &mut Args) -> Result<Value> {
    read(interp, args, |_, args| Ok(args.int(0)))
}

fn get_from_name(interp: &Interp, args: &mut Args) -> Result<Value> {
    read(interp, args, |archive, args| archive.locate(&args.str(0), args.int(2)).map(|i| i as i64))
}

fn stream(interp: &Interp, args: &mut Args, flags: i64, index: impl FnOnce(&Archive, &Args) -> std::result::Result<i64, i64>) -> Result<Value> {
    let (object, state) = open_state(interp, args)?;
    let opened = {
        let mut zip = state.borrow_mut();
        let closed = zip.closed.clone();
        let archive = archive(&mut zip);
        let opened = index(archive, args).and_then(|i| {
            let name = archive.entry(i, flags)?.name.clone();
            stream::entry(archive, i, flags, closed, Some(state.clone()), None, &name)
        });
        opened.map_err(|error| zip.error = error)
    };
    show(&object, &state.borrow());
    Ok(opened.map_or(Value::Bool(false), |stream: Stream| resource(interp, stream)))
}

fn get_stream_index(interp: &Interp, args: &mut Args) -> Result<Value> {
    stream(interp, args, args.int(1), |_, args| Ok(args.int(0)))
}

fn get_stream_name(interp: &Interp, args: &mut Args) -> Result<Value> {
    stream(interp, args, args.int(1), |archive, args| archive.locate(&args.str(0), args.int(1)).map(|i| i as i64))
}

/// An entry's name as a path below the directory extracted to: `..` does not
/// climb out of it.
fn below(name: &[u8]) -> PathBuf {
    let mut parts: Vec<&[u8]> = Vec::new();
    for part in name.split(|&b| b == b'/') {
        match part {
            b"" | b"." => {}
            b".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    PathBuf::from(std::ffi::OsString::from_vec(parts.join(&b'/')))
}

/// Makes a directory to extract into if it is not there, as the recursive
/// `mkdir` of php_zip.c does. `false` after a warning.
fn make_missing(interp: &Interp, function: &str, path: &[u8]) -> Result<bool> {
    let found = basedir::permitted(interp, path);
    if found.is_some_and(|full| std::fs::metadata(std::ffi::OsStr::from_bytes(&full)).is_ok()) {
        return Ok(true);
    }
    Ok(match make_directories(interp, function, path, 0o777)? {
        Some(Ok(())) => true,
        Some(Err(_)) => {
            interp.warning(format!("{function}(): File exists"))?;
            false
        }
        None => false,
    })
}

/// Writes one entry below `directory`. `false` if it cannot be done.
fn extract(interp: &Interp, function: &str, zip: &State, directory: &Path, index: i64) -> Result<bool> {
    let (entry, mtime) = {
        let mut zip = zip.borrow_mut();
        let archive = archive(&mut zip);
        let Ok(stat) = archive.stat(index, 0) else {
            return Ok(false);
        };
        (stat.name, stat.mtime)
    };
    let relative = below(&entry);
    if relative.as_os_str().is_empty() {
        return Ok(false);
    }
    let target = directory.join(&relative);
    // A wrapper's address is opened as it is; its folders are its own affair.
    let wrapped = directory.as_os_str().as_bytes().windows(3).any(|w| w == b"://");
    if !wrapped {
        let folder = if entry.ends_with(b"/") { Some(target.as_path()) } else { target.parent() };
        if let Some(folder) = folder {
            let folder = folder.as_os_str().as_bytes();
            if !basedir::allowed(interp, function, folder)? || !make_missing(interp, function, folder)? {
                return Ok(false);
            }
        }
    }
    if entry.ends_with(b"/") {
        return Ok(true);
    }
    let contents = archive(&mut zip.borrow_mut()).contents(index, 0, None);
    let damage = match &contents {
        Ok(contents) => contents.damage,
        Err(error) => {
            zip.borrow_mut().error = *error;
            None
        }
    };
    if let Some(damage) = damage {
        let name = String::from_utf8_lossy(&entry).into_owned();
        interp.warning(format!("{function}(): Cannot extract \"{name}\": \"{damage}\""))?;
        return Ok(false);
    }
    let Ok(contents) = contents else {
        return Ok(false);
    };
    if wrapped {
        let path = target.as_os_str().as_bytes();
        let Some(mut stream) = open_with_context(interp, function, path, b"w+b", false, &Value::Null)? else {
            return Ok(false);
        };
        let written = stream.write(interp, &contents.data).is_ok_and(|count| count == contents.data.len());
        stream.close(interp);
        return Ok(written);
    }
    let Some(full) = basedir::checked(interp, function, target.as_os_str().as_bytes())? else {
        return Ok(false);
    };
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true);
    let written = basedir::open(interp, &full, &mut options, true).and_then(|mut file| {
        use std::io::Write;
        file.write_all(&contents.data)?;
        let time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(mtime.max(0) as u64);
        file.set_modified(time)
    });
    if let Err(error) = written {
        let text = error.to_string();
        let text = text.split(" (os error").next().unwrap_or_default();
        let shown = target.to_string_lossy().into_owned();
        interp.warning(format!("{function}({shown}): Failed to open stream: {text}"))?;
        return Ok(false);
    }
    Ok(true)
}

fn extract_to(interp: &Interp, args: &mut Args) -> Result<Value> {
    let destination = args.str(0);
    if destination.is_empty() {
        return Ok(Value::Bool(false));
    }
    let (object, state) = open_state(interp, args)?;
    let function = args.function.name.clone();
    let wrapped = destination.windows(3).any(|w| w == b"://");
    if wrapped {
        if !basedir::allowed(interp, &function, &destination)? {
            return Ok(Value::Bool(false));
        }
    } else if !make_missing(interp, &function, &destination)? {
        return Ok(Value::Bool(false));
    }
    // Every file is judged by this name with its own behind it.
    let directory = PathBuf::from(std::ffi::OsString::from_vec(destination.to_vec()));
    let names = match args.non_null(1) {
        None => None,
        Some(Value::String(name)) => Some(vec![name.to_vec()]),
        Some(array) => Some(strings(&array)),
    };
    let indexes: Option<Vec<i64>> = {
        let mut zip = state.borrow_mut();
        let archive = archive(&mut zip);
        match names {
            None => Some((0..archive.slots.len()).filter(|&i| !archive.slots[i].deleted).map(|i| i as i64).collect()),
            Some(names) => names.iter().map(|n| archive.locate(n, 0).ok().map(|i| i as i64)).collect(),
        }
    };
    let mut done = indexes.is_some();
    for index in indexes.unwrap_or_default() {
        if !extract(interp, &function, &state, &directory, index)? {
            done = false;
            break;
        }
    }
    show(&object, &state.borrow());
    Ok(Value::Bool(done))
}

fn attributes(interp: &Interp, args: &mut Args, index: impl FnOnce(&Archive, &Args) -> std::result::Result<i64, i64>) -> Result<Value> {
    let (system, value) = (args.cell(1), args.cell(2));
    with(interp, args, |zip, args| {
        let archive = archive(zip);
        let entry = archive.entry(index(archive, args)?, args.int(3))?;
        let old = system.replace(Value::Int(i64::from(entry.made_by >> 8)));
        drop(old);
        let old = value.replace(Value::Int(i64::from(entry.external)));
        drop(old);
        Ok(Value::Bool(true))
    })
}

fn get_attributes_index(interp: &Interp, args: &mut Args) -> Result<Value> {
    attributes(interp, args, |_, args| Ok(args.int(0)))
}

fn get_attributes_name(interp: &Interp, args: &mut Args) -> Result<Value> {
    must_not_be_empty(interp, args, 0)?;
    attributes(interp, args, |archive, args| archive.locate(&args.str(0), 0).map(|i| i as i64))
}

fn register_progress_callback(interp: &Interp, args: &mut Args) -> Result<Value> {
    interp.require_callable(&args.get(1))?;
    let (rate, callback) = (args.float(0), args.get(1));
    with(interp, args, |zip, _| {
        zip.progress = Some((rate, callback));
        Ok(Value::Bool(true))
    })
}

fn register_cancel_callback(interp: &Interp, args: &mut Args) -> Result<Value> {
    interp.require_callable(&args.get(0))?;
    let callback = args.get(0);
    with(interp, args, |zip, _| {
        zip.cancel = Some(callback);
        Ok(Value::Bool(true))
    })
}
