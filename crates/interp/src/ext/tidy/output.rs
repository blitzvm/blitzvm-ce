//! Repairing the output: `ob_tidyhandler` and `tidy.clean_output`.

use super::{chopped, new_document};
use crate::control::Result;
use crate::interp::Interp;
use crate::output::{Buffer, Handled, HANDLER_FINAL, HANDLER_START, HANDLER_STDFLAGS};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const NAME: &[u8] = b"ob_tidyhandler";

#[derive(Default)]
struct State {
    /// `tidy.clean_output` as the handler sees it; `None` is the setting.
    clean: Cell<Option<bool>>,
}

fn clean(interp: &Interp) -> bool {
    let set = interp.state::<State>().clean.get();
    set.unwrap_or_else(|| crate::ini::parse_bool(&interp.ini.get("tidy.clean_output").unwrap_or_default()))
}

/// The handler of an output buffer. The library parses a whole document, so
/// only output that is all there at once is repaired.
struct Cleaner;

impl crate::output::Handler for Cleaner {
    fn handle(&mut self, interp: &Interp, data: &[u8], mode: i64) -> Result<Option<Handled>> {
        if !clean(interp) || mode & HANDLER_START == 0 || mode & HANDLER_FINAL == 0 {
            return Ok(None);
        }
        let mut document = new_document(interp, "ob_tidyhandler")?;
        if !document.parse(data) || !document.clean_and_repair() {
            return Ok(None);
        }
        Ok(Some(Handled { out: chopped(document.save()), immutable: false }))
    }
}

fn push(interp: &Interp, chunk_size: usize, flags: i64) {
    interp.output.buffers.borrow_mut().push(Buffer {
        data: Vec::new(),
        handler: None,
        rewriter: None,
        native: Some(Rc::new(RefCell::new(Cleaner))),
        name: NAME.to_vec(),
        chunk_size,
        flags,
    });
}

/// Whether `ob_start` of this name asks for the handler here.
pub fn is_handler(name: &[u8]) -> bool {
    name == NAME && blitz_tidy::available()
}

/// `ob_start('ob_tidyhandler')`.
pub fn start_handler(interp: &Interp, chunk_size: usize, flags: i64) -> Result<bool> {
    if chunk_size > 0 {
        interp.warning("ob_start(): Cannot use a chunk size for ob_tidyhandler")?;
        interp.notice("ob_start(): Failed to create buffer")?;
        return Ok(false);
    }
    if !clean(interp) {
        interp.state::<State>().clean.set(Some(true));
    }
    push(interp, chunk_size, flags);
    Ok(true)
}

/// At the start of a script or request.
pub(super) fn start(interp: &Interp) -> Result<()> {
    interp.state::<State>().clean.set(None);
    if clean(interp) {
        push(interp, 0, HANDLER_STDFLAGS);
    }
    Ok(())
}

/// What setting one of the settings from a script does; `false` refuses it.
pub(super) fn alter(interp: &Interp, name: &str, value: &[u8]) -> Result<bool> {
    if name == "tidy.default_config" {
        return Ok(false);
    }
    if name != "tidy.clean_output" {
        return Ok(true);
    }
    let wanted = crate::ini::parse_bool(value);
    if interp.output.started.borrow().is_some() {
        let message = match wanted {
            true => "ini_set(): Cannot enable tidy.clean_output - there has already been output",
            false => "ini_set(): Cannot change tidy.clean_output - headers already sent",
        };
        interp.warning(message)?;
        return Ok(false);
    }
    interp.state::<State>().clean.set(Some(wanted));
    let running = interp.output.buffers.borrow().iter().any(|buffer| buffer.name == NAME);
    if wanted && !running {
        push(interp, 0, HANDLER_STDFLAGS);
    }
    Ok(true)
}
