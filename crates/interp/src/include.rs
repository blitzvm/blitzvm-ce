//! Turning source files and strings into code that runs: the main script,
//! `include`, `eval`, constant expressions and the built-in PHP code.

use crate::constants::halt_offset_key;
use crate::ext::standard::file::{basedir, reason, has_wrapper, include, url_source, is_wrapped_file, user_wrapper, Included};
use crate::compile::{Diagnostic, Level};
use crate::control::{Result, Unwind};
use crate::errors::{E_COMPILE_ERROR, E_COMPILE_WARNING, E_DEPRECATED, E_PARSE, E_WARNING};
use crate::ext::phar::{names::is_phar, wrapper as phar};
use crate::interp::{Interp, StackEntry};
use blitz_runtime::{Str, Value};
use blitz_syntax::ast::{ExprKind, IncludeKind, Program, StmtKind};
use blitz_syntax::{ErrorKind, ParseError};
use std::ffi::OsStr;
use std::io::{self, Read};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::Path;
use std::rc::Rc;

/// A parsed file ready to run.
pub struct Unit {
    pub program: Program,
    pub file: Str,
    pub strict: bool,
}

pub fn os_path(path: &[u8]) -> &Path {
    Path::new(OsStr::from_bytes(path))
}

/// The absolute path of an existing file, links resolved.
pub fn real_path(path: &[u8]) -> Option<Vec<u8>> {
    std::fs::canonicalize(os_path(path)).ok().map(|p| p.as_os_str().as_bytes().to_vec())
}

/// What a script read from standard input is called.
pub const STDIN_SCRIPT: &[u8] = b"Standard input code";

/// The scheme of a path the built-in wrappers would take over the network or
/// from the path itself.
fn builtin_url_scheme(path: &[u8]) -> Option<&'static str> {
    if path.starts_with(b"data:") {
        return Some("data");
    }
    ["http", "https", "ftp", "ftps"]
        .into_iter()
        .find(|scheme| path.strip_prefix(scheme.as_bytes()).is_some_and(|rest| rest.starts_with(b"://")))
}

/// `__DIR__` of a file.
pub fn directory(file: &[u8]) -> Vec<u8> {
    if file == STDIN_SCRIPT
        && let Ok(current) = std::env::current_dir()
    {
        return current.into_os_string().into_vec();
    }
    match file.iter().rposition(|&b| b == b'/') {
        Some(0) => b"/".to_vec(),
        Some(end) => file[..end].to_vec(),
        None => b".".to_vec(),
    }
}

impl Interp {
    pub(crate) fn short_open_tag(&self) -> bool {
        self.ini.get_bool("short_open_tag")
    }

    pub fn compile(&self, source: &[u8], file: &[u8]) -> std::result::Result<Unit, ParseError> {
        let short_tags = self.short_open_tag();
        let parsed = self.compiling(|| blitz_syntax::parse_with(source, short_tags));
        let multibyte = self.ini.get_bool("zend.multibyte");
        // The offset `__halt_compiler` gives is one into the file as it is.
        let halt = parsed.as_ref().ok().and_then(halt_offset);
        let converted = if multibyte && !file.ends_with(b"eval()'d code") {
            // A script in an encoding the parser cannot read still says
            // which it is.
            let declared = parsed.as_ref().ok().and_then(declared_encoding).or_else(|| leading_declare(source));
            crate::ext::mbstring::script_source(self, declared, source)
        } else {
            None
        };
        let program = match converted {
            Some(source) => self.compiling(|| blitz_syntax::parse_with(&source, short_tags))?,
            None => parsed?,
        };
        if multibyte {
            self.check_declared_encodings(&Rc::new(file.to_vec()), &program);
        }
        let strict = declares_strict_types(&program);
        let checked = crate::compile::check(&program, file, multibyte);
        let file: Str = Rc::new(file.to_vec());
        self.report_compile_warnings(&file, &checked.warnings);
        if let Some(error) = checked.error {
            // The compile error is what is reported, whatever this gives.
            let _ = self.declare_above(&program, error.line, &file);
            return Err(error);
        }
        if strict {
            self.strict_files.borrow_mut().insert(file.to_vec());
        }
        // Each file has its own `__COMPILER_HALT_OFFSET__`, there from the start.
        if let Some(offset) = halt.or_else(|| halt_offset(&program)) {
            self.constants.borrow_mut().insert(halt_offset_key(&file), Value::Int(offset));
        }
        Ok(Unit { program, file, strict })
    }

    /// What PHP's parser warns of the encodings named by the `declare`
    /// statements a file starts with (`encoding_declaration` handling in
    /// `Zend/zend_compile.c`).
    fn check_declared_encodings(&self, file: &Str, program: &Program) {
        let mut warnings = Vec::new();
        let directives = program.statements.iter().map_while(|statement| match &statement.kind {
            StmtKind::Declare { directives, .. } => Some(directives),
            _ => None,
        });
        for directive in directives.flatten().filter(|d| d.name.name.eq_ignore_ascii_case(b"encoding")) {
            let name = match &directive.value.kind {
                ExprKind::String(name) => name.to_vec(),
                ExprKind::Int(number) => number.to_string().into_bytes(),
                ExprKind::Float(number) => self.float_to_string(*number).into_bytes(),
                // Anything else is an error the checks report.
                _ => break,
            };
            if !crate::ext::mbstring::is_encoding(&name) {
                let message = format!("Unsupported encoding [{}]", String::from_utf8_lossy(&name)).into_bytes();
                warnings.push(Diagnostic { level: Level::CompileWarning, message, line: directive.value.span.line });
            }
        }
        self.report_compile_warnings(file, &warnings);
    }

    /// Records what compiling the file warned about. It is told once the
    /// file's declarations are made, or before the error that stops it.
    fn report_compile_warnings(&self, file: &Str, warnings: &[Diagnostic]) {
        if warnings.is_empty() {
            return;
        }
        let old_file = self.file.replace(file.clone());
        let old_line = self.line.get();
        for warning in warnings {
            self.line.set(warning.line);
            let level = match warning.level {
                Level::Warning => E_WARNING,
                Level::CompileWarning => E_COMPILE_WARNING,
                Level::Deprecated => E_DEPRECATED,
            };
            self.delay_diagnostic(level, &warning.message);
        }
        *self.file.borrow_mut() = old_file;
        self.line.set(old_line);
    }

    /// Compiles the script named on the command line: an error is reported
    /// right away.
    pub fn compile_main(&self, source: &[u8], file: &[u8]) -> Result<Unit> {
        let stub = phar::compiled_source(self, file, None)?;
        let source = stub.as_deref().unwrap_or(source);
        self.compile(source, file).map_err(|error| {
            let level = match error.kind {
                ErrorKind::Parse => E_PARSE,
                ErrorKind::Compile => E_COMPILE_ERROR,
            };
            self.report_fatal_at(level, &error.message, Rc::new(file.to_vec()), error.line);
            Unwind::Exit
        })
    }

    /// Reads the script of a request or a configured file. Under
    /// `open_basedir` it has to lie inside by its resolved name, as for the
    /// plain files wrapper PHP opens it with. A script named on the command
    /// line is not read this way.
    pub fn read_script(&self, path: &[u8]) -> io::Result<Vec<u8>> {
        // EPERM
        let name = basedir::permitted(self, path).ok_or_else(|| io::Error::from_raw_os_error(1))?;
        let mut file = basedir::open(self, &name, std::fs::OpenOptions::new().read(true), false)?;
        let mut source = Vec::new();
        file.read_to_end(&mut source)?;
        Ok(source)
    }

    /// The warnings and the fatal error for a script `read_script` could not
    /// read; `shown` is the name as it was given.
    pub(crate) fn script_unopened(&self, full: &[u8], shown: &[u8], error: &io::Error) -> Result<Unwind> {
        // PHP says these where no script is running.
        *self.file.borrow_mut() = Default::default();
        self.line.set(0);
        if basedir::permitted(self, full).is_none() {
            let setting = basedir::setting(self);
            self.warning(format!(
                "Unknown: open_basedir restriction in effect. File({}) is not within the allowed path(s): ({})",
                String::from_utf8_lossy(full),
                String::from_utf8_lossy(&setting)
            ))?;
        }
        self.warning(format!("Unknown: Failed to open stream: {}", reason(error)))?;
        let include_path = self.ini.get("include_path").unwrap_or_default();
        let message = [b"Failed opening required '".as_slice(), shown, b"' (include_path='", &include_path, b"')"];
        Ok(self.fatal(message.concat()))
    }

    /// The `auto_prepend_file` or `auto_append_file`, if there is one. An
    /// `exit` in it ends the whole request.
    pub(crate) fn run_configured_file(&self, setting: &str) -> Result<()> {
        let path = self.ini.get(setting).unwrap_or_default();
        if path.is_empty() {
            return Ok(());
        }
        let full = self.resolve_include(b"", &path).unwrap_or_else(|| path.clone());
        let source = match self.read_script(&full) {
            Ok(source) => source,
            Err(error) => return Err(self.script_unopened(&full, &path, &error)?),
        };
        self.included.borrow_mut().insert(full.clone());
        let unit = self.compile_main(&source, &full)?;
        self.run_script(&unit)
    }

    pub fn is_strict_file(&self, file: &[u8]) -> bool {
        self.strict_files.borrow().contains(file)
    }

    pub fn current_file_is_strict(&self) -> bool {
        let file = self.file.borrow().clone();
        self.is_strict_file(&file)
    }

    /// Where `include` looks for a file.
    pub fn resolve_include(&self, from: &[u8], path: &[u8]) -> Option<Vec<u8>> {
        let is_file = |p: &[u8]| {
            if is_phar(p) {
                return phar::included_name(self, p);
            }
            if has_wrapper(self, p) {
                return is_wrapped_file(self, p).then(|| p.to_vec());
            }
            real_path(p).filter(|p| os_path(p).is_file())
        };
        if path.starts_with(b"/") || is_phar(path) {
            return is_file(path);
        }
        // Code in an archive looks in the archive first.
        if let Some(inside) = phar::include_relative(self, path) {
            return Some(inside);
        }
        if path.starts_with(b"./") || path.starts_with(b"../") {
            return is_file(path);
        }
        let include_path = self.ini.get("include_path").unwrap_or_default();
        let own = directory(from);
        split_include_path(&include_path)
            .into_iter()
            .chain([own.as_slice()])
            .find_map(|dir| {
                if dir == b"." {
                    return is_file(path);
                }
                let mut full = dir.to_vec();
                full.push(b'/');
                full.extend_from_slice(path);
                is_file(&full)
            })
            .or_else(|| is_file(path))
    }

    /// The word, path and compiled file of an `include` or `require`, or the
    /// value of the expression when there is nothing to run.
    pub fn included_unit(
        &self,
        from: &[u8],
        kind: IncludeKind,
        path: &[u8],
    ) -> Result<std::result::Result<(&'static str, Vec<u8>, Unit), Value>> {
        let (word, required, once) = match kind {
            IncludeKind::Include => ("include", false, false),
            IncludeKind::IncludeOnce => ("include_once", false, true),
            IncludeKind::Require => ("require", true, false),
            IncludeKind::RequireOnce => ("require_once", true, true),
        };
        if let Some(reason) = self.refused_url(word, path)? {
            return self.include_failed(word, required, path, reason).map(Err);
        }
        if let Ok(source) = url_source(self, word, path)? {
            if once && self.included.borrow().contains(path) {
                return Ok(Err(Value::Bool(true)));
            }
            let Some(source) = source else {
                return self.include_unopened(word, required, path).map(Err);
            };
            self.included.borrow_mut().insert(path.to_vec());
            let unit = self.compile(&source, path).map_err(|e| self.compile_error(e, path))?;
            return Ok(Ok((word, path.to_vec(), unit)));
        }
        // A name found along include_path may belong to a wrapper class.
        let along = Some(path)
            .filter(|path| !has_wrapper(self, path))
            .and_then(|path| self.resolve_include(from, path))
            .filter(|found| has_wrapper(self, found));
        match include(self, word, along.as_deref().unwrap_or(path), along.is_some(), once)? {
            Some(Included::Already) => return Ok(Err(Value::Bool(true))),
            Some(Included::Source(name, source)) => {
                self.included.borrow_mut().insert(name.clone());
                let unit = self.compile(&source, &name).map_err(|e| self.compile_error(e, &name))?;
                return Ok(Ok((word, name, unit)));
            }
            Some(Included::Failed(why)) => return self.include_failed(word, required, path, &why).map(Err),
            None => {}
        }
        let found = self.resolve_include(from, path);
        if once
            && let Some(full) = &found
            && self.included.borrow().contains(full)
        {
            return Ok(Err(Value::Bool(true)));
        }
        let mut reason = "No such file or directory";
        // The name the file is read by, which `open_basedir` has judged.
        let mut judged = None;
        if let Some(full) = &found
            && !is_phar(full)
        {
            judged = basedir::checked(self, word, full)?;
            if judged.is_none() {
                reason = "Operation not permitted";
            }
        }
        // An archive says itself why a file of it cannot be had.
        if let Some(url) = found.as_deref().or(Some(path)).filter(|url| is_phar(url)) {
            return match phar::include(self, url, word)? {
                Ok((source, full)) => {
                    self.included.borrow_mut().insert(full.clone());
                    let unit = self.compile(&source, &full).map_err(|e| self.compile_error(e, &full))?;
                    Ok(Ok((word, full, unit)))
                }
                Err(why) => self.include_failed(word, required, path, &why).map(Err),
            };
        }
        let source = judged.and_then(|judged| self.read_source(&judged));
        let (Some(full), Some(mut source)) = (found, source) else {
            return self.include_failed(word, required, path, reason).map(Err);
        };
        if let Some(stub) = phar::compiled_source(self, &full, Some(word))? {
            source = stub;
        }
        self.included.borrow_mut().insert(full.clone());
        let unit = self.compile(&source, &full).map_err(|e| self.compile_error(e, &full))?;
        Ok(Ok((word, full, unit)))
    }

    /// Why a URL of a built-in wrapper is not opened for code. With
    /// `allow_url_include` off a filter refuses one as well, and so does it a
    /// wrapper class registered with STREAM_IS_URL.
    fn refused_url(&self, word: &str, path: &[u8]) -> Result<Option<&'static str>> {
        let fopen = self.ini.get_bool("allow_url_fopen");
        let include = fopen && self.ini.get_bool("allow_url_include");
        if include {
            return Ok(None);
        }
        let setting = if fopen { "allow_url_include" } else { "allow_url_fopen" };
        let lower = path.to_ascii_lowercase();
        if let Some(filtered) = lower.strip_prefix(b"php://filter/") {
            let inner = filtered.windows(10).position(|w| w == b"/resource=".as_slice()).map(|at| &filtered[at + 10..]);
            let inner = inner.or_else(|| filtered.strip_prefix(b"resource="));
            let inner = inner.map(|inner| &path[path.len() - inner.len()..]);
            let refused = inner.is_some_and(|inner| {
                builtin_url_scheme(&inner.to_ascii_lowercase()).is_some() && !has_wrapper(self, inner)
                    || user_wrapper(self, inner).is_some_and(|(wrapper, _)| wrapper.is_url)
            });
            return Ok(refused.then_some("operation failed"));
        }
        let Some(scheme) = builtin_url_scheme(&lower).filter(|_| !has_wrapper(self, path)) else {
            return Ok(None);
        };
        self.warning(format!("{word}(): {scheme}:// wrapper is disabled in the server configuration by {setting}=0"))?;
        Ok(Some("no suitable wrapper could be found"))
    }

    fn read_source(&self, path: &[u8]) -> Option<Vec<u8>> {
        let mut file = basedir::open(self, path, std::fs::OpenOptions::new().read(true), false).ok()?;
        let mut source = Vec::new();
        file.read_to_end(&mut source).ok()?;
        Some(source)
    }

    fn include_failed(&self, word: &str, required: bool, path: &[u8], reason: &str) -> Result<Value> {
        let call = self.include_call(word, path);
        self.warn_in_include(word, format!("{call}: Failed to open stream: {reason}"))?;
        self.include_unopened(word, required, path)
    }

    /// The call as an `include` warning names it.
    fn include_call(&self, word: &str, path: &[u8]) -> String {
        // With `error_include_args` the path stands in the call's parentheses.
        let mut arguments = Vec::new();
        if self.ini.get_bool("error_include_args") {
            self.trace_argument(&mut arguments, &Value::str(path));
        }
        format!("{word}({})", String::from_utf8_lossy(&arguments))
    }

    /// What follows the warning that a file cannot be opened.
    fn include_unopened(&self, word: &str, required: bool, path: &[u8]) -> Result<Value> {
        let shown = String::from_utf8_lossy(path).into_owned();
        let include_path = String::from_utf8_lossy(&self.ini.get("include_path").unwrap_or_default()).into_owned();
        let call = self.include_call(word, path);
        if required {
            return Err(self.error(format!("Failed opening required '{shown}' (include_path='{include_path}')")));
        }
        self.warn_in_include(word, format!("{call}: Failed opening '{shown}' for inclusion (include_path='{include_path}')"))?;
        Ok(Value::Bool(false))
    }

    /// A warning of `include`, which an error handler's backtrace shows as a
    /// call.
    fn warn_in_include(&self, word: &str, message: String) -> Result<()> {
        let (file, line) = self.location();
        self.stack.borrow_mut().push(StackEntry {
            function: Rc::new(word.as_bytes().to_vec()),
            class: None,
            object: None,
            args: Vec::new(),
            named_args: Vec::new(),
            sensitive: None,
            secret: 0,
            file,
            line,
            internal: false,
            inlined: false,
        });
        let warned = self.warning(message);
        self.stack.borrow_mut().pop();
        warned
    }

    /// A syntax error in included or evaluated code is thrown.
    pub fn compile_error(&self, error: ParseError, file: &[u8]) -> Unwind {
        let class = match error.kind {
            ErrorKind::Parse => "ParseError",
            ErrorKind::Compile => {
                self.report_fatal_at(E_COMPILE_ERROR, &error.message, Rc::new(file.to_vec()), error.line);
                return Unwind::Exit;
            }
        };
        let thrown = self.throw_new(class, &error.message);
        if let Unwind::Throw(object) = &thrown {
            self.set_throwable_property(object, "file", Value::str(file));
            self.set_throwable_property(object, "line", Value::Int(i64::from(error.line)));
        }
        thrown
    }

    pub fn eval_unit(&self, code: &[u8]) -> Result<Unit> {
        let (file, line) = self.location();
        let mut name = file.to_vec();
        name.extend_from_slice(format!("({line}) : eval()'d code").as_bytes());
        let mut source = b"<?php ".to_vec();
        source.extend_from_slice(code);
        self.compile(&source, &name).map_err(|e| self.compile_error(e, &name))
    }

    /// Declares the classes and functions written in PHP.
    pub fn load_prelude(&self) -> Result<()> {
        for source in crate::ext::preludes() {
            self.evaluate_source(source.as_bytes())?;
        }
        Ok(())
    }
}

/// The directories of `include_path`; the colon of "name://" does not end
/// one.
pub fn split_include_path(path: &[u8]) -> Vec<&[u8]> {
    let mut parts = Vec::new();
    let mut start = 0;
    for (at, &b) in path.iter().enumerate() {
        let name = &path[start..at];
        let of_url = path[at + 1..].starts_with(b"//")
            && name.len() > 1
            && name.iter().all(|&c| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'-' | b'.'));
        if b == b':' && !of_url {
            parts.push(name);
            start = at + 1;
        }
    }
    parts.push(&path[start..]);
    parts
}

fn halt_offset(program: &Program) -> Option<i64> {
    program.statements.iter().find_map(|statement| match statement.kind {
        StmtKind::HaltCompiler(offset) => Some(offset as i64),
        _ => None,
    })
}

/// The encoding a `declare` at the start of the file names.
fn declared_encoding(program: &Program) -> Option<&[u8]> {
    let StmtKind::Declare { directives, .. } = &program.statements.first()?.kind else {
        return None;
    };
    let directive = directives.iter().find(|d| d.name.name.eq_ignore_ascii_case(b"encoding"))?;
    match &directive.value.kind {
        blitz_syntax::ast::ExprKind::String(name) => Some(name),
        _ => None,
    }
}

/// The encoding named by a `declare(encoding='...')` right after the opening
/// tag, read from the bytes.
fn leading_declare(source: &[u8]) -> Option<&[u8]> {
    fn skip(mut rest: &[u8]) -> &[u8] {
        loop {
            rest = rest.trim_ascii_start();
            if rest.starts_with(b"/*") {
                let end = rest.windows(2).skip(2).position(|two| two == b"*/").map_or(rest.len(), |at| at + 4);
                rest = &rest[end..];
            } else if rest.starts_with(b"//") || rest.starts_with(b"#") {
                let end = rest.iter().position(|&b| b == b'\n').unwrap_or(rest.len());
                rest = &rest[end..];
            } else {
                return rest;
            }
        }
    }
    let open = source.windows(5).position(|tag| tag.eq_ignore_ascii_case(b"<?php"))?;
    let mut rest = &source[open + 5..];
    for word in [b"declare".as_slice(), b"(", b"encoding", b"="] {
        rest = skip(rest);
        if !rest.get(..word.len())?.eq_ignore_ascii_case(word) {
            return None;
        }
        rest = &rest[word.len()..];
    }
    let (&quote, rest) = skip(rest).split_first()?;
    let end = rest.iter().position(|&b| b == quote)?;
    matches!(quote, b'\'' | b'"').then(|| &rest[..end])
}

fn declares_strict_types(program: &Program) -> bool {
    program.statements.iter().any(|s| match &s.kind {
        StmtKind::Declare { directives, .. } => directives.iter().any(|d| {
            d.name.name.eq_ignore_ascii_case(b"strict_types")
                && matches!(d.value.kind, blitz_syntax::ast::ExprKind::Int(1))
        }),
        _ => false,
    })
}
