//! ext/xml: the event parser `XMLParser`. Follows PHP's `ext/xml/xml.c` and
//! its libxml2 layer `compat.c`, see THIRD_PARTY_NOTICES.md.

mod errors;
mod events;
mod handlers;
mod structure;

use crate::builtin::{Args, Table};
use crate::call::callable::Target;
use crate::control::Result;
use crate::interp::Interp;
use blitz_libxml::SaxParser;
use blitz_syntax::ast::CastKind;
use blitz_runtime::{Object, Str, Value};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use structure::Structure;

pub const PRELUDE: &str = include_str!("xml.php");

/// The handlers a parser can have.
#[derive(Clone, Copy)]
enum Kind {
    Start,
    End,
    Text,
    Instruction,
    Default,
    UnparsedEntity,
    Notation,
    ExternalEntity,
    StartNamespace,
    EndNamespace,
}

impl Kind {
    const ALL: [Kind; 10] = [
        Kind::Start,
        Kind::End,
        Kind::Text,
        Kind::Instruction,
        Kind::Default,
        Kind::UnparsedEntity,
        Kind::Notation,
        Kind::ExternalEntity,
        Kind::StartNamespace,
        Kind::EndNamespace,
    ];
}

struct Handler {
    target: Target,
    /// The name it was given by, when it stands for a method of the object.
    method: Option<Str>,
}

#[derive(Default)]
struct Slot {
    /// Set by the first call of the setter, even one that gives no handler.
    /// What has no handler then no longer reaches the default handler.
    installed: bool,
    handler: Option<Handler>,
}

#[derive(Clone, Copy, PartialEq)]
enum Encoding {
    Utf8,
    Latin1,
    Ascii,
}

impl Encoding {
    fn named(name: &[u8]) -> Option<Encoding> {
        [Encoding::Latin1, Encoding::Ascii, Encoding::Utf8]
            .into_iter()
            .find(|e| name.eq_ignore_ascii_case(e.name().as_bytes()))
    }

    fn name(self) -> &'static str {
        match self {
            Encoding::Utf8 => "UTF-8",
            Encoding::Latin1 => "ISO-8859-1",
            Encoding::Ascii => "US-ASCII",
        }
    }
}

struct State {
    slots: [Slot; 10],
    object: Option<Object>,
    target: Encoding,
    case_folding: bool,
    skip_white: bool,
    skip_tag_start: usize,
    parse_huge: bool,
    /// The depth of the element being read.
    level: usize,
    /// The number of the next entry noted in the index of a structure.
    counter: i64,
    structure: Option<Structure>,
}

pub struct Parser {
    sax: SaxParser,
    /// What `xml_parser_create_ns` puts between a namespace and a name.
    separator: Vec<u8>,
    parsing: Cell<bool>,
    state: RefCell<State>,
}

pub fn register(table: &mut Table) {
    table.add("xml_parser_create", create);
    table.add("xml_parser_create_ns", create_ns);
    table.add("xml_parser_free", free);
    table.add("xml_parser_set_option", set_option);
    table.add("xml_parser_get_option", get_option);
    table.add("xml_parse", parse);
    table.add("xml_parse_into_struct", parse_into_struct);
    table.add("xml_get_error_code", error_code);
    table.add("xml_error_string", error_string);
    table.add("xml_get_current_line_number", line_number);
    table.add("xml_get_current_column_number", column_number);
    table.add("xml_get_current_byte_index", byte_index);
    handlers::register(table);
}

/// The parser an `XMLParser` argument holds.
fn parser(args: &Args) -> Rc<Parser> {
    let object = match args.values.first() {
        Some(Value::Object(object)) => object.internal::<Parser>(),
        _ => None,
    };
    // Only the two functions below make such objects.
    object.expect("an XMLParser")
}

fn create(interp: &Interp, args: &mut Args) -> Result<Value> {
    new_parser(interp, args, None)
}

fn create_ns(interp: &Interp, args: &mut Args) -> Result<Value> {
    let separator = if args.len() > 1 { args.str(1).to_vec() } else { b":".to_vec() };
    new_parser(interp, args, Some(separator))
}

fn new_parser(interp: &Interp, args: &Args, separator: Option<Vec<u8>>) -> Result<Value> {
    // The source encoding is found by the library; the argument only chooses
    // the encoding of what the handlers get.
    let target = match args.non_null(0) {
        None => Encoding::Utf8,
        Some(_) => match args.str(0).as_slice() {
            b"" => Encoding::Utf8,
            name => match Encoding::named(name) {
                Some(encoding) => encoding,
                None => {
                    return Err(interp.value_error(format!(
                        "{}(): Argument #1 ($encoding) is not a supported source encoding",
                        args.function.name
                    )));
                }
            },
        },
    };
    let Some(sax) = SaxParser::new(separator.is_some()) else {
        return Err(interp.error("Unable to create the XML parser"));
    };
    let state = State {
        slots: Default::default(),
        object: None,
        target,
        case_folding: true,
        skip_white: false,
        skip_tag_start: 0,
        parse_huge: false,
        level: 0,
        counter: 0,
        structure: None,
    };
    let parser = Parser {
        sax,
        separator: separator.unwrap_or_default(),
        parsing: Cell::new(false),
        state: RefCell::new(state),
    };
    let object = interp.new_internal_object(b"XMLParser")?;
    object.set_internal(Rc::new(parser));
    Ok(Value::Object(object))
}

fn free(interp: &Interp, args: &mut Args) -> Result<Value> {
    if parser(args).parsing.get() {
        interp.warning("xml_parser_free(): Parser cannot be freed while it is parsing")?;
        return Ok(Value::Bool(false));
    }
    Ok(Value::Bool(true))
}

const CASE_FOLDING: i64 = 1;
const TARGET_ENCODING: i64 = 2;
const SKIP_TAGSTART: i64 = 3;
const SKIP_WHITE: i64 = 4;
const PARSE_HUGE: i64 = 5;

fn set_option(interp: &Interp, args: &mut Args) -> Result<Value> {
    let parser = parser(args);
    let value = args.values.get(2).cloned().unwrap_or_default();
    if !matches!(value, Value::Bool(_) | Value::Int(_) | Value::String(_)) {
        interp.warning(format!(
            "xml_parser_set_option(): Argument #3 ($value) must be of type string|int|bool, {} given",
            value.type_name()
        ))?;
    }
    let truthy = blitz_runtime::convert::to_bool(&value);
    match args.int(1) {
        CASE_FOLDING => parser.state.borrow_mut().case_folding = truthy,
        SKIP_WHITE => parser.state.borrow_mut().skip_white = truthy,
        PARSE_HUGE => {
            if parser.parsing.get() {
                return Err(interp.error("Cannot change option XML_OPTION_PARSE_HUGE while parsing"));
            }
            parser.state.borrow_mut().parse_huge = truthy;
        }
        SKIP_TAGSTART => {
            let Value::Int(skip) = interp.cast(CastKind::Int, value)? else { return Ok(Value::Bool(false)) };
            if !(0..=i64::from(i32::MAX)).contains(&skip) {
                interp.warning(format!(
                    "xml_parser_set_option(): Argument #3 ($value) must be between 0 and {} for option XML_OPTION_SKIP_TAGSTART",
                    i32::MAX
                ))?;
                return Ok(Value::Bool(false));
            }
            parser.state.borrow_mut().skip_tag_start = skip as usize;
        }
        TARGET_ENCODING => {
            let name = interp.to_string(&value)?;
            let Some(encoding) = Encoding::named(&name) else {
                return Err(interp
                    .value_error("xml_parser_set_option(): Argument #3 ($value) is not a supported target encoding"));
            };
            parser.state.borrow_mut().target = encoding;
        }
        _ => return Err(unknown_option(interp, args)),
    }
    Ok(Value::Bool(true))
}

fn unknown_option(interp: &Interp, args: &Args) -> crate::control::Unwind {
    interp.value_error(format!("{}(): Argument #2 ($option) must be a XML_OPTION_* constant", args.function.name))
}

fn get_option(interp: &Interp, args: &mut Args) -> Result<Value> {
    let parser = parser(args);
    let state = parser.state.borrow();
    Ok(match args.int(1) {
        CASE_FOLDING => Value::Bool(state.case_folding),
        SKIP_TAGSTART => Value::Int(state.skip_tag_start as i64),
        SKIP_WHITE => Value::Bool(state.skip_white),
        PARSE_HUGE => Value::Bool(state.parse_huge),
        TARGET_ENCODING => Value::str(state.target.name()),
        _ => return Err(unknown_option(interp, args)),
    })
}

fn parse(interp: &Interp, args: &mut Args) -> Result<Value> {
    let parser = parser(args);
    if parser.parsing.get() {
        return Err(interp.error("Parser must not be called recursively"));
    }
    let data = args.str(1);
    let ok = events::run(interp, args, &parser, &data, args.bool(2))?;
    Ok(Value::Int(i64::from(ok)))
}

fn parse_into_struct(interp: &Interp, args: &mut Args) -> Result<Value> {
    let parser = parser(args);
    if parser.parsing.get() {
        interp.warning("xml_parse_into_struct(): Parser must not be called recursively")?;
        return Ok(Value::Bool(false));
    }
    let data = args.str(1);
    {
        let mut state = parser.state.borrow_mut();
        state.level = 0;
        state.structure = Some(Structure::default());
        for kind in [Kind::Start, Kind::End, Kind::Text] {
            state.slots[kind as usize].installed = true;
        }
    }
    // The variables are arrays from the start; one a handler has put another
    // kind of value in is left alone (`_xml_add_to_info`).
    let given: usize = if args.len() > 3 { 4 } else { 3 };
    for at in 2..given {
        let old = args.cell(at).replace(Value::array(blitz_runtime::Array::new()));
        drop(old);
    }
    let ok = events::run(interp, args, &parser, &data, true);
    let structure = parser.state.borrow_mut().structure.take().unwrap_or_default();
    let (values, index) = structure.into_arrays();
    for (at, filled) in (2..given).zip([values, index]) {
        if matches!(*args.cell(at).borrow(), Value::Array(_)) {
            let old = args.cell(at).replace(Value::array(filled));
            drop(old);
        }
    }
    Ok(Value::Int(i64::from(ok?)))
}

fn error_code(_: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Int(parser(args).sax.error_code()))
}

fn error_string(_: &Interp, args: &mut Args) -> Result<Value> {
    let message = usize::try_from(args.int(0)).ok().and_then(|code| errors::MESSAGES.get(code));
    Ok(Value::str(*message.unwrap_or(&"Unknown")))
}

fn line_number(_: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Int(parser(args).sax.position().line))
}

fn column_number(_: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Int(parser(args).sax.position().column))
}

fn byte_index(_: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Int(parser(args).sax.position().byte))
}
