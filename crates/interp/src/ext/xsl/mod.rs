//! The xsl extension: `XSLTProcessor`, on libxslt.
//!
//! Behaviour and messages follow php-src ext/xsl (BSD-3-Clause, The PHP Group
//! and Contributors; see THIRD_PARTY_NOTICES.md).

use crate::builtin::{declared, Args, Builtin, Handler};
use crate::control::{Result, Unwind};
use crate::ext::dom::callbacks::Callbacks;
use crate::ext::dom::{self, NodeObject};
use crate::ext::libxml::{self, Report};
use crate::ext::optional::Extension;
use crate::interp::Interp;
use blitz_libxml::xslt::{duplicate, Settings, Stylesheet};
use blitz_libxml::{Call, Node, NodeType, Ns, XPathValue};
use blitz_runtime::convert::{to_bool, to_int};
use blitz_runtime::{Key, Object, Str, Value};
use indexmap::IndexMap;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub const EXTENSION: Extension = Extension {
    name: "xsl",
    listed: true,
    functions: |_| {},
    methods,
    prelude: include_str!("xsl.php"),
    constants: include_str!("constants.tsv"),
    ini: &[],
    owns: |_| false,
    start: |_| Ok(()),
    alter: |_, _, _| Ok(true),
};

/// What an `XSLTProcessor` holds beside its properties.
struct Processor {
    stylesheet: RefCell<Option<Rc<Stylesheet>>>,
    /// By name, in Clark notation where there is a namespace.
    parameters: RefCell<IndexMap<Vec<u8>, Str>>,
    security: Cell<i64>,
    profile: RefCell<Option<Str>>,
    callbacks: Callbacks,
    /// The transformations under way.
    running: Cell<u32>,
}

fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    let list: [(&str, Handler); 13] = [
        ("importStylesheet", import_stylesheet),
        ("transformToDoc", transform_to_doc),
        ("transformToUri", transform_to_uri),
        ("transformToXml", transform_to_xml),
        ("setParameter", set_parameter),
        ("getParameter", get_parameter),
        ("removeParameter", remove_parameter),
        ("hasExsltSupport", |_, _| Ok(Value::Bool(true))),
        ("registerPHPFunctions", register_php_functions),
        ("registerPHPFunctionNS", register_php_function_ns),
        ("setProfiling", set_profiling),
        ("setSecurityPrefs", set_security_prefs),
        ("getSecurityPrefs", get_security_prefs),
    ];
    for (name, handler) in list {
        let name = format!("XSLTProcessor::{name}");
        table.insert(name.clone(), Rc::new(declared(&name, handler)));
    }
}

fn this(interp: &Interp, args: &Args) -> Result<(Object, Rc<Processor>)> {
    let object = dom::this_object(interp, args)?;
    let state = object.internal::<Processor>().unwrap_or_else(|| {
        let state = Rc::new(Processor {
            stylesheet: RefCell::default(),
            parameters: RefCell::default(),
            // Writing files, making directories and writing to the network.
            security: Cell::new(44),
            profile: RefCell::default(),
            callbacks: Callbacks::default(),
            running: Cell::new(0),
        });
        object.set_internal(Rc::clone(&state) as Rc<dyn std::any::Any>);
        state
    });
    Ok((object, state))
}

fn value_error(interp: &Interp, args: &Args, index: usize, text: &str) -> Unwind {
    let parameter = args.function.params.get(index).map_or("", |p| p.name.as_str());
    interp.value_error(format!("{}(): Argument #{} (${parameter}) {text}", args.function.name, index + 1))
}

fn type_error(interp: &Interp, args: &Args, index: usize, text: &str) -> Unwind {
    let parameter = args.function.params.get(index).map_or("", |p| p.name.as_str());
    interp.type_error(format!("{}(): Argument #{} (${parameter}) {text}", args.function.name, index + 1))
}

/// The node an argument stands for: of the DOM or of SimpleXML.
fn node_argument(interp: &Interp, args: &Args, index: usize) -> Result<Node> {
    let object = args.object(index);
    let node = object.as_ref().and_then(|object| match object.internal::<NodeObject>() {
        Some(_) => dom::node_of(interp, object).ok(),
        None => crate::ext::simplexml::node_of(object),
    });
    node.ok_or_else(|| type_error(interp, args, index, "must be a valid XML node"))
}

/// A document of the living DOM keeps namespace declarations as attributes,
/// which the library does not read as such. They are declared for the time of
/// the copy, which is returned.
fn copy_with_namespaces(document: &Node) -> Option<Node> {
    const XMLNS: &[u8] = b"http://www.w3.org/2000/xmlns/";
    let mut declared = Vec::new();
    let mut pending = vec![document.clone()];
    while let Some(node) = pending.pop() {
        for child in node.children() {
            if child.kind() != NodeType::Element {
                continue;
            }
            for attribute in child.attributes() {
                if let Some(ns) = attribute.ns()
                    && ns.href == XMLNS
                {
                    let prefix = ns.prefix.map(|_| attribute.name());
                    if child.declare_ns(&Ns { prefix: prefix.clone(), href: attribute.content() }).is_some() {
                        declared.push((child.clone(), prefix));
                    }
                }
            }
            pending.push(child);
        }
    }
    let copy = duplicate(document);
    for (element, prefix) in declared {
        element.remove_declaration(prefix.as_deref());
    }
    copy
}

fn import_stylesheet(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, state) = this(interp, args)?;
    if state.running.get() > 0 {
        return Err(interp.error("Cannot call XSLTProcessor::importStylesheet() while a transformation is in progress"));
    }
    let mut node = node_argument(interp, args, 0)?;
    if let Some(copy) = cloned_by_script(interp, args, &node)? {
        node = copy;
    }
    let settings = dom::settings(&node);
    if settings.hidden.get() {
        return Err(value_error(interp, args, 0, "must be part of a document"));
    }
    if settings.modern.get()
        && let Some(copy) = copy_with_namespaces(&node.document())
    {
        node = copy;
    }
    let function = args.function.name.clone();
    let parsed = libxml::run(interp, &function, Report::Plain, |loader| Stylesheet::parse(&node, loader))?;
    let Some(stylesheet) = parsed else {
        return Ok(Value::Bool(false));
    };
    state.stylesheet.replace(Some(Rc::new(stylesheet)));
    Ok(Value::Bool(true))
}

/// PHP parses a clone of the document. That shows when the script has a
/// `__clone` of its own, which is run here; the clone it made is returned.
fn cloned_by_script(interp: &Interp, args: &Args, node: &Node) -> Result<Option<Node>> {
    let owner = match node.kind() {
        NodeType::Document | NodeType::HtmlDocument => args.get(0),
        _ => dom::wrap(interp, &node.document())?,
    };
    let Value::Object(object) = &owner else { return Ok(None) };
    let class = interp.class_of(object);
    let own = class.method(b"__clone").is_some_and(|method| !interp.class(method.class_id).internal);
    if !own {
        return Ok(None);
    }
    let Value::Object(copy) = interp.clone_value(owner.clone(), None, None)? else { return Ok(None) };
    let document = dom::node_of(interp, &copy)?;
    if copy.handle_count() > 1 || dom::held_below(&document) {
        return Err(value_error(interp, args, 0, "must not have its clone retained by __clone()"));
    }
    Ok(Some(document))
}

/// Transforms the document of the first argument; `None` when that fails.
fn apply(interp: &Interp, args: &mut Args) -> Result<(Option<Node>, Rc<Stylesheet>)> {
    let (object, state) = this(interp, args)?;
    let source = node_argument(interp, args, 0)?;
    let stylesheet = state.stylesheet.borrow().clone();
    let function = args.function.name.clone();
    let Some(stylesheet) = stylesheet else {
        return Err(interp.error(format!("{function}() can only be called after a stylesheet has been imported")));
    };
    // A property that was unset reads as nothing.
    let property = |name: &str| -> Result<Value> {
        Ok(interp.quiet_property(&object, &Str::new(name.as_bytes().to_vec()))?.unwrap_or(Value::Null))
    };
    let copy_source = to_bool(&property("cloneDocument")?);
    let xinclude = to_bool(&property("doXInclude")?);
    let max_depth = to_int(&property("maxTemplateDepth")?);
    let max_vars = to_int(&property("maxTemplateVars")?);
    let profile = match state.profile.borrow().clone() {
        Some(path) => crate::ext::standard::file::basedir::checked(interp, &function, &path)?,
        None => None,
    };
    let parameters: Vec<(Vec<u8>, Vec<u8>)> =
        state.parameters.borrow().iter().map(|(name, value)| (name.clone(), value.to_vec())).collect();
    let callbacks = state.callbacks.clone();
    let custom = callbacks.custom_names();
    let source_settings: Rc<dyn std::any::Any> = source.document_data::<dom::Settings>();
    let mut thrown: Option<Unwind> = None;
    state.running.set(state.running.get() + 1);
    let outcome = {
        let mut call = |which: Call<'_>, values: Vec<XPathValue>| {
            if thrown.is_some() {
                return None;
            }
            match callbacks.dispatch(interp, which, values) {
                Ok(value) => value,
                Err(unwind) => {
                    thrown = Some(unwind);
                    None
                }
            }
        };
        let settings = Settings {
            parameters: &parameters,
            xinclude,
            max_depth: i32::try_from(max_depth).unwrap_or(i32::MAX),
            max_vars: i32::try_from(max_vars).unwrap_or(i32::MAX),
            security: state.security.get(),
            profile: profile.as_deref(),
            custom: &custom,
            copy_source,
        };
        libxml::run(interp, &function, Report::Plain, |loader| {
            stylesheet.apply(&source, &source_settings, &settings, &mut call, loader)
        })
    };
    // Objects that the callbacks let go of are destroyed while the
    // transformation still counts as under way.
    let destroyed = interp.run_destructors();
    state.running.set(state.running.get() - 1);
    let outcome = outcome?;
    destroyed?;
    if let Some(unwind) = thrown {
        return Err(unwind);
    }
    if let Some(name) = outcome.refused_parameter {
        let name = String::from_utf8_lossy(&name);
        interp.warning(format!("{function}(): Could not apply parameter \"{name}\""))?;
    }
    if outcome.insecure {
        interp.warning(format!(
            "{function}(): Can't set libxslt security properties, not doing transformation for security reasons"
        ))?;
    }
    Ok((outcome.result, stylesheet))
}

fn transform_to_doc(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (result, _) = apply(interp, args)?;
    let Some(result) = result else {
        return Ok(Value::Bool(false));
    };
    if args.non_null(1).is_none() {
        return dom::wrap(interp, &result);
    }
    let name = args.str(1);
    let Some(wanted) = interp.autoload_class(&name)? else {
        let shown = String::from_utf8_lossy(&name);
        return Err(type_error(interp, args, 1, &format!("must be a valid class name or null, \"{shown}\" given")));
    };
    // The class has to belong to the family of the document given.
    let Some(source) = args.object(0) else {
        return Ok(Value::Bool(false));
    };
    let given = source.class_name();
    let mut root = interp.find_class(&given);
    while let Some(parent) = root.as_ref().and_then(|class| class.parent.clone()) {
        root = Some(parent);
    }
    if !root.is_some_and(|root| interp.instance_of_name(wanted.id, &root.name)) {
        let (given, wanted) = (String::from_utf8_lossy(&given), String::from_utf8_lossy(&name));
        return Err(type_error(
            interp,
            args,
            1,
            &format!("must be a class name compatible with {given}, {wanted} given"),
        ));
    }
    let object = interp.instantiate(&wanted)?;
    if interp.instance_of_name(wanted.id, b"SimpleXMLElement") {
        crate::ext::simplexml::attach_document(&object, result);
    } else {
        dom::attach(&object, &result);
    }
    Ok(Value::Object(object))
}

fn transform_to_xml(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (result, stylesheet) = apply(interp, args)?;
    Ok(match result.and_then(|result| stylesheet.serialize(&result)) {
        Some(text) if text.is_empty() => Value::Null,
        Some(text) => Value::str(text),
        None => Value::Bool(false),
    })
}

fn transform_to_uri(interp: &Interp, args: &mut Args) -> Result<Value> {
    let uri = args.str(1);
    if uri.contains(&0) {
        return Err(value_error(interp, args, 1, "must not contain any null bytes"));
    }
    let (result, stylesheet) = apply(interp, args)?;
    let Some(text) = result.and_then(|result| stylesheet.serialize(&result)) else {
        return Ok(Value::Int(-1));
    };
    let written = libxml::write_file(interp, &args.function.name, &uri, &text)?;
    Ok(Value::Int(written.map_or(-1, |length| length as i64)))
}

/// The name a parameter is kept under.
fn parameter_name(interp: &Interp, args: &Args, namespace: &[u8], name: &[u8]) -> Result<Vec<u8>> {
    if namespace.is_empty() {
        return Ok(name.to_vec());
    }
    if name.starts_with(b"{") {
        return Err(value_error(interp, args, 1, "must not use clark notation when argument #1 ($namespace) is not empty"));
    }
    if !name.starts_with(b":") && name.contains(&b':') {
        return Err(value_error(interp, args, 1, "must not be a QName when argument #1 ($namespace) is not empty"));
    }
    Ok([b"{", namespace, b"}", name].concat())
}

fn without_nulls(interp: &Interp, args: &Args, index: usize) -> Result<Str> {
    let text = args.str(index);
    if text.contains(&0) {
        return Err(value_error(interp, args, index, "must not contain any null bytes"));
    }
    Ok(text)
}

fn set_parameter(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, state) = this(interp, args)?;
    let namespace = without_nulls(interp, args, 0)?;
    if let Value::Array(entries) = args.get(1) {
        if args.non_null(2).is_some() {
            return Err(value_error(interp, args, 2, "must be null when argument #2 ($name) is an array"));
        }
        for (key, value) in entries.pairs() {
            let Key::Str(name) = key else {
                return Err(type_error(interp, args, 1, "must contain only string keys"));
            };
            if name.contains(&0) {
                return Err(value_error(interp, args, 2, "must not contain keys with any null bytes"));
            }
            let name = parameter_name(interp, args, &namespace, &name)?;
            let value = interp.to_string(&value)?;
            if value.contains(&0) {
                return Err(value_error(interp, args, 2, "must not contain values with any null bytes"));
            }
            state.parameters.borrow_mut().insert(name, value);
        }
        return Ok(Value::Bool(true));
    }
    if args.non_null(2).is_none() {
        return Err(value_error(interp, args, 2, "cannot be null when argument #2 ($name) is a string"));
    }
    let value = without_nulls(interp, args, 2)?;
    let name = without_nulls(interp, args, 1)?;
    let name = parameter_name(interp, args, &namespace, &name)?;
    state.parameters.borrow_mut().insert(name, value);
    Ok(Value::Bool(true))
}

fn get_parameter(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, state) = this(interp, args)?;
    let namespace = without_nulls(interp, args, 0)?;
    let name = without_nulls(interp, args, 1)?;
    let name = parameter_name(interp, args, &namespace, &name)?;
    let found = state.parameters.borrow().get(&name).cloned();
    Ok(found.map_or(Value::Bool(false), Value::String))
}

fn remove_parameter(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, state) = this(interp, args)?;
    let namespace = without_nulls(interp, args, 0)?;
    let name = without_nulls(interp, args, 1)?;
    let name = parameter_name(interp, args, &namespace, &name)?;
    let removed = state.parameters.borrow_mut().shift_remove(&name).is_some();
    Ok(Value::Bool(removed))
}

fn register_php_functions(interp: &Interp, args: &mut Args) -> Result<Value> {
    this(interp, args)?.1.callbacks.register_functions(interp, args)?;
    Ok(Value::Null)
}

fn register_php_function_ns(interp: &Interp, args: &mut Args) -> Result<Value> {
    this(interp, args)?.1.callbacks.register_function(interp, args, "http://php.net/xsl")?;
    Ok(Value::Null)
}

fn set_profiling(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, state) = this(interp, args)?;
    let path = match args.non_null(0) {
        Some(_) => Some(without_nulls(interp, args, 0)?),
        None => None,
    };
    state.profile.replace(path);
    Ok(Value::Bool(true))
}

fn set_security_prefs(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, state) = this(interp, args)?;
    Ok(Value::Int(state.security.replace(args.int(0))))
}

fn get_security_prefs(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, state) = this(interp, args)?;
    Ok(Value::Int(state.security.get()))
}
