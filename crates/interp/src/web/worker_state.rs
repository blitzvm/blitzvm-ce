//! What a request of a worker script may change, as the script had it before
//! the request. The script stays loaded from one request to the next, with
//! its classes, variables and autoloaders; settings like these do not carry
//! over.

use crate::ext::standard::file::process;
use crate::ext::standard::strings::basic::locale;
use crate::ext::standard::strings::split_join;
use crate::interp::Interp;
use blitz_runtime::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;

pub(crate) struct Kept {
    umask: rustix::fs::Mode,
    folder: Option<PathBuf>,
    settings: Vec<(String, Vec<u8>)>,
    reporting: i64,
    error_handlers: Vec<(Value, i64)>,
    exception_handlers: Vec<Value>,
    locale: [&'static str; 12],
    environment: BTreeMap<Vec<u8>, Option<Vec<u8>>>,
    zone: Option<String>,
}

/// The process's file mode mask, which reading it would change.
pub(crate) fn file_mode_mask() -> rustix::fs::Mode {
    let mask = rustix::process::umask(rustix::fs::Mode::from_raw_mode(0o77));
    rustix::process::umask(mask);
    mask
}

impl Interp {
    pub(crate) fn keep_for_next_request(&self) -> Kept {
        Kept {
            umask: file_mode_mask(),
            folder: std::env::current_dir().ok(),
            settings: self.ini.all(),
            reporting: self.errors.reporting.get(),
            error_handlers: self.errors.handlers.borrow().clone(),
            exception_handlers: self.errors.exception_handlers.borrow().clone(),
            locale: locale::save(self),
            environment: process::save(self),
            zone: crate::ext::date::save_zone(self),
        }
    }

    pub(crate) fn put_back(&self, kept: Kept) {
        rustix::process::umask(kept.umask);
        if let Some(folder) = kept.folder {
            let _ = std::env::set_current_dir(folder);
        }
        for (name, value) in kept.settings {
            if self.ini.get(&name).as_ref() == Some(&value) {
                continue;
            }
            if crate::ext::session::is_setting(&name) {
                // A setting the session refuses to change back stays.
                let _ = crate::ext::session::alter(self, "ini_restore()", &name, &value);
            } else {
                self.ini.set(&name, value);
            }
        }
        self.errors.reporting.set(kept.reporting);
        let handlers = self.errors.handlers.replace(kept.error_handlers);
        let exception_handlers = self.errors.exception_handlers.replace(kept.exception_handlers);
        // Objects only the request's handlers held go here.
        drop((handlers, exception_handlers));
        self.errors.last.replace(None);
        self.errors.last_trace.replace(None);
        locale::put_back(self, kept.locale);
        process::put_back(self, kept.environment);
        crate::ext::date::put_back_zone(self, kept.zone);
        crate::ext::random::functions::unseed(self);
        split_join::forget_tokens(self);
        crate::ext::json::clear_last_error(self);
        crate::ext::pcre::clear_last_error(self);
    }
}
