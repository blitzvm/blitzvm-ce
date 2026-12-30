//! What libcurl asks of the script during a transfer.
//
// Follows the callbacks of `ext/curl/interface.c` of php-src 8.6, Copyright
// (c) The PHP Group and Contributors, Modified BSD License (see
// THIRD_PARTY_NOTICES.md).

use super::handle::{Handle, Source, Target};
use crate::call::callable::Target as Callable;
use crate::call::Passed;
use crate::control::{Result, Unwind};
use crate::ext::standard::file::{read_resource, write_resource};
use crate::interp::Interp;
use blitz_curl::Host;
use blitz_runtime::{convert, Object, Value};
use std::cell::RefCell;
use std::io::Write;
use std::rc::Rc;

/// libcurl's codes for giving a transfer up.
const WRITE_FAILED: usize = usize::MAX;
const READ_ABORT: usize = 0x1000_0000;
const READ_PAUSE: i64 = 0x1000_0001;
/// The kind of debug data that is the request's headers.
const HEADER_OUT: i32 = 2;

pub struct Calls<'a> {
    interp: &'a Interp,
    handles: Vec<(Object, Rc<Handle>)>,
    /// What a callback threw; no more are called after it.
    thrown: RefCell<Option<Unwind>>,
}

impl<'a> Calls<'a> {
    pub fn new(interp: &'a Interp, handles: Vec<(Object, Rc<Handle>)>) -> Calls<'a> {
        Calls { interp, handles, thrown: Default::default() }
    }

    /// What a callback threw goes on from the call that ran the transfer.
    pub fn finish(self) -> Result<()> {
        self.thrown.into_inner().map_or(Ok(()), Err)
    }

    fn handle(&self, id: u64) -> Option<(&Object, &Rc<Handle>)> {
        self.handles.iter().find(|(_, handle)| handle.easy.id() == id).map(|(object, handle)| (object, handle))
    }

    fn keep<T>(&self, result: Result<T>) -> Option<T> {
        result
            .map_err(|unwind| {
                self.thrown.borrow_mut().get_or_insert(unwind);
            })
            .ok()
    }

    /// Calls a callback with the handle and `arguments`.
    fn call(&self, id: u64, target: Callable, arguments: Vec<Value>) -> Option<Value> {
        if self.thrown.borrow().is_some() {
            return None;
        }
        let (object, handle) = self.handle(id)?;
        let mut passed = vec![Passed::value(Value::Object(object.clone()))];
        passed.extend(arguments.into_iter().map(Passed::value));
        let before = handle.in_callback.replace(true);
        let result = self.interp.call_target(&target, passed);
        // Letting go of the callback, which an option set meanwhile may make
        // the last hold on it, and its destructors are still part of the call.
        drop(target);
        let result = result.and_then(|value| self.interp.run_destructors().map(|()| value));
        handle.in_callback.set(before);
        let value = self.keep(result)?;
        self.keep(handle.verify(self.interp, "curl_exec"));
        Some(value)
    }

    /// Sends bytes to where the handle has them go.
    fn deliver(&self, id: u64, data: &[u8], header: bool) -> usize {
        if self.thrown.borrow().is_some() {
            return WRITE_FAILED;
        }
        let Some((_, handle)) = self.handle(id) else { return WRITE_FAILED };
        let (target, gathering) = {
            let options = handle.options.borrow();
            let target = if header { &options.header } else { &options.write };
            (target.clone(), matches!(options.write, Target::Return))
        };
        match target {
            Target::Ignore => data.len(),
            // Headers sent to the output join a gathered body.
            Target::Output if header && gathering => {
                handle.returned.borrow_mut().extend_from_slice(data);
                data.len()
            }
            Target::Output => match self.keep(self.interp.echo(data)) {
                Some(()) => data.len(),
                None => WRITE_FAILED,
            },
            Target::Return => {
                handle.returned.borrow_mut().extend_from_slice(data);
                data.len()
            }
            Target::Stream(Value::Resource(resource)) => {
                let written = write_resource(self.interp, "curl_exec", Some(resource), data);
                self.keep(written).flatten().unwrap_or(0)
            }
            Target::Stream(_) => 0,
            Target::Call(callable) => match self.call(id, callable, vec![Value::str(data)]) {
                Some(value) => convert::to_int(&value) as usize,
                None => WRITE_FAILED,
            },
        }
    }

    /// A callback whose answer is a number; `failed` when it could not give one.
    fn number(&self, id: u64, target: Option<Callable>, arguments: Vec<Value>, absent: i64, failed: i64) -> i64 {
        match target {
            None => absent,
            Some(target) => self.call(id, target, arguments).map_or(failed, |value| convert::to_int(&value)),
        }
    }

    /// A callback that has to answer with one of `allowed`.
    fn choice(&self, id: u64, target: Option<Callable>, arguments: Vec<Value>, allowed: &[i64], failed: i64, message: &str) -> i64 {
        let Some(target) = target else { return failed };
        match self.call(id, target, arguments) {
            Some(Value::Int(answer)) if allowed.contains(&answer) => answer,
            Some(value) => {
                let error = match value {
                    Value::Int(_) => self.interp.value_error(message),
                    _ => self.interp.type_error(message),
                };
                self.keep::<()>(Err(error));
                failed
            }
            None => failed,
        }
    }

    fn pick(&self, id: u64, which: impl FnOnce(&super::handle::Options) -> Option<Callable>) -> Option<Callable> {
        self.handle(id).and_then(|(_, handle)| which(&handle.options.borrow()))
    }
}

impl Host for Calls<'_> {
    fn write(&self, id: u64, data: &[u8]) -> usize {
        self.deliver(id, data, false)
    }

    fn header(&self, id: u64, data: &[u8]) -> usize {
        self.deliver(id, data, true)
    }

    fn read(&self, id: u64, buffer: &mut [u8]) -> usize {
        if self.thrown.borrow().is_some() {
            return READ_ABORT;
        }
        let Some((_, handle)) = self.handle(id) else { return READ_ABORT };
        let (source, input) = {
            let options = handle.options.borrow();
            (options.read.clone(), options.input.clone())
        };
        match source {
            Source::Stream => {
                let Some(Value::Resource(resource)) = input else { return 0 };
                match self.keep(read_resource(self.interp, "curl_exec", Some(resource), buffer.len())) {
                    Some(Some(data)) => {
                        let length = data.len().min(buffer.len());
                        buffer[..length].copy_from_slice(&data[..length]);
                        length
                    }
                    _ => READ_ABORT,
                }
            }
            Source::Call(callable) => {
                let arguments = vec![input.unwrap_or_default(), Value::Int(buffer.len() as i64)];
                match self.call(id, callable, arguments) {
                    Some(Value::String(data)) => {
                        let length = data.len().min(buffer.len());
                        buffer[..length].copy_from_slice(&data[..length]);
                        length
                    }
                    Some(Value::Int(code)) => {
                        if [0, READ_ABORT as i64, READ_PAUSE].contains(&code) {
                            return code as usize;
                        }
                        let message = "The CURLOPT_READFUNCTION callback must return a string or CURL_READFUNC_ABORT or CURL_READFUNC_PAUSE";
                        let error = self.interp.value_error(message);
                        self.keep::<()>(Err(error));
                        READ_ABORT
                    }
                    Some(_) => 0,
                    None => READ_ABORT,
                }
            }
        }
    }

    fn seek(&self, id: u64, offset: i64, origin: i32) -> i32 {
        let target = self.pick(id, |o| o.seek.clone());
        let message = "The CURLOPT_SEEKFUNCTION callback must return one of CURL_SEEKFUNC_OK, CURL_SEEKFUNC_FAIL or CURL_SEEKFUNC_CANTSEEK";
        let arguments = vec![Value::Int(offset), Value::Int(i64::from(origin))];
        self.choice(id, target, arguments, &[0, 1, 2], 2, message) as i32
    }

    fn progress(&self, id: u64, amounts: [f64; 4]) -> i32 {
        let target = self.pick(id, |o| o.progress.clone());
        let arguments = amounts.iter().map(|&a| Value::Int(a as i64)).collect();
        i32::from(self.number(id, target, arguments, 0, 1) != 0)
    }

    fn transfer_info(&self, id: u64, amounts: [i64; 4]) -> i32 {
        let target = self.pick(id, |o| o.transfer_info.clone());
        let arguments = amounts.iter().map(|&a| Value::Int(a)).collect();
        i32::from(self.number(id, target, arguments, 0, 1) != 0)
    }

    fn debug(&self, id: u64, kind: i32, data: &[u8]) {
        let Some((_, handle)) = self.handle(id) else { return };
        let (callable, header_out, stream) = {
            let options = handle.options.borrow();
            (options.debug.clone(), options.header_out, options.error_stream.clone())
        };
        if kind == HEADER_OUT && (header_out || callable.is_some()) {
            *handle.sent.borrow_mut() = Some(data.to_vec());
        }
        if let Some(callable) = callable {
            self.call(id, callable, vec![Value::Int(i64::from(kind)), Value::str(data)]);
            return;
        }
        // Verbose output, as libcurl writes it itself.
        let prefix: &[u8] = match kind {
            0 => b"* ",
            1 => b"< ",
            2 => b"> ",
            _ => return,
        };
        if header_out {
            return;
        }
        let line = [prefix, data].concat();
        match stream {
            Some(Value::Resource(resource)) => {
                let written = write_resource(self.interp, "curl_exec", Some(resource), &line);
                self.keep(written);
            }
            _ => {
                // There is nowhere to say that standard error is closed.
                let _ = std::io::stderr().write_all(&line);
            }
        }
    }

    fn matches(&self, id: u64, pattern: &[u8], name: &[u8]) -> i32 {
        let target = self.pick(id, |o| o.matches.clone());
        self.number(id, target, vec![Value::str(pattern), Value::str(name)], 2, 2) as i32
    }

    fn connected(&self, id: u64, remote: &[u8], local: &[u8], remote_port: i32, local_port: i32) -> i32 {
        let Some(target) = self.pick(id, |o| o.connected.clone()) else { return 0 };
        let message = "The CURLOPT_PREREQFUNCTION callback must return either CURL_PREREQFUNC_OK or CURL_PREREQFUNC_ABORT";
        let arguments = vec![
            Value::str(remote),
            Value::str(local),
            Value::Int(i64::from(remote_port)),
            Value::Int(i64::from(local_port)),
        ];
        self.choice(id, Some(target), arguments, &[0, 1], 1, message) as i32
    }

    fn host_key(&self, id: u64, kind: i32, key: &[u8]) -> i32 {
        let target = self.pick(id, |o| o.host_key.clone());
        let message = "The CURLOPT_SSH_HOSTKEYFUNCTION callback must return either CURLKHMATCH_OK or CURLKHMATCH_MISMATCH";
        let arguments = vec![Value::Int(i64::from(kind)), Value::str(key), Value::Int(key.len() as i64)];
        self.choice(id, target, arguments, &[0, 1], 1, message) as i32
    }
}
