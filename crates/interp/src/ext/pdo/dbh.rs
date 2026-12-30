//! The methods of `PDO`.
//
// A close port of `ext/pdo/pdo_dbh.c` of php-src 8.6,
// Copyright (c) The PHP Group and Contributors, Modified BSD License (see
// THIRD_PARTY_NOTICES.md). Authors: Wez Furlong, Marcus Boerger, Sterling Hughes.

use super::stmt::{self, Stmt};
use super::{
    add_method, bool_attribute, long_attribute, throw, value_list, Connection, Dbh, ErrorTarget, Fail, Handle, Persistent,
    ATTR_CASE, ATTR_DEFAULT_FETCH_MODE, ATTR_DRIVER_NAME, ATTR_ERRMODE, ATTR_ORACLE_NULLS, ATTR_PERSISTENT,
    ATTR_STATEMENT_CLASS, ATTR_STRINGIFY_FETCHES, ERRMODE_EXCEPTION, ERRMODE_SILENT, NO_ERROR, PARAM_STR,
};
use crate::builtin::{Args, Builtin};
use crate::class::Class;
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{convert, Array, Key, Object, Str, Value};
use indexmap::IndexMap;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const CONSTRUCTOR: &str = "dsn:string:;username:?string:o;password:?string:o;options:?array:o";

pub fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    add_method(table, "PDO::__construct", CONSTRUCTOR, 1, construct);
    add_method(table, "PDO::connect", CONSTRUCTOR, 1, connect);
    add_method(table, "PDO::beginTransaction", "", 0, begin_transaction);
    add_method(table, "PDO::commit", "", 0, commit);
    add_method(table, "PDO::rollBack", "", 0, roll_back);
    add_method(table, "PDO::inTransaction", "", 0, in_transaction);
    add_method(table, "PDO::setAttribute", "attribute:int:;value:mixed:", 2, set_attribute);
    add_method(table, "PDO::getAttribute", "attribute:int:", 1, get_attribute);
    add_method(table, "PDO::exec", "statement:string:", 1, exec);
    add_method(table, "PDO::prepare", "query:string:;options:array:o", 1, prepare);
    add_method(table, "PDO::query", "query:string:;fetchMode:?int:o;fetchModeArgs:mixed:v", 1, query);
    add_method(table, "PDO::lastInsertId", "name:?string:o", 0, last_insert_id);
    add_method(table, "PDO::errorCode", "", 0, error_code);
    add_method(table, "PDO::errorInfo", "", 0, error_info);
    add_method(table, "PDO::quote", "string:string:;type:int:o", 1, quote);
    add_method(table, "PDO::getAvailableDrivers", "", 0, super::available_drivers);
}

/// The connection of the object a method is called on.
pub fn dbh_of(interp: &Interp, args: &Args) -> Result<(Object, Rc<Dbh>)> {
    let object = args.this.clone().ok_or_else(|| interp.error("PDO object is uninitialized"))?;
    match object.internal::<Handle>().map(|handle| handle.0.clone()) {
        Some(dbh) => Ok((object, dbh)),
        None => Err(interp.error(format!(
            "{} object is uninitialized",
            String::from_utf8_lossy(&object.class_name())
        ))),
    }
}

fn target(dbh: &Dbh) -> ErrorTarget<'_> {
    ErrorTarget { dbh, statement: None }
}

/// The class of its own that a driver has.
fn driver_class(driver: &str) -> Option<&'static str> {
    match driver {
        "sqlite" => Some("Pdo\\Sqlite"),
        "mysql" => Some("Pdo\\Mysql"),
        #[cfg(feature = "pdo_pgsql")]
        "pgsql" => Some("Pdo\\Pgsql"),
        #[cfg(feature = "pdo_firebird")]
        "firebird" => Some("Pdo\\Firebird"),
        #[cfg(feature = "pdo_dblib")]
        "dblib" => Some("Pdo\\Dblib"),
        #[cfg(feature = "pdo_odbc")]
        "odbc" => Some("Pdo\\Odbc"),
        _ => None,
    }
}

/// Checks that the class asked for suits the driver, and names the class of
/// the object to make.
fn class_for_driver(interp: &Interp, called: &Rc<Class>, driver: &str, connecting: bool) -> Result<Rc<Class>> {
    let method = if connecting { "connect" } else { "__construct" };
    let base = interp.require_class(b"PDO")?;
    let own = match driver_class(driver) {
        Some(name) => Some(interp.require_class(name.as_bytes())?),
        None => None,
    };
    let mut specific = false;
    for name in super::drivers().filter_map(driver_class) {
        let class = interp.require_class(name.as_bytes())?;
        specific |= called.id != base.id && called.is_a(class.id);
    }
    let shown = called.name_str();
    if specific {
        return match own {
            Some(own) if called.is_a(own.id) => Ok(called.clone()),
            Some(own) => Err(throw(
                interp,
                format!(
                    "{shown}::{method}() cannot be used for connecting to the \"{driver}\" driver, either call \
                     {}::{method}() or PDO::{method}() instead",
                    own.name_str()
                ),
            )),
            None => Err(throw(
                interp,
                format!(
                    "{shown}::{method}() cannot be used for connecting to an unknown driver, call PDO::{method}() instead"
                ),
            )),
        };
    }
    // Any other subclass keeps its class when constructed.
    if called.id != base.id && !connecting {
        return Ok(called.clone());
    }
    match own {
        Some(own) if called.id != base.id => Err(throw(
            interp,
            format!(
                "{shown}::{method}() cannot be used for connecting to the \"{driver}\" driver, either call \
                 {}::{method}() or PDO::{method}() instead",
                own.name_str()
            ),
        )),
        Some(own) if connecting => Ok(own),
        _ => Ok(called.clone()),
    }
}

/// The option as a number, or `default`.
pub fn option_long(options: Option<&Array>, attribute: i64, default: i64) -> i64 {
    options.and_then(|o| o.get(&Key::Int(attribute))).map_or(default, |v| convert::to_int(&v))
}

fn construct(interp: &Interp, args: &mut Args) -> Result<Value> {
    let object = args.this.clone().ok_or_else(|| interp.error("PDO object is uninitialized"))?;
    let called = interp.class_of(&object);
    open(interp, args, &called, Some(object))?;
    Ok(Value::Null)
}

fn connect(interp: &Interp, args: &mut Args) -> Result<Value> {
    let called = match interp.called_class.get() {
        Some(id) => interp.class(id),
        None => interp.require_class(b"PDO")?,
    };
    open(interp, args, &called, None)
}

fn argument_text(args: &Args, index: usize) -> Option<Str> {
    args.non_null(index).map(|_| args.str(index))
}

/// The data source named by `uri:`: the first line of what is there.
fn data_source_from_uri(interp: &Interp, uri: &[u8]) -> Result<Option<Vec<u8>>> {
    let lines = interp.call_value(&Value::str("file"), vec![Value::str(uri.to_vec())])?;
    let Value::Array(lines) = lines else {
        return Ok(None);
    };
    Ok(match lines.values().next() {
        Some(line) => Some(interp.to_string(&line)?.to_vec()),
        None => None,
    })
}

/// Connects and gives the object, made here unless `object` is given.
fn open(interp: &Interp, args: &mut Args, called: &Rc<Class>, object: Option<Object>) -> Result<Value> {
    let function = args.function.name.clone();
    let invalid = |interp: &Interp, what: &str| {
        throw(interp, format!("{function}(): Argument #1 ($dsn) must be a valid data source {what}"))
    };
    let mut data_source = args.str(0).to_vec();
    if !data_source.contains(&b':') {
        let name = format!("pdo.dsn.{}", String::from_utf8_lossy(&data_source));
        let Some(named) = interp.ini.get(&name) else {
            return Err(invalid(interp, "name"));
        };
        data_source = named.to_vec();
        if !data_source.contains(&b':') {
            return Err(throw(interp, format!("invalid data source name (via INI: {name})")));
        }
    }
    if let Some(uri) = data_source.strip_prefix(b"uri:") {
        interp.deprecated(
            "Looking up the DSN from a URI is deprecated due to possible security concerns with DSNs coming from \
             remote URIs",
        )?;
        let Some(read) = data_source_from_uri(interp, uri)? else {
            return Err(invalid(interp, "URI"));
        };
        data_source = read;
        if !data_source.contains(&b':') {
            return Err(invalid(interp, "name (via URI)"));
        }
    }
    let colon = data_source.iter().position(|&b| b == b':').unwrap_or_default();
    let (driver, rest) = (&data_source[..colon], &data_source[colon + 1..]);
    let Some(driver) = super::drivers().find(|name| name.as_bytes() == driver) else {
        return Err(throw(interp, "could not find driver"));
    };
    let class = class_for_driver(interp, called, driver, object.is_none())?;
    let object = match object {
        Some(object) => object,
        None => interp.instantiate(&class)?,
    };

    let options = args.non_null(3).map(|_| args.array(3));
    let options = options.as_deref();
    let username = argument_text(args, 1);
    let password = argument_text(args, 2);
    let persistent_key = options.and_then(|o| o.get(&Key::Int(ATTR_PERSISTENT))).and_then(|value| {
        let text = |t: &Option<Str>| t.as_ref().map(|t| t.to_vec()).unwrap_or_default();
        let mut key = [driver.as_bytes(), rest, &text(&username), &text(&password)].join(&b':');
        match &value {
            Value::String(s) if !s.is_empty() && blitz_runtime::numeric::parse(s).is_none() => {
                key.push(b':');
                key.extend_from_slice(s);
                Some(key)
            }
            _ => (convert::to_int(&value) != 0).then_some(key),
        }
    });

    let mut cached = persistent_key.as_ref().and_then(|key| interp.state::<Persistent>().0.borrow().get(key).cloned());
    // One the server has dropped is opened anew (`check_liveness`).
    if cached.as_ref().is_some_and(|dbh| !dbh.connection.is_alive()) {
        cached = None;
    }
    let dbh = match cached {
        Some(dbh) => dbh,
        None => {
            let connection: Box<dyn Connection> = match driver {
                "sqlite" => crate::ext::pdo_sqlite::connect(interp, rest, options)?,
                "mysql" => {
                    let bytes = |t: &Option<Str>| t.as_ref().map(|t| t.to_vec());
                    let (user, password) = (bytes(&username), bytes(&password));
                    crate::ext::pdo_mysql::connect(interp, rest, user.as_deref(), password.as_deref(), options)?
                }
                #[cfg(feature = "pdo_pgsql")]
                "pgsql" => {
                    let bytes = |t: &Option<Str>| t.as_ref().map(|t| t.to_vec());
                    let (user, password) = (bytes(&username), bytes(&password));
                    crate::ext::pdo_pgsql::connect(interp, rest, user.as_deref(), password.as_deref(), options)?
                }
                #[cfg(feature = "pdo_firebird")]
                "firebird" => {
                    let bytes = |t: &Option<Str>| t.as_ref().map(|t| t.to_vec());
                    let (user, password) = (bytes(&username), bytes(&password));
                    crate::ext::pdo_firebird::connect(interp, rest, user.as_deref(), password.as_deref(), options)?
                }
                #[cfg(feature = "pdo_dblib")]
                "dblib" => {
                    let bytes = |t: &Option<Str>| t.as_ref().map(|t| t.to_vec());
                    let (user, password) = (bytes(&username), bytes(&password));
                    crate::ext::pdo_dblib::connect(interp, rest, user.as_deref(), password.as_deref(), options)?
                }
                #[cfg(feature = "pdo_odbc")]
                "odbc" => {
                    let bytes = |t: &Option<Str>| t.as_ref().map(|t| t.to_vec());
                    let (user, password) = (bytes(&username), bytes(&password));
                    crate::ext::pdo_odbc::connect(interp, rest, user.as_deref(), password.as_deref(), options)?
                }
                _ => return Err(throw(interp, "could not find driver")),
            };
            let dbh = Rc::new(Dbh {
                driver_name: driver,
                connection,
                error_mode: Cell::new(ERRMODE_EXCEPTION),
                case: Cell::new(0),
                oracle_nulls: Cell::new(0),
                default_fetch: Cell::new(stmt::FETCH_BOTH),
                stringify: Cell::new(false),
                persistent: persistent_key.is_some(),
                objects: Cell::new(0),
                statement_class: RefCell::new((Rc::new(b"PDOStatement".to_vec()), None)),
                error_code: RefCell::new(String::new()),
                query_statement: RefCell::new(None),
            });
            if let Some(key) = persistent_key {
                interp.state::<Persistent>().0.borrow_mut().insert(key, dbh.clone());
            }
            dbh
        }
    };
    dbh.error_mode.set(option_long(options, ATTR_ERRMODE, ERRMODE_EXCEPTION));
    object.set_internal(Rc::new(Handle::new(dbh.clone())));
    if let Some(options) = options {
        for (key, slot) in options.iter() {
            if let Key::Int(attribute) = key {
                apply_attribute(interp, &dbh, &function, *attribute, slot.get(), 4)?;
            }
        }
    }
    Ok(Value::Object(object))
}

fn begin_transaction(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, dbh) = dbh_of(interp, args)?;
    if dbh.connection.in_transaction() {
        return Err(throw(interp, "There is already an active transaction"));
    }
    let done = dbh.connection.begin(interp);
    finished(interp, args, &dbh, done)
}

fn commit(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, dbh) = dbh_of(interp, args)?;
    if !dbh.connection.in_transaction() {
        return Err(throw(interp, "There is no active transaction"));
    }
    let done = dbh.connection.commit(interp);
    finished(interp, args, &dbh, done)
}

fn roll_back(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, dbh) = dbh_of(interp, args)?;
    if !dbh.connection.in_transaction() {
        return Err(throw(interp, "There is no active transaction"));
    }
    let done = dbh.connection.roll_back(interp);
    finished(interp, args, &dbh, done)
}

fn finished(interp: &Interp, args: &Args, dbh: &Dbh, done: super::Op<()>) -> Result<Value> {
    match done {
        Ok(()) => Ok(Value::Bool(true)),
        Err(fail) => {
            target(dbh).fail(interp, &args.function.name, fail)?;
            Ok(Value::Bool(false))
        }
    }
}

fn in_transaction(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, dbh) = dbh_of(interp, args)?;
    Ok(Value::Bool(dbh.connection.in_transaction()))
}

/// An argument error worded as PHP's, though the text does not start with
/// "must".
fn argument_message(function: &str, number: usize, message: &str) -> String {
    let name = if number == 4 { "options" } else { "value" };
    format!("{function}(): Argument #{number} (${name}) {message}")
}

/// Sets one attribute; `number` is the argument the value came in.
fn apply_attribute(
    interp: &Interp,
    dbh: &Dbh,
    function: &str,
    attribute: i64,
    value: Value,
    number: usize,
) -> Result<bool> {
    let choice = |interp: &Interp, value: &Value, message: &str| -> Result<i64> {
        let chosen = long_attribute(interp, value)?;
        if (0..=2).contains(&chosen) {
            Ok(chosen)
        } else {
            Err(interp.value_error(argument_message(function, number, message)))
        }
    };
    match attribute {
        ATTR_ERRMODE => {
            dbh.error_mode.set(choice(interp, &value, "Error mode must be one of the PDO::ERRMODE_* constants")?);
        }
        ATTR_CASE => {
            dbh.case.set(choice(interp, &value, "Case folding mode must be one of the PDO::CASE_* constants")?);
        }
        ATTR_ORACLE_NULLS => {
            let message = "PDO::ATTR_ORACLE_NULLS must be one of the PDO::NULL_* constants";
            dbh.oracle_nulls.set(choice(interp, &value, message)?);
        }
        ATTR_DEFAULT_FETCH_MODE => {
            let mode = match &value {
                Value::Array(list) => {
                    if let Some(Value::Int(first)) = list.get(&Key::Int(0))
                        && (first == stmt::FETCH_INTO || first == stmt::FETCH_CLASS)
                    {
                        return Err(interp.value_error(argument_message(
                            function,
                            number,
                            "PDO::FETCH_INTO and PDO::FETCH_CLASS cannot be set as the default fetch mode",
                        )));
                    }
                    convert::to_int(&value)
                }
                _ => long_attribute(interp, &value)?,
            };
            if mode == stmt::FETCH_DEFAULT {
                let message = "Fetch mode must be a bitmask of PDO::FETCH_* constants";
                return Err(interp.value_error(argument_message(function, number, message)));
            }
            dbh.default_fetch.set(mode);
        }
        ATTR_STRINGIFY_FETCHES => {
            dbh.stringify.set(bool_attribute(interp, &value)?);
            if let Err(fail) = dbh.connection.set_attribute(interp, attribute, &value) {
                target(dbh).fail(interp, function, fail)?;
            }
        }
        ATTR_STATEMENT_CLASS => {
            if dbh.persistent {
                let message = "PDO::ATTR_STATEMENT_CLASS cannot be used with persistent PDO instances";
                target(dbh).raise(interp, function, "HY000", Some(message))?;
                return Ok(false);
            }
            let chosen = statement_class(interp, &value, &|interp, type_error, message| {
                let message = argument_message(function, number, message);
                if type_error { interp.type_error(message) } else { interp.value_error(message) }
            })?;
            let old = dbh.statement_class.replace(chosen);
            drop(old);
        }
        _ => {
            dbh.clear_error();
            match dbh.connection.set_attribute(interp, attribute, &value) {
                Ok(true) => {}
                Ok(false) => {
                    target(dbh).report(interp, function)?;
                    return Ok(false);
                }
                Err(fail) => {
                    target(dbh).fail(interp, function, fail)?;
                    return Ok(false);
                }
            }
        }
    }
    Ok(true)
}

/// Reads `[class name, constructor arguments]`. `refuse` words an error:
/// whether it is a TypeError, and its message.
fn statement_class(
    interp: &Interp,
    value: &Value,
    refuse: &dyn Fn(&Interp, bool, &str) -> crate::control::Unwind,
) -> Result<(Str, Option<Value>)> {
    let Value::Array(list) = value else {
        return Err(refuse(
            interp,
            true,
            &format!("PDO::ATTR_STATEMENT_CLASS value must be of type array, {} given", value.type_name()),
        ));
    };
    let Some(name) = list.get(&Key::Int(0)) else {
        let message = "PDO::ATTR_STATEMENT_CLASS value must be an array with the format array(classname, constructor_args)";
        return Err(refuse(interp, false, message));
    };
    let class = match &name {
        Value::String(name) => interp.autoload_class(name)?,
        _ => None,
    };
    let Some(class) = class else {
        return Err(refuse(interp, true, "PDO::ATTR_STATEMENT_CLASS class must be a valid class"));
    };
    if !class.is_a(interp.require_class(b"PDOStatement")?.id) {
        return Err(refuse(interp, true, "PDO::ATTR_STATEMENT_CLASS class must be derived from PDOStatement"));
    }
    if let Some(constructor) = class.method(b"__construct")
        && constructor.visibility == blitz_syntax::ast::Visibility::Public
    {
        return Err(refuse(interp, true, "User-supplied statement class cannot have a public constructor"));
    }
    let arguments = list.get(&Key::Int(1));
    if let Some(arguments) = &arguments
        && !matches!(arguments, Value::Array(_))
    {
        let message = format!(
            "PDO::ATTR_STATEMENT_CLASS constructor_args must be of type ?array, {} given",
            arguments.type_name()
        );
        return Err(refuse(interp, true, &message));
    }
    Ok((class.name.clone(), arguments))
}

fn set_attribute(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, dbh) = dbh_of(interp, args)?;
    dbh.clear_error();
    let done = apply_attribute(interp, &dbh, &args.function.name, args.int(0), args.get(1), 2)?;
    Ok(Value::Bool(done))
}

fn get_attribute(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, dbh) = dbh_of(interp, args)?;
    dbh.clear_error();
    let attribute = args.int(0);
    Ok(match attribute {
        ATTR_PERSISTENT => Value::Bool(dbh.persistent),
        ATTR_CASE => Value::Int(dbh.case.get()),
        ATTR_ORACLE_NULLS => Value::Int(dbh.oracle_nulls.get()),
        ATTR_ERRMODE => Value::Int(dbh.error_mode.get()),
        ATTR_DRIVER_NAME => Value::from(dbh.driver_name),
        ATTR_STATEMENT_CLASS => {
            let (name, arguments) = dbh.statement_class.borrow().clone();
            value_list(std::iter::once(Value::String(name)).chain(arguments))
        }
        ATTR_DEFAULT_FETCH_MODE => Value::Int(dbh.default_fetch.get()),
        ATTR_STRINGIFY_FETCHES => Value::Bool(dbh.stringify.get()),
        _ => match dbh.connection.attribute(interp, attribute) {
            Ok(Some(value)) => value,
            Ok(None) => {
                let message = "driver does not support that attribute";
                target(&dbh).raise(interp, &args.function.name, "IM001", Some(message))?;
                Value::Bool(false)
            }
            Err(fail) => {
                target(&dbh).fail(interp, &args.function.name, fail)?;
                Value::Bool(false)
            }
        },
    })
}

/// The statement text of a method, which may not be empty.
fn query_text(interp: &Interp, args: &Args, parameter: &str) -> Result<Str> {
    let text = args.str(0);
    if text.is_empty() {
        let function = &args.function.name;
        return Err(interp.value_error(format!("{function}(): Argument #1 (${parameter}) must not be empty")));
    }
    Ok(text)
}

fn exec(interp: &Interp, args: &mut Args) -> Result<Value> {
    let sql = query_text(interp, args, "statement")?;
    let (_, dbh) = dbh_of(interp, args)?;
    dbh.clear_error();
    match dbh.connection.exec(interp, &sql) {
        Ok(changed) => Ok(Value::Int(changed)),
        Err(fail) => {
            target(&dbh).fail(interp, &args.function.name, fail)?;
            Ok(Value::Bool(false))
        }
    }
}

/// The object of a new statement, before it is prepared.
fn new_statement(interp: &Interp, class: &(Str, Option<Value>)) -> Result<(Object, Rc<Class>)> {
    let (name, arguments) = class;
    let class = interp.require_class(name)?;
    if arguments.is_some() && class.method(b"__construct").is_none() {
        return Err(interp.error("User-supplied statement does not accept constructor arguments"));
    }
    Ok((interp.instantiate(&class)?, class))
}

/// Gives the statement its query text and runs its class's constructor.
fn construct_statement(
    interp: &Interp,
    object: &Object,
    class: &Rc<Class>,
    query: Str,
    arguments: &Option<Value>,
) -> Result<()> {
    object.props.borrow_mut().set_str("queryString", Value::String(query));
    if let Some(constructor) = class.method(b"__construct").cloned() {
        let passed = match arguments {
            Some(Value::Array(list)) => stmt::passed_arguments(interp, list)?,
            _ => Vec::new(),
        };
        interp.call_method(&constructor, Some(object.clone()), class.id, passed)?;
    }
    Ok(())
}

/// Reports why a statement could not be prepared. Where the text itself was
/// refused, the failed call reports the state once more (`PDO_HANDLE_DBH_ERR`
/// after `pdo_raise_impl_error`).
fn refuse_statement(interp: &Interp, dbh: &Dbh, function: &str, fail: Fail) -> Result<()> {
    let state = match &fail {
        Fail::Pdo(state, _) => Some(*state),
        _ => None,
    };
    target(dbh).fail(interp, function, fail)?;
    if let Some(state) = state {
        target(dbh).fail(interp, function, Fail::Driver(state.into()))?;
    }
    Ok(())
}

fn prepare(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, dbh) = dbh_of(interp, args)?;
    let sql = query_text(interp, args, "query")?;
    dbh.clear_error();
    let options = args.array(1);
    let class = match options.get(&Key::Int(ATTR_STATEMENT_CLASS)) {
        Some(value) => statement_class(interp, &value, &|interp, type_error, message| {
            if type_error { interp.type_error(message) } else { interp.value_error(message) }
        })?,
        None => dbh.statement_class.borrow().clone(),
    };
    let (statement, declared) = new_statement(interp, &class)?;
    match dbh.connection.prepare(interp, &sql, Some(&options)) {
        Ok(driver) => {
            statement.set_internal(Rc::new(Stmt::new(dbh.clone(), Some(object), sql.clone(), driver)));
            construct_statement(interp, &statement, &declared, sql, &class.1)?;
            Ok(Value::Object(statement))
        }
        Err(fail) => {
            refuse_statement(interp, &dbh, &args.function.name, fail)?;
            Ok(Value::Bool(false))
        }
    }
}

fn query(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, dbh) = dbh_of(interp, args)?;
    let sql = query_text(interp, args, "query")?;
    dbh.clear_error();
    let function = args.function.name.clone();
    let class = dbh.statement_class.borrow().clone();
    let (statement, declared) = new_statement(interp, &class)?;
    let driver = match dbh.connection.prepare(interp, &sql, None) {
        Ok(driver) => driver,
        Err(fail) => {
            refuse_statement(interp, &dbh, &function, fail)?;
            return Ok(Value::Bool(false));
        }
    };
    let prepared = Rc::new(Stmt::new(dbh.clone(), Some(object), sql.clone(), driver));
    statement.set_internal(prepared.clone());
    prepared.clear_error();
    let mode_set = match args.non_null(1) {
        Some(_) => prepared.setup_fetch_mode(interp, &function, args.int(1), 2, &args.rest(2))?,
        None => true,
    };
    if mode_set && prepared.run_unreported(interp, &function)? {
        construct_statement(interp, &statement, &declared, sql, &class.1)?;
        return Ok(Value::Object(statement));
    }
    // The connection reports the statement's error from now on.
    let released = prepared.release_connection_object();
    drop(released);
    *dbh.query_statement.borrow_mut() = Some(statement);
    prepared.report(interp, &function)?;
    Ok(Value::Bool(false))
}

fn last_insert_id(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, dbh) = dbh_of(interp, args)?;
    dbh.clear_error();
    let name = argument_text(args, 0);
    match dbh.connection.last_insert_id(interp, name.as_deref().map(Vec::as_slice)) {
        Ok(id) => Ok(Value::str(id)),
        Err(fail) => {
            target(&dbh).fail(interp, &args.function.name, fail)?;
            Ok(Value::Bool(false))
        }
    }
}

/// The statement whose error the connection reports, if any.
fn failed_query(dbh: &Dbh) -> Option<Rc<Stmt>> {
    dbh.query_statement.borrow().as_ref().and_then(|o| o.internal::<Stmt>())
}

fn error_code(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, dbh) = dbh_of(interp, args)?;
    if let Some(statement) = failed_query(&dbh) {
        return Ok(Value::from(statement.state().as_str()));
    }
    let state = dbh.error_code.borrow();
    Ok(if state.is_empty() { Value::Null } else { Value::from(state.as_str()) })
}

fn error_info(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, dbh) = dbh_of(interp, args)?;
    let state = match failed_query(&dbh) {
        Some(statement) => statement.state(),
        None => dbh.error_code.borrow().clone(),
    };
    Ok(info_list(&dbh, &state))
}

/// `errorInfo()`: the state, the driver's code and message, or nulls.
pub fn info_list(dbh: &Dbh, state: &str) -> Value {
    let mut info = vec![Value::from(state)];
    if state != NO_ERROR
        && !state.is_empty()
        && let Some((code, message)) = dbh.connection.error_info()
    {
        info.push(Value::Int(code));
        info.push(Value::str(message));
        info.extend(dbh.connection.error_extra());
    }
    while info.len() < 3 {
        info.push(Value::Null);
    }
    value_list(info)
}

fn quote(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, dbh) = dbh_of(interp, args)?;
    dbh.clear_error();
    match dbh.connection.quote(interp, &args.str(0), args.int_or(1, PARAM_STR), dbh.error_mode.get()) {
        Ok(quoted) => Ok(Value::str(quoted)),
        Err(Fail::Quiet) => Ok(Value::Bool(false)),
        Err(fail) => {
            if dbh.error_mode.get() != ERRMODE_SILENT {
                target(&dbh).fail(interp, &args.function.name, fail)?;
            }
            Ok(Value::Bool(false))
        }
    }
}
