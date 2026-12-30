//! The state of one run of a script, and how it starts and ends.
//!
//! Everything that changes is behind a `Cell` or `RefCell`, so that the
//! methods take `&self` and a generator (running on its own stack) can share
//! the interpreter. No borrow is held while PHP code runs.

use crate::call::Function;
use crate::class::Class;
use crate::control::{Result, Unwind};
use crate::errors::{E_COMPILE_ERROR, ErrorState, E_ERROR};
use crate::frame::Vars;
use crate::ini::Ini;
use crate::output::Output;
use crate::web::Sapi;
use blitz_runtime::object::{ObjectStore, WeakObject};
use blitz_runtime::{Resource, Array, Object, Slot, Str, Value};
use indexmap::{IndexMap, IndexSet};
use std::io::Read;
use std::cell::{Cell as Flag, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

/// The file name of the built-in classes and functions written in PHP.
pub const PRELUDE_FILE: &[u8] = b"[prelude]";

/// The calls in progress, for traces and messages.
pub struct StackEntry {
    pub function: Str,
    /// The class of a method, and whether the call was `::`.
    pub class: Option<(Str, bool)>,
    /// Which entry of the function table or class is running.
    pub object: Option<Object>,
    pub args: Vec<Slot>,
    /// Named arguments collected by a variadic parameter.
    pub named_args: Vec<(Str, Value)>,
    /// Where the call was made; empty when an internal function made it.
    pub file: Str,
    pub line: u32,
    /// The function called, if it has `#[SensitiveParameter]` parameters,
    /// whose arguments a trace wraps.
    pub sensitive: Option<Rc<Function>>,
    /// The sensitive parameters of a built-in function, as `Builtin::secret`.
    pub secret: u32,
    /// A built-in function.
    pub internal: bool,
    /// A `call_user_func` compiled into the call it makes: not a frame a
    /// script can see.
    pub inlined: bool,
}

/// How the command line asked for the script to be run.
pub struct Options {
    pub ini: Vec<(String, Vec<u8>)>,
    /// The script and its arguments, for `$argv`.
    pub args: Vec<Vec<u8>>,
    /// What kind of server runs the script.
    pub sapi: Sapi,
}

pub struct Interp {
    pub sapi: Sapi,
    pub web: crate::web::Web,
    pub self_ref: Weak<Interp>,
    /// The built-in function about to be called is `inlined`.
    pub inline_next: Flag<bool>,
    /// The value of the built-in function about to be called is not used.
    pub discard_next: Flag<bool>,
    pub ini: Ini,
    pub output: Output,
    pub errors: ErrorState,
    /// The class the last static built-in method was called on.
    pub called_class: Flag<Option<usize>>,
    /// Standard output is gone.
    pub aborted: Flag<bool>,
    pub exit_status: Flag<i32>,
    /// Where execution is, for messages.
    pub line: Flag<u32>,
    pub file: RefCell<Str>,
    pub stack: RefCell<Vec<StackEntry>>,
    /// The fibers running now, the innermost last.
    pub fibers: RefCell<Vec<Object>>,
    pub limits: crate::limits::Limits,
    /// Keyed by lower-case name.
    pub functions: RefCell<IndexMap<Vec<u8>, Rc<Function>>>,
    /// Indexed by class number; `class_names` maps lower-case names to it.
    pub classes: RefCell<Vec<Rc<Class>>>,
    pub class_names: RefCell<IndexMap<Vec<u8>, usize>>,
    /// Keyed by name, with the namespace part lower-case.
    pub constants: RefCell<IndexMap<Vec<u8>, Value>>,
    pub globals: Vars,
    /// Counts the changes `$GLOBALS` made to which storage a global name
    /// has, so that the script's own code takes them up.
    pub globals_changes: Flag<u64>,
    /// Names a `global` statement has bound. PHP's entry for such a name is a
    /// reference for good, which the end of the script does not take apart
    /// before the other objects (`zval_call_destructor`).
    pub referenced_globals: RefCell<std::collections::HashSet<Vec<u8>>>,
    pub shutdown_functions: RefCell<Vec<(Value, Vec<Value>)>>,
    /// Each with the object it was registered as, when it was given as one.
    pub reflection_told: RefCell<crate::ext::reflection::Told>,
    pub autoloaders: RefCell<Vec<(crate::call::callable::Target, Option<Object>)>>,
    /// Classes being autoloaded now, lower-case.
    pub autoloading: RefCell<Vec<Vec<u8>>>,
    pub included: RefCell<IndexSet<Vec<u8>>>,
    /// The file the command line or the request asks for, whatever runs
    /// before it (SG(request_info).path_translated). Without a file it has
    /// the name the command line gives standard input.
    pub path_translated: RefCell<Vec<u8>>,
    /// Objects with a destructor, for the end of the script.
    pub destructible: RefCell<Vec<WeakObject>>,
    pub gc: crate::gc::Collector,
    pub(crate) typed_references: crate::typed_references::TypedReferences,
    /// Object numbers and the destructor queue.
    pub objects: Rc<ObjectStore>,
    /// The next value for a new resource.
    pub next_resource: Flag<i64>,
    /// The resources made so far, for `get_resources`.
    pub resources: RefCell<Vec<std::rc::Weak<Resource>>>,
    /// State that only one extension looks at, kept by type.
    pub extension_state: RefCell<HashMap<std::any::TypeId, Rc<dyn std::any::Any>>>,
    /// Set when `zend_test.observer.enabled` is on.
    #[cfg(feature = "zend_test")]
    pub(crate) observer: std::cell::OnceCell<crate::ext::zend_test::observer::Observer>,
    pub args: Vec<Vec<u8>>,
    /// The classes of `new class` expressions, by file and position.
    pub anonymous_classes: RefCell<HashMap<(usize, u32), (Str, usize)>>,
    /// A static closure that captures nothing is one object for each called
    /// class. The code is held so that its address stays its own.
    /// Set while signal handlers run, which may not switch fibers.
    pub fibers_blocked: Flag<bool>,
    /// Shared with each started fiber, to count the ones that hold a stack.
    pub(crate) fiber_stacks: std::rc::Rc<()>,
    pub static_closures: RefCell<HashMap<(usize, Option<usize>), (Rc<blitz_compiler::bytecode::Function>, Value)>>,
    /// The machine's code of functions and methods, by their declaration.
    pub compiled: RefCell<HashMap<usize, crate::machine::CompiledCode>>,
    /// Properties whose magic method or hook is running: object number, name
    /// and which.
    pub property_guards: RefCell<std::collections::HashSet<(u32, Vec<u8>, u8)>>,
    /// The class, `$this` and called class of the running code, for
    /// built-in functions.
    pub scope: RefCell<(Option<usize>, Option<Object>, Option<usize>)>,
    pub builtins: IndexMap<Vec<u8>, Rc<crate::builtin::Builtin>>,
    /// Methods of built-in classes implemented in Rust, by `Class::name`.
    pub native_methods: IndexMap<String, Rc<crate::builtin::Builtin>>,
    /// Files with `declare(strict_types=1)`.
    pub strict_files: RefCell<std::collections::HashSet<Vec<u8>>>,
    /// Objects being cloned and the readonly properties already rewritten.
    pub cloning: RefCell<Vec<(u32, Vec<Vec<u8>>)>>,
    /// The classes being declared now: lowercase name and the parent named.
    pub declaring: RefCell<Vec<(Vec<u8>, Option<Vec<u8>>)>>,
    /// Overrides still to be judged, of classes being declared.
    pub(crate) variance: RefCell<Vec<Rc<crate::class::Obligation>>>,
    /// What compiling and linking reported that the script has not been told
    /// yet: level, message, file and line (EG(errors) in PHP).
    pub(crate) delayed_diagnostics: RefCell<Vec<(i64, Vec<u8>, Str, u32)>>,
    /// What `opcache.preload` did, and is doing.
    pub(crate) preloading: RefCell<crate::machine::Preload>,
    /// Set while the classes of a file being entered are declared.
    pub(crate) hoisting: Flag<bool>,
    /// Set once the end of the script has started.
    pub shutting_down: Flag<bool>,
}

impl Interp {
    pub fn new(options: Options) -> Rc<Interp> {
        let interp = Rc::new_cyclic(|self_ref| Interp {
            sapi: options.sapi,
            web: Default::default(),
            inline_next: Flag::new(false),
            discard_next: Flag::new(false),
            self_ref: self_ref.clone(),
            ini: Ini::new(options.sapi, &options.ini),
            output: Output::default(),
            errors: ErrorState::default(),
            called_class: Flag::new(None),
            aborted: Flag::new(false),
            exit_status: Flag::new(0),
            line: Flag::new(0),
            file: RefCell::new(Rc::new(Vec::new())),
            stack: RefCell::default(),
            fibers: RefCell::default(),
            limits: Default::default(),
            functions: RefCell::default(),
            reflection_told: RefCell::default(),
            classes: RefCell::default(),
            class_names: RefCell::default(),
            constants: RefCell::default(),
            globals: Vars::default(),
            globals_changes: Flag::new(0),
            referenced_globals: RefCell::default(),
            shutdown_functions: RefCell::default(),
            autoloaders: RefCell::default(),
            autoloading: RefCell::default(),
            included: RefCell::default(),
            path_translated: RefCell::new(crate::include::STDIN_SCRIPT.to_vec()),
            destructible: RefCell::default(),
            gc: Default::default(),
            typed_references: Default::default(),
            objects: Rc::default(),
            next_resource: Flag::new(4),
            resources: RefCell::default(),
            extension_state: RefCell::default(),
            #[cfg(feature = "zend_test")]
            observer: Default::default(),
            args: options.args,
            anonymous_classes: RefCell::default(),
            static_closures: RefCell::default(),
            fibers_blocked: Default::default(),
            fiber_stacks: Default::default(),
            compiled: RefCell::default(),
            property_guards: RefCell::default(),
            cloning: RefCell::default(),
            declaring: RefCell::default(),
            variance: RefCell::default(),
            delayed_diagnostics: RefCell::default(),
            hoisting: Flag::default(),
            preloading: RefCell::default(),
            strict_files: RefCell::default(),
            scope: RefCell::default(),
            builtins: enabled_functions(options.sapi, &Ini::new(options.sapi, &options.ini)),
            native_methods: crate::ext::methods(),
            shutting_down: Flag::new(false),
        });
        interp.errors.init(&interp.ini);
        crate::constants::define_all(&interp);
        interp
    }

    /// The state of type `T` belonging to one extension.
    pub fn new_resource(&self, kind: &'static str, data: Box<dyn std::any::Any>) -> Rc<Resource> {
        let id = self.next_resource.get();
        self.next_resource.set(id + 1);
        let resource = Rc::new(Resource { id, kind, data: RefCell::new(Some(data)) });
        let mut resources = self.resources.borrow_mut();
        // A weak handle keeps a dead resource's memory: let go of the latest
        // ones at once, and of the others before the list would grow.
        while resources.last().is_some_and(|r| r.strong_count() == 0) {
            resources.pop();
        }
        if resources.len() == resources.capacity() {
            resources.retain(|r| r.strong_count() > 0);
        }
        resources.push(Rc::downgrade(&resource));
        drop(resources);
        resource
    }

    pub fn state<T: Default + 'static>(&self) -> Rc<T> {
        // PHP's extensions keep this in static memory, which the script's
        // usage does not include.
        let entry = self.keeping(|| {
            self.extension_state
                .borrow_mut()
                .entry(std::any::TypeId::of::<T>())
                .or_insert_with(|| Rc::new(T::default()))
                .clone()
        });
        entry.downcast::<T>().expect("state is stored by its type")
    }

    /// The class, `$this` and called class of the running code.
    pub fn calling_scope(&self) -> (Option<usize>, Option<Object>, Option<usize>) {
        self.scope.borrow().clone()
    }

    /// Runs a script file from start to end and returns the exit status.
    pub fn run_file(&self, path: &[u8]) -> i32 {
        let ran = self.run_main(path);
        self.finish(ran);
        self.exit_status.get()
    }

    /// Runs a script read from standard input. Returns the exit status.
    pub fn run_stdin(&self) -> i32 {
        let ran = self.run_piped();
        self.finish(ran);
        self.exit_status.get()
    }

    /// Runs the code of `-r`, which has no opening tag.
    pub fn run_code(&self, code: &[u8]) -> i32 {
        let ran = self.run_given(code);
        self.finish(ran);
        self.exit_status.get()
    }

    fn run_given(&self, code: &[u8]) -> Result<()> {
        const NAME: &[u8] = b"Command line code";
        self.start()?;
        self.preload()?;
        self.init_globals(crate::include::STDIN_SCRIPT);
        crate::ext::optional::start_request(self)?;
        let unit = self.compile_main(&[b"<?php ", code].concat(), NAME)?;
        self.run_script(&unit)
    }

    pub(crate) fn start(&self) -> Result<()> {
        self.load_prelude()?;
        self.count_memory_from_here();
        *self.file.borrow_mut() = Rc::new(b"Unknown".to_vec());
        self.read_error_level()?;
        self.check_retired_settings()?;
        crate::ext::standard::assert::check_settings(self)?;
        crate::ext::mbstring::check_given_settings(self)?;
        crate::ext::date::check_setting(self)
    }

    /// What PHP says before the script of settings it was started with that
    /// are on their way out; one it no longer has ends the run.
    fn check_retired_settings(&self) -> Result<()> {
        let given = |name: &str| self.ini.configured(name);
        let on = |name: &str| given(name).is_some_and(|value| crate::ini::parse_bool(&value));
        if let Some((limit, most)) = self.ini.lowered_limit {
            self.warning(format!(
                "Failed to set memory_limit to {limit} bytes. Setting to max_memory_limit instead (currently: {most} bytes)"
            ))?;
        }
        // `zend_disable_function` keeps what the engine cannot do without.
        let disabled = given("disable_functions").unwrap_or_default();
        for name in disabled.split(|&b| b == b',' || b == b' ') {
            if matches!(name, b"exit" | b"die" | b"clone") {
                self.warning(format!("Cannot disable function {}()", String::from_utf8_lossy(name)))?;
            }
        }
        if given("report_memleaks").is_some_and(|value| !crate::ini::parse_bool(&value)) {
            self.deprecated("PHP Startup: Directive 'report_memleaks' is deprecated")?;
        }
        if given("filter.default").is_some_and(|value| value != b"unsafe_raw") {
            self.deprecated("The filter.default ini setting is deprecated")?;
        }
        if on("auto_detect_line_endings") {
            self.deprecated("auto_detect_line_endings is deprecated")?;
        }
        if on("allow_url_include") {
            self.deprecated("Directive 'allow_url_include' is deprecated")?;
        }
        const REMOVED: [&str; 18] = [
            "allow_call_time_pass_reference",
            "asp_tags",
            "define_syslog_variables",
            "highlight.bg",
            "magic_quotes_gpc",
            "magic_quotes_runtime",
            "magic_quotes_sybase",
            "register_globals",
            "register_long_arrays",
            "safe_mode",
            "safe_mode_gid",
            "safe_mode_include_dir",
            "safe_mode_exec_dir",
            "safe_mode_allowed_env_vars",
            "safe_mode_protected_env_vars",
            "zend.ze1_compatibility_mode",
            "track_errors",
            "disable_classes",
        ];
        match REMOVED.into_iter().find(|name| on(name)) {
            Some(name) => {
                let message = format!("Directive '{name}' is no longer available in PHP");
                self.diagnose(crate::errors::E_CORE_ERROR, message.as_bytes())?;
                self.exit_status.set(255);
                Err(Unwind::Exit)
            }
            // These are said before the request, so `error_get_last` does not
            // have them.
            None => {
                *self.errors.last.borrow_mut() = None;
                Ok(())
            }
        }
    }

    /// An `error_reporting` setting may be written with the constants, as in
    /// `E_ALL & ~E_NOTICE`.
    fn read_error_level(&self) -> Result<()> {
        let written = self.ini.get("error_reporting").unwrap_or_default();
        let constants = written.windows(2).any(|w| w == b"E_");
        if constants && written.iter().all(|&b| b.is_ascii_uppercase() || b.is_ascii_digit() || b"_|&~^!() ".contains(&b)) {
            let value = self.builtin_default(&String::from_utf8_lossy(&written))?;
            let level = blitz_runtime::convert::to_int(&value);
            self.errors.reporting.set(level);
            self.ini.set("error_reporting", level.to_string().into_bytes());
        }
        Ok(())
    }

    fn run_piped(&self) -> Result<()> {
        self.start()?;
        let mut source = Vec::new();
        // What cannot be read is not part of the script.
        let _ = std::io::stdin().read_to_end(&mut source);
        self.preload()?;
        self.init_globals(crate::include::STDIN_SCRIPT);
        crate::ext::session::start_request(self)?;
        crate::ext::optional::start_request(self)?;
        let unit = self.compile_main(&source, crate::include::STDIN_SCRIPT)?;
        self.run_script(&unit)
    }

    fn run_main(&self, path: &[u8]) -> Result<()> {
        self.start()?;
        let full = crate::include::real_path(path).unwrap_or_else(|| path.to_vec());
        let Ok(source) = std::fs::read(crate::include::os_path(&full)) else {
            eprintln!("Could not open input file: {}", String::from_utf8_lossy(path));
            self.exit_status.set(1);
            return Err(Unwind::Exit);
        };
        self.preload()?;
        *self.path_translated.borrow_mut() = full.clone();
        self.included.borrow_mut().insert(full.clone());
        // Where the script is, is known from the start.
        crate::ext::standard::file::realpath_cache::resolve(self, &full);
        self.init_globals(&full);
        crate::ext::session::start_request(self)?;
        crate::ext::optional::start_request(self)?;
        self.run_configured_file("auto_prepend_file")?;
        let unit = self.compile_main(&source, &full)?;
        self.run_script(&unit)?;
        self.run_configured_file("auto_append_file")
    }

    /// The end of a script: the uncaught exception, shutdown functions,
    /// destructors and output buffers.
    pub(crate) fn finish(&self, ran: Result<()>) {
        if let Err(Unwind::Throw(exception)) = ran {
            self.uncaught(exception);
        }
        self.shutting_down.set(true);
        self.run_shutdown_functions();
        if let Err(Unwind::Throw(exception)) = self.destroy_all() {
            self.uncaught(exception);
        }
        if let Err(Unwind::Throw(exception)) = self.ob_end_all() {
            self.uncaught(exception);
        }
        // A script without output still sends its headers.
        if let Err(Unwind::Throw(exception)) = self.send_headers() {
            self.uncaught(exception);
        }
        if let Err(Unwind::Throw(exception)) = crate::ext::session::end_request(self) {
            self.uncaught(exception);
        }
        crate::ext::standard::file::http::end_request(self);
        if let Err(Unwind::Throw(exception)) = crate::ext::standard::file::close_streams(self) {
            self.uncaught(exception);
        }
    }

    pub(crate) fn run_shutdown_functions(&self) {
        let mut index = 0;
        loop {
            let Some((callable, args)) = self.shutdown_functions.borrow().get(index).cloned() else {
                break;
            };
            index += 1;
            // An entry that was taken out again.
            if callable.is_null() {
                continue;
            }
            self.outside_script();
            match self.call_value(&callable, args) {
                Ok(_) => {}
                Err(Unwind::Throw(exception)) => {
                    self.uncaught(exception);
                    break;
                }
                Err(_) => break,
            }
        }
    }

    /// Calls made from here on come from no line of the script, which messages
    /// and traces say.
    pub(crate) fn outside_script(&self) {
        *self.file.borrow_mut() = Rc::default();
        self.line.set(0);
    }

    /// Destructors at the end of the script: first the objects only a global
    /// variable holds, then all others in the order they were created.
    fn destroy_all(&self) -> Result<()> {
        // Like PHP, from the newest variable to the oldest, and again while
        // that let go of something.
        let mut released = true;
        while released {
            released = false;
            let names: Vec<Vec<u8>> = self.globals.borrow().keys().rev().cloned().collect();
            for name in names {
                let only_here = self.globals.borrow().get(&name).is_some_and(|cell| {
                    Rc::strong_count(cell) == 1
                        && !self.referenced_globals.borrow().contains(&name)
                        && matches!(&*cell.borrow(), Value::Object(o) if o.handle_count() == 1)
                });
                if only_here {
                    let cell = self.globals.borrow_mut().shift_remove(&name);
                    drop(cell);
                    released = true;
                    self.run_destructors()?;
                }
            }
        }
        // And those the destructors make.
        self.objects.stop_reusing_numbers();
        // PHP's table of objects, which has a pointer for each number and
        // doubles when it is full.
        let mut table = 1024;
        while table <= self.objects.highest_number() as usize {
            table *= 2;
        }
        loop {
            let remaining: Vec<WeakObject> = std::mem::take(&mut *self.destructible.borrow_mut());
            if remaining.is_empty() {
                break;
            }
            for weak in remaining {
                if let Some(object) = weak.upgrade()
                    && object.needs_destructor()
                {
                    object.disable_destructor();
                    self.destruct(&object)?;
                    while table <= self.objects.highest_number() as usize {
                        table *= 2;
                        self.check_object_table(table)?;
                    }
                }
            }
            self.run_destructors()?;
        }
        self.run_destructors()
    }

    /// The script as it was named and the arguments given to it.
    pub(crate) fn command_line(&self) -> Vec<Vec<u8>> {
        self.args.clone()
    }

    pub(crate) fn init_globals(&self, path: &[u8]) {
        let argv: Vec<Value> = std::iter::once(path.to_vec())
            .chain(self.args.iter().skip(1).cloned())
            .map(Value::str)
            .collect();
        let argc = argv.len() as i64;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();

        let env = crate::web::input::environment();
        let mut server = env.clone();
        for name in ["PHP_SELF", "SCRIPT_NAME", "SCRIPT_FILENAME", "PATH_TRANSLATED"] {
            server.set_str(name, Value::str(path));
        }
        if path == crate::include::STDIN_SCRIPT {
            server.set_str("SCRIPT_FILENAME", "");
        }
        server.set_str("DOCUMENT_ROOT", "");
        server.set_str("REQUEST_TIME_FLOAT", now.as_secs_f64());
        server.set_str("REQUEST_TIME", now.as_secs() as i64);
        server.set_str("argv", Array::from_values(argv.clone()));
        server.set_str("argc", argc);

        // `variables_order` can leave both out.
        let order = self.ini.get("variables_order").unwrap_or_default().to_ascii_uppercase();
        let env = if order.contains(&b'E') { env } else { Array::new() };
        let server = if order.contains(&b'S') { server } else { Array::new() };
        self.keep_input("_ENV", &env);
        self.keep_input("_SERVER", &server);
        let mut globals = self.globals.borrow_mut();
        let mut define = |name: &str, value: Value| {
            globals.insert(name.as_bytes().to_vec(), value.cell());
        };
        define("argv", Value::array(Array::from_values(argv)));
        define("argc", Value::Int(argc));
        define("_ENV", Value::array(env));
        define("_SERVER", Value::array(server));
        for name in ["_GET", "_POST", "_COOKIE", "_FILES", "_REQUEST"] {
            define(name, Value::array(Array::new()));
        }
    }

    /// Reports a fatal error and ends the script.
    /// A fatal error that PHP finds in compiling or linking.
    pub fn compile_fatal(&self, message: impl AsRef<[u8]>) -> Unwind {
        self.report_fatal(E_COMPILE_ERROR, message.as_ref());
        Unwind::Exit
    }

    pub fn fatal(&self, message: impl AsRef<[u8]>) -> Unwind {
        self.report_fatal(E_ERROR, message.as_ref());
        Unwind::Exit
    }

    /// The file and line being executed. Built-in code written in PHP counts
    /// as being at the line that called it.
    pub fn location(&self) -> (Str, u32) {
        let file = self.file.borrow().clone();
        if file.as_slice() == PRELUDE_FILE {
            let stack = self.stack.borrow();
            let user = stack.iter().rev().find(|e| !e.file.is_empty() && e.file.as_slice() != PRELUDE_FILE);
            if let Some(entry) = user {
                return (entry.file.clone(), entry.line);
            }
        }
        let file = if file.is_empty() { Rc::new(b"Unknown".to_vec()) } else { file };
        (file, self.line.get())
    }
}

/// The built-in functions of this kind of server, without those
/// `disable_functions` names, which do not exist at all.
fn enabled_functions(sapi: Sapi, ini: &Ini) -> IndexMap<Vec<u8>, Rc<crate::builtin::Builtin>> {
    let mut functions = crate::ext::functions();
    for name in crate::web::functions::missing(sapi) {
        functions.shift_remove(name.as_bytes());
    }
    let disabled = ini.get("disable_functions").unwrap_or_default();
    for name in disabled.split(|&b| b == b',') {
        // These stay, with a warning at startup.
        let name = name.trim_ascii().to_ascii_lowercase();
        if !matches!(name.as_slice(), b"exit" | b"die" | b"clone") {
            functions.shift_remove(&name);
        }
    }
    functions
}
