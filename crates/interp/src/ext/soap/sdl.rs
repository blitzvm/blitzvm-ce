//! What a WSDL describes: the types with their encoders, and the operations.
//! Without a WSDL only the encoders of the built-in types are there.
//!
//! A close port of php-src ext/soap/php_sdl.h (BSD-3-Clause, The PHP Group and
//! Contributors; authors Brad Lafountain, Shane Caraveo, Dmitry Stogov; see
//! THIRD_PARTY_NOTICES.md).

use super::defaults::default_encoders;
use blitz_runtime::Value;
use indexmap::IndexMap;
use std::rc::Rc;

pub type TypeId = usize;
pub type EncoderId = usize;

/// How values of an encoder's type are written to XML and read back.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Codec {
    /// By what the value or the element is.
    Guess,
    Null,
    Bool,
    Long,
    Double,
    /// A string taken as it is.
    String,
    /// A string whose whitespace collapses when read.
    Token,
    /// A string whose whitespace becomes spaces when read.
    NormalizedString,
    /// A date or time: a number is formatted, a string is taken as it is.
    Time(TimeKind),
    HexBinary,
    Base64,
    /// A space separated list.
    List,
    /// An array as keys and values.
    Map,
    Object,
    Array,
    /// PHP arrays without a schema: a SOAP array or a map.
    PhpArray,
    /// XML passed through.
    Any,
    /// A type of the schema.
    Schema,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum TimeKind {
    DateTime,
    Time,
    Date,
    GYearMonth,
    GYear,
    GMonthDay,
    GDay,
    GMonth,
    Duration,
}

#[derive(Clone)]
pub struct Encoder {
    pub code: i64,
    pub name: Option<Vec<u8>>,
    pub ns: Option<Vec<u8>>,
    pub schema_type: Option<TypeId>,
    pub codec: Codec,
    /// The callbacks of a type map, which replace the codec's work.
    pub user: Option<UserMap>,
}

#[derive(Clone)]
pub struct UserMap {
    pub to_xml: Option<Value>,
    pub from_xml: Option<Value>,
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub enum TypeKind {
    #[default]
    Simple,
    List,
    Union,
    Complex,
    Restriction,
    Extension,
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub enum Form {
    #[default]
    Default,
    Qualified,
    Unqualified,
}

#[derive(Clone, Default, Debug)]
pub struct SchemaType {
    pub kind: TypeKind,
    pub name: Vec<u8>,
    pub namens: Option<Vec<u8>>,
    pub default: Option<Vec<u8>>,
    pub fixed: Option<Vec<u8>>,
    /// The element referred to, until the schemas are all read.
    pub reference: Option<Vec<u8>>,
    pub nillable: bool,
    pub form: Form,
    pub encoder: Option<EncoderId>,
    /// The values of the `enumeration` restriction.
    pub enumeration: Vec<Vec<u8>>,
    /// The `whiteSpace` restriction.
    pub white_space: Option<Vec<u8>>,
    /// The element declarations within, by name where they have their own.
    pub elements: Vec<(Option<Vec<u8>>, TypeId)>,
    pub attributes: Vec<(Option<Vec<u8>>, Attribute)>,
    pub model: Option<Model>,
}

impl SchemaType {
    pub fn attribute(&self, key: &[u8]) -> Option<&Attribute> {
        self.attributes.iter().find(|(k, _)| k.as_deref() == Some(key)).map(|(_, a)| a)
    }
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub enum Occurrence {
    #[default]
    Default,
    Optional,
    Prohibited,
    Required,
}

#[derive(Clone, Default, Debug)]
pub struct Attribute {
    pub name: Option<Vec<u8>>,
    pub namens: Option<Vec<u8>>,
    /// The attribute or attribute group referred to.
    pub reference: Option<Vec<u8>>,
    pub default: Option<Vec<u8>>,
    pub fixed: Option<Vec<u8>>,
    pub form: Form,
    pub occurrence: Occurrence,
    pub encoder: Option<EncoderId>,
    /// Attributes of other namespaces on the declaration, by `ns:name`: the
    /// namespace and value of each.
    pub extra: IndexMap<Vec<u8>, (Option<Vec<u8>>, Vec<u8>)>,
}

/// The content of a complex type.
#[derive(Clone, Debug)]
pub struct Model {
    pub kind: ModelKind,
    pub min: i64,
    /// -1 is unbounded.
    pub max: i64,
}

#[derive(Clone, Debug)]
pub enum ModelKind {
    Element(TypeId),
    Sequence(Vec<Model>),
    All(Vec<Model>),
    Choice(Vec<Model>),
    GroupRef(Vec<u8>),
    Group(TypeId),
    Any,
}

impl Model {
    pub fn new(kind: ModelKind) -> Model {
        Model { kind, min: 1, max: 1 }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub enum Style {
    #[default]
    Rpc,
    Document,
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub enum Use {
    #[default]
    Unspecified,
    Encoded,
    Literal,
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub enum EncodingStyle {
    #[default]
    Default,
    Soap11,
    Soap12,
}

#[derive(Clone, Default, Debug)]
pub struct Header {
    pub name: Vec<u8>,
    pub ns: Option<Vec<u8>>,
    pub usage: Use,
    pub encoding_style: EncodingStyle,
    pub encoder: Option<EncoderId>,
    pub element: Option<TypeId>,
    pub faults: IndexMap<Vec<u8>, Header>,
}

/// How the input or output message of an operation is written.
#[derive(Clone, Default, Debug)]
pub struct Body {
    pub usage: Use,
    pub encoding_style: EncodingStyle,
    pub ns: Option<Vec<u8>>,
    pub headers: IndexMap<Vec<u8>, Header>,
}

#[derive(Clone, Default, Debug)]
pub struct Param {
    pub name: Vec<u8>,
    pub encoder: Option<EncoderId>,
    pub element: Option<TypeId>,
}

#[derive(Clone, Default, Debug)]
pub struct FaultBinding {
    pub usage: Use,
    pub ns: Option<Vec<u8>>,
}

#[derive(Clone, Default, Debug)]
pub struct Fault {
    pub details: Vec<Param>,
    pub binding: Option<FaultBinding>,
}

#[derive(Clone, Default, Debug)]
pub struct SoapOperation {
    pub style: Style,
    pub action: Option<Vec<u8>>,
    pub input: Body,
    pub output: Body,
}

#[derive(Clone, Default, Debug)]
pub struct Function {
    pub name: Vec<u8>,
    /// The name of the response element, for operations that have an output.
    pub response_name: Option<Vec<u8>>,
    pub request: Option<Vec<Param>>,
    pub response: Option<Vec<Param>>,
    pub binding: Option<usize>,
    pub soap: Option<SoapOperation>,
    pub faults: IndexMap<Vec<u8>, Fault>,
}

#[derive(Clone, Default, Debug)]
pub struct Binding {
    pub name: Vec<u8>,
    pub location: Vec<u8>,
    pub style: Style,
}

pub struct Sdl {
    /// Where the WSDL came from; empty without one.
    pub source: Vec<u8>,
    pub target_ns: Option<Vec<u8>>,
    pub types: Vec<SchemaType>,
    /// The types in the order `__getTypes` names them.
    pub listed: Vec<TypeId>,
    /// The built-in encoders, then those the schemas declare.
    pub encoders: Vec<Rc<Encoder>>,
    /// The declared encoders by `namespace:name`.
    pub named: IndexMap<Vec<u8>, EncoderId>,
    pub elements: IndexMap<Vec<u8>, TypeId>,
    pub groups: IndexMap<Vec<u8>, TypeId>,
    pub functions: Vec<Function>,
    /// Functions by lower-case name; an overloaded name means the first.
    pub by_name: IndexMap<Vec<u8>, usize>,
    pub bindings: Vec<Binding>,
}

impl Sdl {
    pub fn new(source: Vec<u8>) -> Sdl {
        Sdl {
            source,
            target_ns: None,
            types: Vec::new(),
            listed: Vec::new(),
            encoders: default_encoders(),
            named: IndexMap::new(),
            elements: IndexMap::new(),
            groups: IndexMap::new(),
            functions: Vec::new(),
            by_name: IndexMap::new(),
            bindings: Vec::new(),
        }
    }

    pub fn has_wsdl(&self) -> bool {
        !self.source.is_empty()
    }

    pub fn add_type(&mut self, value: SchemaType) -> TypeId {
        self.types.push(value);
        self.types.len() - 1
    }

    pub fn add_encoder(&mut self, value: Encoder) -> EncoderId {
        self.encoders.push(Rc::new(value));
        self.encoders.len() - 1
    }
}
