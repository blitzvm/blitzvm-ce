//! The URL parser a `uri_parser_class` option names: `parse_url()`'s when
//! there is none, else one of ext/uri's classes. The http wrapper and
//! `FILTER_VALIDATE_URL` take the option.

use crate::control::Result;
use crate::ext::standard::strings::encoding::url::{self, Url};
use crate::interp::Interp;
use blitz_runtime::Value;

#[derive(Clone, Copy)]
pub(crate) enum UriParser {
    ParseUrl,
    #[cfg(feature = "uri")]
    Class(&'static str),
}

impl UriParser {
    /// The parser of this name; `None` when there is no such parser.
    pub fn named(option: Option<&Value>) -> Option<UriParser> {
        match option {
            None | Some(Value::Null) => Some(UriParser::ParseUrl),
            Some(Value::String(name)) => match &name[..] {
                b"parse_url" => Some(UriParser::ParseUrl),
                #[cfg(feature = "uri")]
                b"Uri\\Rfc3986\\Uri" => Some(UriParser::Class("Uri\\Rfc3986\\Uri")),
                #[cfg(feature = "uri")]
                b"Uri\\WhatWg\\Url" => Some(UriParser::Class("Uri\\WhatWg\\Url")),
                _ => None,
            },
            Some(_) => None,
        }
    }

    pub fn is_parse_url(self) -> bool {
        matches!(self, UriParser::ParseUrl)
    }

    /// The components as written; `None` when the parser refuses the text.
    /// The flag says that the port is larger than any there is.
    // Only the classes of ext/uri need the interpreter.
    #[cfg_attr(not(feature = "uri"), allow(unused_variables))]
    pub fn parse(self, interp: &Interp, input: &[u8]) -> Result<Option<(Url, bool)>> {
        match self {
            UriParser::ParseUrl => Ok(url::parse(input).map(|url| (url, false))),
            #[cfg(feature = "uri")]
            UriParser::Class(class) => crate::ext::uri::components(interp, class, input),
        }
    }
}
