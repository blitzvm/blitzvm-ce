//! The table of built-in functions and methods. Names, parameter types and
//! defaults of functions come from PHP's stub files (`stubs/`), so that
//! argument errors, named arguments and reflection all have one source.

use crate::call::{Passed, PassedValue};
use crate::control::Result;
use crate::control::Unwind;
use crate::frame::Frame;
use crate::interp::{Interp, StackEntry};
use blitz_runtime::{Array, Cell, Key, Object, Resource, Str, Value};
use blitz_syntax::ast::{Name, NameKind, Span, Type, TypeKind};
use indexmap::IndexMap;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::LazyLock;

/// One line per function: name, required count, maximum count, parameters as
/// `name:type:flags` (r by reference, v variadic, o optional), return type.
/// Generated from php-src's *.stub.php files.
const SIGNATURES: &str = include_str!("stubs/arginfo.tsv");
/// One line per function: name, return type, then each parameter's default.
const DEFAULTS: &str = include_str!("stubs/defaults.tsv");
/// One line per function PHP marks `#[\Deprecated]`: name, the version, the
/// message.
const DEPRECATED: &str = include_str!("stubs/deprecated.tsv");
/// The methods, as `class::method` in lower case, whose return type the stubs
/// mark `@tentative-return-type`.
const TENTATIVE: &str = include_str!("stubs/tentative.tsv");

pub fn is_tentative(class: &[u8], method: &[u8]) -> bool {
    static METHODS: LazyLock<HashSet<&[u8]>> = LazyLock::new(|| TENTATIVE.lines().map(str::as_bytes).collect());
    let name = [class, b"::", method].concat().to_ascii_lowercase();
    METHODS.contains(name.as_slice())
}

pub type Handler = fn(&Interp, &mut Args) -> Result<Value>;
/// A function that works on the caller's variables, such as `compact`.
pub type FrameHandler = fn(&Interp, &mut Frame, &mut Args) -> Result<Value>;

#[derive(Clone, Copy)]
pub enum Code {
    Plain(Handler),
    WithFrame(FrameHandler),
}

#[derive(Clone)]
pub struct Param {
    pub name: String,
    /// The declared type as the stub writes it, empty for none.
    pub type_text: String,
    pub type_: Option<Type>,
    pub by_ref: bool,
    pub variadic: bool,
    /// The default as PHP source, empty for none.
    pub default: String,
    /// The parameter takes only a resource, or with `Some(true)` also null
    /// (`Z_PARAM_RESOURCE`, `Z_PARAM_RESOURCE_OR_NULL`).
    pub resource: Option<bool>,
}

/// From the flags of a signature: `R` a resource, `N` a resource or null.
fn resource_flag(flags: &str) -> Option<bool> {
    (flags.contains('R') || flags.contains('N')).then(|| flags.contains('N'))
}

#[derive(Clone)]
pub struct Builtin {
    /// `name` or `Class::name`.
    pub name: String,
    pub code: Code,
    pub params: Vec<Param>,
    pub required: usize,
    pub return_type: String,
    /// The parameters are those of the prelude declaration it stands in for.
    pub from_declaration: bool,
    /// Bit `n` is set where parameter `n` is `#[\SensitiveParameter]`.
    pub secret: u32,
    /// What follows "is deprecated" in the notice a call gives before its
    /// arguments are looked at; empty for a function that is not.
    pub deprecated: String,
}

impl Builtin {
    pub fn by_ref_parameter(&self, index: usize, name: Option<&[u8]>) -> bool {
        let parameter = match name {
            Some(name) => self.params.iter().find(|p| p.name.as_bytes() == name),
            None => self.params.get(index).or_else(|| self.params.last().filter(|p| p.variadic)),
        };
        parameter.is_some_and(|p| p.by_ref)
    }

    /// Whether the by-reference parameters also take plain values, as PHP's
    /// `@prefer-ref` ones do.
    pub fn prefers_reference(&self) -> bool {
        matches!(self.name.as_str(), "extract" | "array_multisort")
    }

    fn variadic(&self) -> bool {
        self.params.last().is_some_and(|p| p.variadic)
    }
}

/// The builtin functions by lower-case name.
pub struct Table {
    pub functions: IndexMap<Vec<u8>, Rc<Builtin>>,
    signatures: IndexMap<&'static str, (&'static str, &'static str)>,
    deprecated: IndexMap<&'static str, String>,
}

impl Table {
    fn deprecation(&self, name: &str) -> String {
        self.deprecated.get(name).cloned().unwrap_or_default()
    }
}

impl Table {
    pub fn new() -> Table {
        let mut signatures = IndexMap::new();
        for line in SIGNATURES.lines() {
            if let Some((name, rest)) = line.split_once('\t') {
                signatures.insert(name, (rest, ""));
            }
        }
        for line in DEFAULTS.lines() {
            if let Some((name, rest)) = line.split_once('\t')
                && let Some(entry) = signatures.get_mut(name)
            {
                entry.1 = rest;
            }
        }
        let deprecated = DEPRECATED
            .lines()
            .filter_map(|line| {
                let mut fields = line.split('\t');
                let (name, since, message) = (fields.next()?, fields.next()?, fields.next()?);
                let comma = if message.is_empty() { "" } else { ", " };
                Some((name, format!(" since {since}{comma}{message}")))
            })
            .collect();
        Table { functions: IndexMap::new(), signatures, deprecated }
    }

    /// Adds a function that PHP's stubs describe.
    pub fn add(&mut self, name: &str, handler: Handler) {
        self.add_code(name, Code::Plain(handler));
    }

    pub fn add_with_frame(&mut self, name: &str, handler: FrameHandler) {
        self.add_code(name, Code::WithFrame(handler));
    }

    fn add_code(&mut self, name: &str, code: Code) {
        let Some(&(signature, defaults)) = self.signatures.get(name) else {
            panic!("no stub signature for {name}");
        };
        let mut fields = signature.split('\t');
        let required = fields.next().and_then(|n| n.parse().ok()).unwrap_or(0);
        let _maximum = fields.next();
        let params = fields.next().unwrap_or_default();
        let return_type = fields.next().unwrap_or_default().to_string();
        let mut defaults = defaults.split('\t').skip(1);
        let mut secret = 0;
        let params = params
            .split(';')
            .filter(|p| !p.is_empty())
            .enumerate()
            .map(|(at, p)| {
                let mut parts = p.split(':');
                let name = parts.next().unwrap_or_default().to_string();
                let type_text = in_type_order(parts.next().unwrap_or_default());
                let flags = parts.next().unwrap_or_default();
                if flags.contains('s') {
                    secret |= 1 << at;
                }
                Param {
                    name,
                    type_: parse_type(&type_text),
                    type_text,
                    by_ref: flags.contains('r'),
                    variadic: flags.contains('v'),
                    default: defaults.next().unwrap_or_default().to_string(),
                    resource: resource_flag(flags),
                }
            })
            .collect();
        let mut params: Vec<Param> = params;
        // gmp reads these itself (`GMP_Z_PARAM_INTO_MPZ_PTR`): a float or an
        // object is not made into a string for them.
        for param in params.iter_mut().filter(|p| p.type_text == "GMP|string|int") {
            param.type_ = None;
        }
        params.iter_mut().for_each(take_as_given);
        // `number_format` is declared to take a float and takes an int as it is
        // (`Z_PARAM_NUMBER`).
        if name == "number_format" {
            params[0].type_ = parse_type("int|float");
        }
        let deprecated = self.deprecation(name);
        let builtin = Builtin {
            name: name.to_string(),
            code,
            params,
            required,
            return_type,
            from_declaration: false,
            secret,
            deprecated,
        };
        self.functions.insert(name.to_ascii_lowercase().into_bytes(), Rc::new(builtin));
    }

    /// Adds a function a prelude calls, which PHP does not have.
    pub fn add_helper(&mut self, name: &str, params: &str, handler: Handler) {
        let required = params.split(';').count();
        self.functions.insert(name.as_bytes().to_vec(), Rc::new(method(name, params, required, handler)));
    }

    /// Makes `alias` another name for a function already added.
    pub fn alias(&mut self, alias: &str, of: &str) {
        let builtin = &self.functions[of.as_bytes()];
        let deprecated = self.deprecation(alias);
        let renamed = Builtin { name: alias.to_string(), from_declaration: false, deprecated, ..Builtin::clone(builtin) };
        self.functions.insert(alias.as_bytes().to_vec(), Rc::new(renamed));
    }
}

impl Default for Table {
    fn default() -> Table {
        Table::new()
    }
}

/// A method of a built-in class, with its parameters written here as
/// `"name:type:flags;..."`.
pub fn method(name: &str, params: &str, required: usize, handler: Handler) -> Builtin {
    let params = params
        .split(';')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let mut parts = p.split(':');
            let name = parts.next().unwrap_or_default().to_string();
            let type_text = parts.next().unwrap_or_default().to_string();
            let flags = parts.next().unwrap_or_default();
            Param {
                name,
                type_: parse_type(&type_text),
                type_text,
                by_ref: flags.contains('r'),
                variadic: flags.contains('v'),
                default: String::new(),
                resource: resource_flag(flags),
            }
        })
        .collect();
    Builtin {
        name: name.to_string(),
        code: Code::Plain(handler),
        params,
        required,
        return_type: String::new(),
        from_declaration: false,
        secret: 0,
        deprecated: String::new(),
    }
}

/// ext/intl takes any value for a time zone and says itself why it will not
/// do (`timezone_process_timezone_argument`), whatever the declared type.
pub(crate) fn take_as_given(param: &mut Param) {
    if param.type_text == "IntlTimeZone|DateTimeZone|string|null" {
        param.type_ = None;
    }
}

/// A method of a built-in class whose signature is the one the prelude
/// declares for it.
pub fn declared(name: &str, handler: Handler) -> Builtin {
    Builtin { from_declaration: true, ..method(name, "", 0, handler) }
}

/// A union type with its members in the order PHP names them in, whatever the
/// stub's order: classes first, then the built-in types, `null` last.
fn in_type_order(text: &str) -> String {
    const ORDER: [&str; 12] =
        ["static", "callable", "iterable", "object", "array", "string", "int", "float", "bool", "false", "true", "null"];
    let mut members: Vec<&str> = text.split('|').collect();
    members.sort_by_key(|member| ORDER.iter().position(|t| t == member).map_or(0, |i| i + 1));
    members.join("|")
}

/// Reads the type syntax of the stubs: `?T`, `A|B`, `A&B`.
pub(crate) fn parse_type(text: &str) -> Option<Type> {
    let kind = if text.is_empty() {
        return None;
    } else if let Some(inner) = text.strip_prefix('?') {
        TypeKind::Nullable(Box::new(parse_type(inner)?))
    } else if text.contains('|') {
        TypeKind::Union(text.split('|').filter_map(parse_type).collect())
    } else if text.contains('&') {
        TypeKind::Intersection(text.split('&').filter_map(parse_type).collect())
    } else if text == "array" {
        TypeKind::Array
    } else if text == "callable" {
        TypeKind::Callable
    } else if text == "static" {
        TypeKind::Static
    } else {
        let bytes = text.trim_start_matches('\\').as_bytes().to_vec();
        TypeKind::Named(Name {
            written: bytes.clone(),
            kind: NameKind::FullyQualified,
            resolved: bytes,
            fallback: None,
            span: Span::default(),
        })
    };
    Some(Type { kind, span: Span::default() })
}

/// The arguments of a built-in call, already checked and converted to the
/// parameter types. A by-reference parameter has its storage in `refs`.
pub struct Args {
    pub values: Vec<Value>,
    refs: Vec<Option<Cell>>,
    /// The names of the last values, given by names no parameter has to a
    /// variadic function.
    names: Vec<Str>,
    pub this: Option<Object>,
    pub function: Rc<Builtin>,
    /// The call is a statement of its own: nothing takes its value.
    pub discarded: bool,
}

impl Args {
    /// No arguments, for work done in the name of `function` without a call.
    #[cfg(feature = "intl")]
    pub(crate) fn none(function: Rc<Builtin>) -> Args {
        Args { values: Vec::new(), refs: Vec::new(), names: Vec::new(), this: None, function, discarded: false }
    }

    pub fn len(&self) -> usize {
        self.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    pub fn get(&self, index: usize) -> Value {
        self.values.get(index).cloned().unwrap_or_default()
    }

    /// An argument that was passed, not counting null.
    pub fn non_null(&self, index: usize) -> Option<Value> {
        self.values.get(index).filter(|v| !v.is_null()).cloned()
    }

    pub fn int(&self, index: usize) -> i64 {
        self.values.get(index).map_or(0, blitz_runtime::convert::to_int)
    }

    pub fn int_or(&self, index: usize, default: i64) -> i64 {
        self.values.get(index).filter(|v| !v.is_null()).map_or(default, blitz_runtime::convert::to_int)
    }

    pub fn float(&self, index: usize) -> f64 {
        self.values.get(index).map_or(0.0, blitz_runtime::convert::to_float)
    }

    pub fn bool(&self, index: usize) -> bool {
        self.values.get(index).is_some_and(blitz_runtime::convert::to_bool)
    }

    /// A `string` parameter.
    pub fn str(&self, index: usize) -> Str {
        match self.values.get(index) {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Int(i)) => Rc::new(i.to_string().into_bytes()),
            _ => Str::default(),
        }
    }

    /// An `array` parameter.
    pub fn array(&self, index: usize) -> Rc<Array> {
        match self.values.get(index) {
            Some(Value::Array(a)) => a.clone(),
            _ => Rc::default(),
        }
    }

    pub fn object(&self, index: usize) -> Option<Object> {
        match self.values.get(index) {
            Some(Value::Object(o)) => Some(o.clone()),
            _ => None,
        }
    }

    pub fn resource(&self, index: usize) -> Option<Rc<Resource>> {
        match self.values.get(index) {
            Some(Value::Resource(r)) => Some(r.clone()),
            _ => None,
        }
    }

    /// The storage of a by-reference argument; a temporary if none was given.
    pub fn cell(&mut self, index: usize) -> Cell {
        if index >= self.refs.len() {
            self.refs.resize(index + 1, None);
        }
        if let Some(cell) = &self.refs[index] {
            return cell.clone();
        }
        let cell = self.get(index).cell();
        self.refs[index] = Some(cell.clone());
        cell
    }

    /// The arguments from `index` on.
    pub fn rest(&self, index: usize) -> Vec<Value> {
        self.values.get(index..).map(<[Value]>::to_vec).unwrap_or_default()
    }

    /// The arguments from `index` on, to hand on to another call with their
    /// names.
    pub fn forwarded(&self, index: usize) -> Vec<Passed> {
        let mut passed: Vec<Passed> = self.rest(index).into_iter().map(Passed::value).collect();
        let first = passed.len().saturating_sub(self.names.len());
        for (argument, name) in passed[first..].iter_mut().zip(&self.names) {
            argument.name = Some(name.clone());
        }
        passed
    }
}

impl Interp {
    /// The functions that work on the caller's variables cannot be reached
    /// by a name held in a value.
    pub(crate) fn refuse_dynamic_call(&self, name: &str) -> Result<()> {
        match name {
            "compact" | "extract" | "func_get_args" | "func_get_arg" | "func_num_args" | "get_defined_vars" => {
                Err(self.error(format!("Cannot call {name}() dynamically")))
            }
            _ => Ok(()),
        }
    }

    pub fn call_builtin(&self, builtin: &Rc<Builtin>, this: Option<Object>, args: Vec<Passed>) -> Result<Value> {
        self.call_builtin_in(None, builtin, this, args)
    }

    /// `frame` is the caller's, for the functions that need it.
    pub fn call_builtin_in(
        &self,
        frame: Option<&mut Frame>,
        builtin: &Rc<Builtin>,
        this: Option<Object>,
        args: Vec<Passed>,
    ) -> Result<Value> {
        let (file, line) = self.location();
        // Called from no line of the script: a trace says "[internal function]".
        // Nor is a call that one built-in function makes to another.
        let from_builtin = self.stack.borrow().last().is_some_and(|entry| entry.internal && !entry.inlined);
        let file = if from_builtin || self.file.borrow().is_empty() { Default::default() } else { file };
        let (function, class) = match builtin.name.split_once("::") {
            Some((class, method)) => (method, Some((Rc::new(class.as_bytes().to_vec()), this.is_none()))),
            None => (builtin.name.as_str(), None),
        };
        let traced: Vec<_> = args.iter().filter(|a| a.name.is_none()).map(Passed::slot).collect();
        // A trace shows the names no parameter has, as a variadic keeps them.
        let traced_names = args
            .iter()
            .filter_map(|a| a.name.as_ref().map(|name| (name, a)))
            .filter(|(name, _)| builtin.variadic() && !builtin.params.iter().any(|p| !p.variadic && p.name.as_bytes() == &name[..]))
            .map(|(name, a)| (name.clone(), a.get()))
            .collect();
        self.stack.borrow_mut().push(StackEntry {
            function: Rc::new(function.as_bytes().to_vec()),
            class,
            object: this.clone(),
            args: traced,
            named_args: traced_names,
            sensitive: None,
            secret: builtin.secret,
            file: file.clone(),
            line,
            internal: true,
            inlined: self.inline_next.replace(false),
        });
        #[cfg(feature = "zend_test")]
        let observed = self.observed_builtin(builtin);
        #[cfg(feature = "zend_test")]
        let began = observed.as_ref().map_or(Ok(()), |observed| {
            self.observe_begin(observed).and_then(|()| self.enter_internal(observed))
        });
        let result = self.run_builtin(frame, builtin, this, args, from_builtin);
        // What an output handler throws at a line of the observer's takes the
        // function's place, once the call is off the stack.
        #[cfg(feature = "zend_test")]
        let result = began.and(result);
        #[cfg(feature = "zend_test")]
        let result = match &observed {
            Some(observed) => {
                let left = self.leave_internal(observed, result.as_ref());
                left.and_then(|()| self.observe_end(observed, result.as_ref())).and(result)
            }
            None => result,
        };
        // What the sodium functions are given are keys and secrets: whatever
        // they throw, its trace shows no arguments.
        #[cfg(feature = "sodium")]
        if let Err(Unwind::Throw(thrown)) = &result
            && builtin.name.starts_with("sodium_")
        {
            self.hide_trace_arguments(thrown);
        }
        let result = result.and_then(|value| {
            self.run_destructors()?;
            Ok(value)
        });
        self.stack.borrow_mut().pop();
        self.line.set(line);
        // A signal that arrived while the function worked.
        let value = result?;
        self.deliver_signals()?;
        Ok(value)
    }

    fn run_builtin(
        &self,
        frame: Option<&mut Frame>,
        builtin: &Rc<Builtin>,
        this: Option<Object>,
        passed: Vec<Passed>,
        from_builtin: bool,
    ) -> Result<Value> {
        let discarded = self.discard_next.replace(false);
        if !builtin.deprecated.is_empty() {
            self.deprecated(format!("Function {}() is deprecated{}", builtin.name, builtin.deprecated))?;
        }
        let mut args = self.builtin_arguments(builtin, passed, from_builtin)?;
        args.this = this;
        args.discarded = discarded;
        // Arguments by reference into typed properties, with what they held.
        // An array changed in place stays an array and needs no check, and
        // holding what it was would make the function copy it.
        let in_place = |index: usize, value: &Value| {
            matches!(value, Value::Array(_))
                && builtin.params.get(index).is_some_and(|p| matches!(p.type_text.as_str(), "array" | "array|object" | "object|array"))
        };
        let typed: Vec<(Cell, Value)> = args
            .refs
            .iter()
            .enumerate()
            .filter_map(|(index, cell)| Some((index, cell.as_ref()?)))
            .filter(|(index, cell)| !in_place(*index, &cell.borrow()) && self.is_typed_reference(cell))
            .map(|(_, cell)| (cell.clone(), cell.borrow().clone()))
            .collect();
        let held = blitz_memory::live();
        let result = match builtin.code {
            Code::Plain(handler) => handler(self, &mut args),
            Code::WithFrame(handler) => match frame {
                Some(frame) => handler(self, frame, &mut args),
                // Called indirectly: there are no variables to work on. Those
                // that only ask which classes are running still work.
                None => {
                    self.refuse_dynamic_call(&builtin.name)?;
                    let mut view = crate::frame::Frame::new(self.file.borrow().clone(), false);
                    (view.class, view.static_class) = self.frame_classes();
                    view.this = self.calling_scope().1;
                    handler(self, &mut view, &mut args)
                }
            },
        };
        for (cell, before) in typed {
            let written = cell.borrow().clone();
            match self.typed_reference_value(&cell, written) {
                Ok(value) => *cell.borrow_mut() = value,
                Err(unwind) => {
                    *cell.borrow_mut() = before;
                    return Err(unwind);
                }
            }
        }
        // A large value that takes the script past `memory_limit` ends it,
        // as allocating it would have.
        if result.is_ok() {
            self.check_growth(blitz_memory::live().saturating_sub(held))?;
        }
        result
    }

    /// Orders, counts and type-checks the arguments.
    fn builtin_arguments(&self, builtin: &Rc<Builtin>, passed: Vec<Passed>, from_builtin: bool) -> Result<Args> {
        let name = &builtin.name;
        let mut values: Vec<Option<PassedValue>> = Vec::with_capacity(passed.len());
        let mut extra_named = Array::new();
        let mut named = false;
        for argument in passed {
            match argument.name {
                None => values.push(Some(argument.value)),
                Some(parameter) => {
                    named = true;
                    let position = builtin.params.iter().position(|p| !p.variadic && p.name.as_bytes() == &parameter[..]);
                    match position {
                        Some(index) => {
                            if values.len() <= index {
                                values.resize_with(index + 1, || None);
                            }
                            if values[index].is_some() {
                                return Err(self.error(format!(
                                    "Named parameter ${} overwrites previous argument",
                                    String::from_utf8_lossy(&parameter)
                                )));
                            }
                            values[index] = Some(argument.value);
                        }
                        None if builtin.variadic() => {
                            let value = match &argument.value {
                                PassedValue::Value(v) => v.clone(),
                                PassedValue::Ref(c) => c.borrow().clone(),
                            };
                            extra_named.set(Key::from_str_value(&parameter), value);
                        }
                        None => {
                            return Err(self.error(format!(
                                "Unknown named parameter ${}",
                                String::from_utf8_lossy(&parameter)
                            )));
                        }
                    }
                }
            }
        }

        // Only functions that hand their arguments on take unknown names.
        let forwards = matches!(name.as_str(), "call_user_func" | "forward_static_call" | "register_shutdown_function" | "register_tick_function");
        if extra_named.len() > 0 && !forwards && !name.contains("::") && values.len() >= builtin.required {
            return Err(self.argument_count_error(format!("Internal function {name}() does not accept named variadic arguments")));
        }

        let count = values.len();
        // `msgfmt_ctor` forgets the last error before it reads its arguments.
        #[cfg(feature = "intl")]
        if matches!(name.as_str(), "msgfmt_create" | "MessageFormatter::create" | "MessageFormatter::__construct") {
            crate::ext::intl::reset(self);
        }
        // These count their arguments themselves, after a deprecation notice or
        // with a message of their own.
        let counts = matches!(
            name.as_str(),
            "intlgregcal_create_instance" | "IntlGregorianCalendar::__construct" | "IntlCalendar::set"
        );
        let maximum = if builtin.variadic() || counts { usize::MAX } else { builtin.params.len() };
        // Named arguments may leave a gap, which is told below; names only a
        // variadic takes fill no parameter.
        if count > maximum || (count < builtin.required && (!named || extra_named.len() > 0)) {
            let (word, expected) = if builtin.required == maximum {
                ("exactly", maximum)
            } else if count < builtin.required {
                ("at least", builtin.required)
            } else {
                ("at most", maximum)
            };
            return Err(self.argument_count_error(format!(
                "{name}() expects {word} {expected} argument{}, {count} given",
                if expected == 1 { "" } else { "s" }
            )));
        }

        // What a built-in function calls is given its arguments by that
        // function, not by the file: they are never checked strictly.
        let strict = !from_builtin && self.current_file_is_strict();
        let mut args = Args { values: Vec::new(), refs: Vec::new(), names: Vec::new(), this: None, function: builtin.clone(), discarded: false };
        for (index, value) in values.into_iter().enumerate() {
            let parameter = builtin.params.get(index).or_else(|| builtin.params.last());
            let value = match value {
                Some(value) => value,
                // Skipped by named arguments: the default fills the gap.
                None => {
                    let parameter = parameter.expect("position of a parameter");
                    if index < builtin.required {
                        return Err(self.argument_count_error(format!(
                            "{name}(): Argument #{} (${}) not passed",
                            index + 1,
                            parameter.name
                        )));
                    }
                    if parameter.default == "UNKNOWN" {
                        return Err(self.argument_count_error(format!(
                            "{name}(): Argument #{} (${}) must be passed explicitly, because the default value is not known",
                            index + 1,
                            parameter.name
                        )));
                    }
                    PassedValue::Value(self.builtin_default(&parameter.default)?)
                }
            };
            let (value, cell) = match value {
                PassedValue::Ref(cell) => {
                    let value = cell.borrow().clone();
                    (value, Some(cell))
                }
                PassedValue::Value(value) => (value, None),
            };
            if let Some(p) = parameter
                && let Some(nullable) = p.resource
                && !matches!(value, Value::Resource(_))
                && !(nullable && value.is_null())
            {
                return Err(self.type_error(format!(
                    "{}(): Argument #{} (${}) must be of type resource{}, {} given",
                    builtin.name,
                    index + 1,
                    p.name,
                    if nullable { " or null" } else { "" },
                    value.type_name()
                )));
            }
            // A direct call of `implode` reads the separator as a string
            // before it looks at the pieces.
            if index == 1
                && matches!(builtin.name.as_str(), "implode" | "join")
                && matches!(args.values.first(), Some(Value::Array(_)))
                && !matches!(value, Value::Array(_) | Value::Null)
            {
                return Err(self.type_error(format!(
                    "{}(): Argument #1 ($separator) must be of type string, array given",
                    builtin.name
                )));
            }
            // With two arguments `strtr` takes the pairs only as an array.
            if index == 1 && count == 2 && builtin.name == "strtr" && !matches!(value, Value::Array(_)) {
                return Err(self.type_error(format!(
                    "strtr(): Argument #2 ($from) must be of type array, {} given",
                    value.type_name()
                )));
            }
            // Alone, a null is not the separator but the missing pieces.
            let alone = count == 1 && value.is_null() && matches!(builtin.name.as_str(), "implode" | "join");
            let value = match parameter {
                Some(p) if !p.by_ref && !alone => {
                    let scalar = matches!(value, Value::Null | Value::Bool(_) | Value::Int(_) | Value::Float(_));
                    let value = self.coerce_builtin_argument(builtin, p, index, value, strict)?;
                    // What is read as a string is converted where it stands
                    // (`zend_parse_arg_str_weak`), which traces show.
                    if scalar
                        && matches!(value, Value::String(_))
                        && let Some(slot) = self.stack.borrow_mut().last_mut().and_then(|entry| entry.args.get_mut(index))
                    {
                        *slot = blitz_runtime::Slot::Value(value.clone());
                    }
                    value
                }
                // An array that is changed in place is checked as any other
                // argument; other parameters by reference only take a result.
                Some(p)
                    if index < builtin.required
                        && matches!(
                            (p.type_text.as_str(), &value),
                            ("array", Value::Null | Value::Bool(_) | Value::Int(_) | Value::Float(_) | Value::String(_) | Value::Object(_))
                                | ("array|object" | "object|array", Value::Null | Value::Bool(_) | Value::Int(_) | Value::Float(_) | Value::String(_))
                        ) =>
                {
                    self.coerce_builtin_argument(builtin, p, index, value, strict)?
                }
                _ => value,
            };
            args.values.push(value);
            args.refs.push(cell);
        }
        if !extra_named.is_empty() {
            for (key, slot) in extra_named.iter() {
                if let Key::Str(name) = key {
                    args.names.push(name.clone());
                }
                args.values.push(slot.get());
                args.refs.push(None);
            }
        }
        Ok(args)
    }

    fn coerce_builtin_argument(
        &self,
        builtin: &Builtin,
        parameter: &Param,
        index: usize,
        value: Value,
        strict: bool,
    ) -> Result<Value> {
        let Some(type_) = &parameter.type_ else {
            return Ok(value);
        };
        // A null for a non-nullable scalar is still accepted, with a
        // deprecation, outside strict mode.
        if value.is_null() && !strict && !self.matches_type(&value, type_, None, None)? {
            // The first scalar the type takes.
            // `Z_PARAM_NUMBER_OR_STR` reads it as the number.
            let members = match parameter.type_text.as_str() {
                "string|int|float" => "int",
                other => other,
            };
            let replacement = members.split('|').find_map(|member| match member {
                "string" => Some(Value::from("")),
                "int" => Some(Value::Int(0)),
                "float" => Some(Value::Float(0.0)),
                "bool" => Some(Value::Bool(false)),
                _ => None,
            });
            if let Some(replacement) = replacement {
                self.deprecated(format!(
                    "{}(): Passing null to parameter #{} (${}) of type {} is deprecated",
                    builtin.name,
                    index + 1,
                    parameter.name,
                    parameter.type_text
                ))?;
                return Ok(replacement);
            }
        }
        // `Z_PARAM_STR_OR_LONG`: a float is read as an int, never as a string.
        if builtin.name == "array_column" && !strict && matches!(value, Value::Float(_)) {
            return Ok(Value::Int(self.int_operand(&value)?));
        }
        // A callback is resolved once, so that a class it names is asked of
        // the autoloaders once.
        if matches!(parameter.type_text.as_str(), "callable" | "?callable")
            && builtin.name != "session_set_save_handler"
        {
            if value.is_null() && parameter.type_text.starts_with('?') {
                return Ok(value);
            }
            let resolved = self.resolve_callable(&value)?;
            // Reported whether or not the method may be called.
            if let Err(thrown) = self.report_relative_callable(&value) {
                // `ZEND_INIT_USER_CALL`: a compiled `call_user_func` refuses
                // the callback over what the error handler threw.
                let inlined = self.stack.borrow().last().is_some_and(|entry| entry.inlined);
                if inlined
                    && builtin.name.starts_with("call_user_func")
                    && let Unwind::Throw(first) = &thrown
                    && let Unwind::Throw(refusal) = self.type_error(format!(
                        "{}(): Argument #1 ($callback) must be a valid callback, (null)",
                        builtin.name
                    ))
                {
                    self.chain_previous(&refusal, first.clone());
                    return Err(Unwind::Throw(refusal));
                }
                return Err(thrown);
            }
            let Err(reason) = resolved else { return Ok(value) };
            let reason = callback_reason(&value, &reason);
            if builtin.name == "Closure::fromCallable" {
                return Err(self.type_error(format!("Failed to create closure from callable: {reason}")));
            }
            return Err(self.type_error(format!(
                "{}(): Argument #{} (${}) must be a valid callback{}, {reason}",
                builtin.name,
                index + 1,
                parameter.name,
                if parameter.type_text.starts_with('?') { " or null" } else { "" },
            )));
        }
        // `Z_PARAM_OBJ_OR_CLASS_NAME` takes no other value for a class name.
        if builtin.name == "get_parent_class" && !matches!(value, Value::Object(_) | Value::String(_)) {
            return Err(self.type_error(format!(
                "get_parent_class(): Argument #1 ($object_or_class) must be an object or a valid class name, {} given",
                value.type_name()
            )));
        }
        // `Z_PARAM_CLASS` has its own words for an object that names no class.
        if matches!(builtin.name.as_str(), "mysqli_result::fetch_object" | "mysqli_fetch_object")
            && parameter.name == "class"
            && let Value::Object(object) = &value
            && self.class_of(object).method(b"__tostring").is_none()
        {
            return Err(self.type_error(format!(
                "{}(): Argument #{} ($class) must be a valid class name, {} given",
                builtin.name,
                index + 1,
                String::from_utf8_lossy(&object.class_name())
            )));
        }
        let value = match self.coerce_to_type(value, type_, None, None, strict)? {
            Ok(value) => return Ok(value),
            Err(value) => value,
        };
        let expected = match parameter.type_text.as_str() {
            // It says first that this form is deprecated.
            "callable" | "?callable" if builtin.name == "session_set_save_handler" => return Ok(value),
            // ext/xml and `ini_set` check these themselves and name no type.
            "callable|string|null" | "string|int|float|bool|null"
                if parameter.type_text.starts_with("callable") || builtin.name.starts_with("ini_") =>
            {
                return Err(self.type_error(format!(
                    "{}(): Argument #{} (${}) must be of type {}",
                    builtin.name,
                    index + 1,
                    parameter.name,
                    parameter.type_text
                )));
            }
            // PHP's own parameter readers name only the array here.
            "array|object" | "object|array" => "array",
            "string|array" | "array|string" if matches!(builtin.name.as_str(), "implode" | "join") => "string",
            "array|string" if builtin.name == "strtr" => "string",
            "float" if builtin.name == "number_format" => "int|float",
            other => other,
        };
        let name = match parameter.variadic {
            true => String::new(),
            false => format!(" (${})", parameter.name),
        };
        Err(self.type_error(format!(
            "{}(): Argument #{}{name} must be of type {expected}, {} given",
            builtin.name,
            index + 1,
            value.type_name()
        )))
    }

    /// The value of a default written in a stub.
    pub fn builtin_default(&self, source: &str) -> Result<Value> {
        if source.is_empty() || source == "UNKNOWN" {
            return Ok(Value::Null);
        }
        self.evaluate_source(format!("<?php return {source};").as_bytes())
    }
}

/// The end of "must be a valid callback, ...", which words a few cases
/// differently from a direct call.
pub fn callback_reason(value: &Value, reason: &str) -> String {
    match value {
        Value::String(name) if reason.starts_with("Call to undefined function") => {
            format!("function \"{}\" not found or invalid function name", String::from_utf8_lossy(name))
        }
        Value::String(_) | Value::Array(_) => {
            if let Some(method) = reason.strip_prefix("Call to undefined method ") {
                let (class, method) = method.trim_end_matches("()").split_once("::").unwrap_or((method, ""));
                format!("class {class} does not have a method \"{method}\"")
            } else if let Some(method) = reason.strip_prefix("Call to private method ") {
                format!("cannot access private method {}", method.split(" from ").next().unwrap_or(method))
            } else if let Some(method) = reason.strip_prefix("Call to protected method ") {
                format!("cannot access protected method {}", method.split(" from ").next().unwrap_or(method))
            } else if reason == "Array callback must have exactly two elements" {
                "array callback must have exactly two members".to_string()
            } else if let Some(method) = reason.strip_prefix("Non-static method ") {
                format!("non-static method {method}")
            } else {
                let mut chars = reason.chars();
                chars.next().map(|c| c.to_lowercase().chain(chars).collect()).unwrap_or_default()
            }
        }
        _ => "no array or string given".to_string(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_default_of_every_function_parses() {
        for builtin in crate::ext::functions().values() {
            for parameter in &builtin.params {
                if parameter.default.is_empty() || parameter.default == "UNKNOWN" {
                    continue;
                }
                let source = format!("<?php return {};", parameter.default);
                assert!(blitz_syntax::parse(source.as_bytes()).is_ok(), "{}: {}", builtin.name, parameter.default);
            }
        }
    }
}
