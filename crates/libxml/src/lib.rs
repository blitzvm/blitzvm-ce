//! Safe access to the system's libxml2 (2.14 or later): documents and their
//! nodes, the XML and HTML parsers, serialisation, XPath, validation,
//! XInclude, canonicalisation, the text writer, the text reader and the SAX push parser. The bound functions are
//! the ones declared in `ffi.rs`.
//!
//! Why the lifetimes hold:
//! - Every node the outside sees is a [`Node`]: a shared handle, one per
//!   node, registered with the document that owns the node.
//! - A handle keeps its document alive.
//! - No node is freed while its document lives. A node taken out of its tree
//!   is kept by the document and freed with it, and nothing here calls a
//!   libxml2 function that frees or merges nodes behind a handle's back.
//! - A node that moves to another document takes its handles along.
//!
//! Callbacks into Rust (errors, loading of external resources, XPath
//! functions) live only for the call that installs them.

mod c14n;
mod error;
mod ffi;
mod load;
mod parse;
mod reader;
mod save;
mod sax;
mod tree;
mod validate;
mod writer;
mod xpath;
#[cfg(feature = "xslt")]
pub mod xslt;

pub use c14n::{canonicalize, NotANodeSet};
pub use error::{capture, report, Level, XmlError};
pub use load::{Loader, Request, Resource};
pub use parse::{options, parse_fragment, parse_html, parse_xml, Input, resolve_uri};
pub use reader::{Attribute, Content, Number, Reader, Source as ReaderSource, Text};
pub use save::{decode, dump_html, dump_xml, encode, known_encoding, save_options};
pub use sax::{Entity, Event, Name, Position, SaxParser};
pub use tree::{valid_name, valid_ncname, valid_qname, Node, NodeType, Ns, Stamp};
pub use validate::{validate_dtd, validate_relaxng, validate_schema, xinclude, Source};
pub use writer::Writer;
pub use xpath::{Call, Item, XPath, XPathValue};

/// The version of the library in use, as `LIBXML_VERSION` numbers it.
pub fn version() -> String {
    // SAFETY: the library's own static, terminated string.
    unsafe { String::from_utf8_lossy(ffi::bytes(*ffi::xmlParserVersion())).into_owned() }
}
