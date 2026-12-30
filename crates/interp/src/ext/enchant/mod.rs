//! The enchant extension: spell checking by libenchant-2, through
//! `blitz-enchant`. Without the library on the machine the extension is not
//! there.
//!
//! Behaviour follows php-src ext/enchant/enchant.c as built with libenchant 2
//! (BSD-3-Clause, The PHP Group and Contributors; see THIRD_PARTY_NOTICES.md).

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::ext::optional::Extension;
use crate::ext::standard::file::basedir;
use crate::interp::Interp;
use blitz_enchant::{Broker, Description, Dictionary, Provider};
use blitz_runtime::{Array, Object, Value};
use std::cell::RefCell;
use std::cmp::Ordering;
use std::rc::Rc;

pub use blitz_enchant::available;

pub const EXTENSION: Extension = Extension {
    name: "enchant",
    listed: true,
    functions: register,
    methods: |_| {},
    prelude: include_str!("enchant.php"),
    constants: include_str!("constants.tsv"),
    ini: &[],
    owns: |name| name.starts_with("enchant_"),
    start: |_| Ok(()),
    alter: |_, _, _| Ok(true),
};

/// The constant that tells which libenchant this is.
pub fn version_constant() -> Option<(&'static str, Value)> {
    blitz_enchant::version().map(|version| ("LIBENCHANT_VERSION", Value::str(version)))
}

/// What an `EnchantBroker` object holds: nothing once freed. Each dictionary
/// holds the broker too, which is how the open ones are counted.
struct BrokerObject(RefCell<Option<Rc<Broker>>>);

/// What an `EnchantDictionary` object holds: nothing once freed.
struct DictionaryObject(RefCell<Option<Dictionary>>);

fn register(table: &mut Table) {
    table.add("enchant_broker_init", broker_init);
    table.add("enchant_broker_free", broker_free);
    table.add("enchant_broker_get_error", broker_get_error);
    table.add("enchant_broker_set_dict_path", set_dict_path);
    table.add("enchant_broker_get_dict_path", get_dict_path);
    table.add("enchant_broker_list_dicts", list_dicts);
    table.add("enchant_broker_request_dict", request_dict);
    table.add("enchant_broker_request_pwl_dict", request_pwl_dict);
    table.add("enchant_broker_free_dict", free_dict);
    table.add("enchant_broker_dict_exists", dict_exists);
    table.add("enchant_broker_set_ordering", set_ordering);
    table.add("enchant_broker_describe", broker_describe);
    table.add("enchant_dict_quick_check", quick_check);
    table.add("enchant_dict_check", check);
    table.add("enchant_dict_suggest", suggest);
    table.add("enchant_dict_add", add);
    table.add("enchant_dict_remove", remove);
    table.add("enchant_dict_add_to_personal", add_to_personal);
    table.add("enchant_dict_add_to_session", add_to_session);
    table.add("enchant_dict_remove_from_session", remove_from_session);
    table.add("enchant_dict_is_added", is_added);
    table.add("enchant_dict_is_in_session", is_in_session);
    table.add("enchant_dict_store_replacement", store_replacement);
    table.add("enchant_dict_get_error", dict_get_error);
    table.add("enchant_dict_describe", dict_describe);
}

/// A string argument that the library reads as C does (`Z_PARAM_PATH`).
fn text(interp: &Interp, args: &Args, index: usize) -> Result<Vec<u8>> {
    let text = args.str(index).to_vec();
    if text.contains(&0) {
        return Err(interp.argument_value_error(args, index, "must not contain any null bytes"));
    }
    Ok(text)
}

fn not_empty(interp: &Interp, args: &Args, index: usize, text: &[u8]) -> Result<()> {
    if text.is_empty() {
        return Err(interp.argument_value_error(args, index, "must not be empty"));
    }
    Ok(())
}

/// An object equals only itself (`zend_objects_not_comparable`).
fn uncomparable(a: &Object, b: &Object) -> Option<Option<Ordering>> {
    Some(a.ptr_eq(b).then_some(Ordering::Equal))
}

fn broker_object(args: &Args) -> Option<Rc<BrokerObject>> {
    args.object(0).as_ref().and_then(Object::internal::<BrokerObject>)
}

/// The broker of the first argument (`PHP_ENCHANT_GET_BROKER`).
fn broker(interp: &Interp, args: &Args) -> Result<Rc<Broker>> {
    broker_object(args)
        .and_then(|object| object.0.borrow().clone())
        .ok_or_else(|| interp.value_error("Invalid or uninitialized EnchantBroker object"))
}

/// Calls on the dictionary of the first argument (`PHP_ENCHANT_GET_DICT`).
fn with_dictionary<T>(interp: &Interp, args: &Args, call: impl FnOnce(&Dictionary) -> T) -> Result<T> {
    if let Some(object) = args.object(0).as_ref().and_then(Object::internal::<DictionaryObject>)
        && let Some(dictionary) = object.0.borrow().as_ref()
    {
        return Ok(call(dictionary));
    }
    Err(interp.value_error("Invalid or uninitialized EnchantDictionary object"))
}

fn optional_string(text: Option<Vec<u8>>) -> Value {
    text.map_or(Value::Bool(false), Value::str)
}

fn strings(list: Vec<Vec<u8>>) -> Array {
    let mut array = Array::new();
    for text in list {
        array.push(Value::str(text));
    }
    array
}

fn record<const N: usize>(fields: [(&str, Vec<u8>); N]) -> Value {
    let mut array = Array::new();
    for (name, text) in fields {
        array.set_str(name, Value::str(text));
    }
    Value::array(array)
}

fn broker_init(interp: &Interp, _: &mut Args) -> Result<Value> {
    let Some(broker) = Broker::new() else {
        return Ok(Value::Bool(false));
    };
    let object = interp.new_internal_object(b"EnchantBroker")?;
    object.set_order(uncomparable);
    object.set_internal(Rc::new(BrokerObject(RefCell::new(Some(Rc::new(broker))))));
    Ok(Value::Object(object))
}

fn broker_free(interp: &Interp, args: &mut Args) -> Result<Value> {
    let open = Rc::strong_count(&broker(interp, args)?) > 2;
    if open {
        return Err(interp.error("Cannot free EnchantBroker object with open EnchantDictionary objects"));
    }
    if let Some(object) = broker_object(args) {
        let old = object.0.take();
        drop(old);
    }
    Ok(Value::Bool(true))
}

fn broker_get_error(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(optional_string(broker(interp, args)?.error()))
}

// libenchant 2 has no dictionary paths to set or to ask for: both functions
// only take their arguments.
fn set_dict_path(interp: &Interp, args: &mut Args) -> Result<Value> {
    text(interp, args, 2)?;
    Ok(Value::Null)
}

fn get_dict_path(_: &Interp, _: &mut Args) -> Result<Value> {
    Ok(Value::Null)
}

fn list_dicts(interp: &Interp, args: &mut Args) -> Result<Value> {
    let mut list = Array::new();
    for Description { language, provider } in broker(interp, args)?.dictionaries() {
        list.push(record([
            ("lang_tag", language),
            ("provider_name", provider.name),
            ("provider_desc", provider.description),
            ("provider_file", provider.file),
        ]));
    }
    Ok(Value::array(list))
}

fn broker_describe(interp: &Interp, args: &mut Args) -> Result<Value> {
    let mut list = Array::new();
    for Provider { name, description, file } in broker(interp, args)?.providers() {
        list.push(record([("name", name), ("desc", description), ("file", file)]));
    }
    Ok(Value::array(list))
}

/// A new `EnchantDictionary`, or false if the library gave none.
fn dictionary_object(interp: &Interp, dictionary: Option<Dictionary>) -> Result<Value> {
    let Some(dictionary) = dictionary else {
        return Ok(Value::Bool(false));
    };
    let object = interp.new_internal_object(b"EnchantDictionary")?;
    object.set_order(uncomparable);
    object.set_internal(Rc::new(DictionaryObject(RefCell::new(Some(dictionary)))));
    Ok(Value::Object(object))
}

fn request_dict(interp: &Interp, args: &mut Args) -> Result<Value> {
    let tag = text(interp, args, 1)?;
    let broker = broker(interp, args)?;
    not_empty(interp, args, 1, &tag)?;
    dictionary_object(interp, broker.dictionary(&tag))
}

fn request_pwl_dict(interp: &Interp, args: &mut Args) -> Result<Value> {
    let file = text(interp, args, 1)?;
    if !basedir::allowed(interp, &args.function.name, &file)? {
        return Ok(Value::Bool(false));
    }
    let broker = broker(interp, args)?;
    dictionary_object(interp, broker.word_list(&file))
}

fn free_dict(interp: &Interp, args: &mut Args) -> Result<Value> {
    with_dictionary(interp, args, |_| ())?;
    if let Some(object) = args.object(0).as_ref().and_then(Object::internal::<DictionaryObject>) {
        let old = object.0.take();
        drop(old);
    }
    Ok(Value::Bool(true))
}

fn dict_exists(interp: &Interp, args: &mut Args) -> Result<Value> {
    let tag = text(interp, args, 1)?;
    let broker = broker(interp, args)?;
    not_empty(interp, args, 1, &tag)?;
    Ok(Value::Bool(broker.dictionary_exists(&tag)))
}

fn set_ordering(interp: &Interp, args: &mut Args) -> Result<Value> {
    let tag = text(interp, args, 1)?;
    let ordering = text(interp, args, 2)?;
    let broker = broker(interp, args)?;
    not_empty(interp, args, 1, &tag)?;
    not_empty(interp, args, 2, &ordering)?;
    broker.set_ordering(&tag, &ordering);
    Ok(Value::Bool(true))
}

/// Writes to the by-reference `$suggestions`; a typed property it refers to
/// must take an array (`zend_try_array_init`).
fn assign_suggestions(interp: &Interp, args: &mut Args, list: Vec<Vec<u8>>) -> Result<()> {
    let cell = args.cell(2);
    let value = interp.typed_reference_value(&cell, Value::array(strings(list)))?;
    let old = cell.replace(value);
    drop(old);
    Ok(())
}

fn quick_check(interp: &Interp, args: &mut Args) -> Result<Value> {
    let word = text(interp, args, 1)?;
    let wanted = args.len() > 2;
    if wanted {
        assign_suggestions(interp, args, Vec::new())?;
    }
    let (right, suggestions) = with_dictionary(interp, args, |dictionary| {
        let right = dictionary.check(&word) <= 0;
        let suggestions = if !right && wanted { dictionary.suggest(&word) } else { Vec::new() };
        (right, suggestions)
    })?;
    if !suggestions.is_empty() {
        assign_suggestions(interp, args, suggestions)?;
    }
    Ok(Value::Bool(right))
}

fn check(interp: &Interp, args: &mut Args) -> Result<Value> {
    let word = text(interp, args, 1)?;
    Ok(Value::Bool(with_dictionary(interp, args, |dictionary| dictionary.check(&word))? == 0))
}

fn suggest(interp: &Interp, args: &mut Args) -> Result<Value> {
    let word = text(interp, args, 1)?;
    let found = with_dictionary(interp, args, |dictionary| dictionary.suggest(&word))?;
    Ok(Value::array(strings(found)))
}

fn add(interp: &Interp, args: &mut Args) -> Result<Value> {
    let word = text(interp, args, 1)?;
    with_dictionary(interp, args, |dictionary| dictionary.add(&word))?;
    Ok(Value::Null)
}

fn add_to_personal(interp: &Interp, args: &mut Args) -> Result<Value> {
    add(interp, args)
}

fn remove(interp: &Interp, args: &mut Args) -> Result<Value> {
    let word = text(interp, args, 1)?;
    with_dictionary(interp, args, |dictionary| dictionary.remove(&word))?;
    Ok(Value::Null)
}

fn add_to_session(interp: &Interp, args: &mut Args) -> Result<Value> {
    let word = text(interp, args, 1)?;
    with_dictionary(interp, args, |dictionary| dictionary.add_to_session(&word))?;
    Ok(Value::Null)
}

fn remove_from_session(interp: &Interp, args: &mut Args) -> Result<Value> {
    let word = text(interp, args, 1)?;
    with_dictionary(interp, args, |dictionary| dictionary.remove_from_session(&word))?;
    Ok(Value::Null)
}

fn is_added(interp: &Interp, args: &mut Args) -> Result<Value> {
    let word = text(interp, args, 1)?;
    Ok(Value::Bool(with_dictionary(interp, args, |dictionary| dictionary.is_added(&word))?))
}

fn is_in_session(interp: &Interp, args: &mut Args) -> Result<Value> {
    is_added(interp, args)
}

fn store_replacement(interp: &Interp, args: &mut Args) -> Result<Value> {
    let misspelled = text(interp, args, 1)?;
    let correct = text(interp, args, 2)?;
    with_dictionary(interp, args, |dictionary| dictionary.store_replacement(&misspelled, &correct))?;
    Ok(Value::Null)
}

fn dict_get_error(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(optional_string(with_dictionary(interp, args, Dictionary::error)?))
}

fn dict_describe(interp: &Interp, args: &mut Args) -> Result<Value> {
    let description = with_dictionary(interp, args, Dictionary::describe)?;
    Ok(description.map_or(Value::Null, |Description { language, provider }| {
        record([("lang", language), ("name", provider.name), ("desc", provider.description), ("file", provider.file)])
    }))
}
