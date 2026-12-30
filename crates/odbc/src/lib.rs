//! ODBC through unixODBC, loaded at run time: connections and statements that
//! own their handles and the buffers the driver writes into.

pub mod connstr;
mod constants;
mod ffi;
mod statement;

pub use constants::*;
pub use statement::{Catalog, Column, Param, Source, Statement};

use ffi::{Api, Handle, api};
use std::ffi::c_void;
use std::ptr;
use std::rc::Rc;

/// Whether unixODBC is installed.
pub fn available() -> bool {
    api().is_some()
}

/// Whether a call did what it was asked to, with or without remarks.
pub fn succeeded(code: i16) -> bool {
    code == SUCCESS || code == SUCCESS_WITH_INFO
}

/// One diagnostic record.
pub struct Diagnostic {
    pub state: String,
    pub native: i32,
    pub message: Vec<u8>,
}

/// The bytes a call wrote into `buffer`, having said their whole length.
fn written(buffer: &[u8], length: i16) -> Vec<u8> {
    let length = usize::try_from(length).unwrap_or(0);
    buffer[..length.min(buffer.len().saturating_sub(1))].to_vec()
}

/// The bytes up to the first NUL.
fn c_text(buffer: &[u8]) -> Vec<u8> {
    buffer.split(|&b| b == 0).next().unwrap_or_default().to_vec()
}

/// A text as the library reads it with SQL_NTS.
fn terminated(text: &[u8]) -> Vec<u8> {
    let mut out = c_text(text);
    out.push(0);
    out
}

/// The record `number` (from 1) of a handle.
fn record(api: &Api, kind: i16, handle: Handle, number: i16) -> Option<Diagnostic> {
    let mut state = [0u8; 6];
    let mut message = [0u8; 512];
    let (mut native, mut length) = (0i32, 0i16);
    // The buffers are as long as said.
    let code = unsafe {
        (api.SQLGetDiagRec)(
            kind,
            handle,
            number,
            state.as_mut_ptr(),
            &mut native,
            message.as_mut_ptr(),
            message.len() as i16 - 1,
            &mut length,
        )
    };
    succeeded(code).then(|| Diagnostic {
        state: String::from_utf8_lossy(&c_text(&state)).into_owned(),
        native,
        message: written(&message, length),
    })
}

/// An environment with its one connection.
pub struct Connection {
    api: &'static Api,
    env: Handle,
    dbc: Handle,
}

impl Connection {
    /// Handles not yet connected. `version` is the ODBC behaviour asked for,
    /// 2 or 3. None if the library is missing or refuses.
    pub fn new(version: usize) -> Option<Connection> {
        let api = api()?;
        let mut connection = Connection { api, env: ptr::null_mut(), dbc: ptr::null_mut() };
        // The handles are written by the calls that succeed; the version is
        // passed in place of a pointer, as the headers say.
        unsafe {
            if !succeeded((api.SQLAllocHandle)(HANDLE_ENV, ptr::null_mut(), &mut connection.env)) {
                return None;
            }
            let version = version as *mut c_void;
            if !succeeded((api.SQLSetEnvAttr)(connection.env, ATTR_ODBC_VERSION, version, 0)) {
                return None;
            }
            if !succeeded((api.SQLAllocHandle)(HANDLE_DBC, connection.env, &mut connection.dbc)) {
                return None;
            }
        }
        Some(connection)
    }

    /// Connects to a data source by name.
    pub fn connect(&self, source: &[u8], user: Option<&[u8]>, password: Option<&[u8]>) -> i16 {
        let source = terminated(source);
        let user = user.map(terminated);
        let password = password.map(terminated);
        let part = |text: &Option<Vec<u8>>| match text {
            Some(text) => (text.as_ptr(), NTS),
            None => (ptr::null(), 0),
        };
        let ((user, user_length), (password, password_length)) = (part(&user), part(&password));
        // Every text is NUL terminated or null with no length.
        unsafe {
            (self.api.SQLConnect)(self.dbc, source.as_ptr(), NTS, user, user_length, password, password_length)
        }
    }

    /// Connects by a connection string, without asking anything.
    pub fn driver_connect(&self, string: &[u8]) -> i16 {
        let string = terminated(string);
        let mut completed = [0u8; 1024];
        let mut length = 0i16;
        // The string is NUL terminated and the buffer as long as said.
        unsafe {
            (self.api.SQLDriverConnect)(
                self.dbc,
                ptr::null_mut(),
                string.as_ptr(),
                NTS,
                completed.as_mut_ptr(),
                completed.len() as i16 - 1,
                &mut length,
                DRIVER_NOPROMPT,
            )
        }
    }

    /// Sets an attribute whose value is a number.
    pub fn set_attribute(&self, attribute: i32, value: usize) -> i16 {
        // The value goes in place of the pointer and no length is read.
        unsafe { (self.api.SQLSetConnectAttr)(self.dbc, attribute, value as *mut c_void, IS_INTEGER) }
    }

    /// An attribute that is a number of up to 32 bits.
    pub fn attribute(&self, attribute: i32) -> (i16, u32) {
        let mut value = 0u64;
        // The buffer holds any of the integer attributes.
        let code = unsafe {
            (self.api.SQLGetConnectAttr)(self.dbc, attribute, (&raw mut value).cast(), 0, ptr::null_mut())
        };
        (code, value as u32)
    }

    pub fn info_text(&self, kind: u16) -> Option<Vec<u8>> {
        let mut buffer = [0u8; 256];
        let mut length = 0i16;
        // The buffer is as long as said.
        let code = unsafe {
            (self.api.SQLGetInfo)(self.dbc, kind, buffer.as_mut_ptr().cast(), buffer.len() as i16, &mut length)
        };
        succeeded(code).then(|| written(&buffer, length))
    }

    pub fn info_number(&self, kind: u16) -> Option<u32> {
        let mut value = 0u64;
        let mut length = 0i16;
        // The numbers asked for are of 16 or 32 bits and fit.
        let code = unsafe { (self.api.SQLGetInfo)(self.dbc, kind, (&raw mut value).cast(), 8, &mut length) };
        succeeded(code).then_some(value as u32)
    }

    pub fn end_transaction(&self, commit: bool) -> i16 {
        let kind = if commit { COMMIT } else { ROLLBACK };
        // The handle is the connection's own.
        unsafe { (self.api.SQLEndTran)(HANDLE_DBC, self.dbc, kind) }
    }

    /// The next data source the driver manager knows: its name and
    /// description.
    pub fn data_source(&self, direction: u16) -> (i16, Vec<u8>, Vec<u8>) {
        let (mut name, mut description) = ([0u8; 100], [0u8; 200]);
        let (mut name_length, mut description_length) = (0i16, 0i16);
        // Both buffers are as long as said.
        let code = unsafe {
            (self.api.SQLDataSources)(
                self.env,
                direction,
                name.as_mut_ptr(),
                name.len() as i16,
                &mut name_length,
                description.as_mut_ptr(),
                description.len() as i16,
                &mut description_length,
            )
        };
        (code, written(&name, name_length), written(&description, description_length))
    }

    /// The first record about what the connection did last.
    pub fn diagnostic(&self) -> Option<Diagnostic> {
        match self.dbc.is_null() {
            true => record(self.api, HANDLE_ENV, self.env, 1),
            false => record(self.api, HANDLE_DBC, self.dbc, 1),
        }
    }

    /// A new statement, or the code of the refusal.
    pub fn statement(self: &Rc<Self>) -> Result<Statement, i16> {
        let mut handle = ptr::null_mut();
        // The handle is written when the call succeeds.
        let code = unsafe { (self.api.SQLAllocHandle)(HANDLE_STMT, self.dbc, &mut handle) };
        match succeeded(code) {
            true => Ok(Statement::new(self.clone(), handle)),
            false => Err(code),
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        // The statements keep their connection alive, so none is left. A
        // handle never connected refuses the disconnection, which is harmless.
        unsafe {
            if !self.dbc.is_null() {
                if (self.api.SQLDisconnect)(self.dbc) == ERROR {
                    // A transaction left open keeps it from closing.
                    (self.api.SQLEndTran)(HANDLE_DBC, self.dbc, ROLLBACK);
                    (self.api.SQLDisconnect)(self.dbc);
                }
                (self.api.SQLFreeHandle)(HANDLE_DBC, self.dbc);
            }
            if !self.env.is_null() {
                (self.api.SQLFreeHandle)(HANDLE_ENV, self.env);
            }
        }
    }
}
