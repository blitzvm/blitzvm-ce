//! The two URI parsers of PHP's ext/uri, compiled from the copies php-src
//! bundles: uriparser for RFC 3986 and lexbor's URL parser for the WHATWG URL
//! Standard. All `unsafe` code of the pair is in this crate.

pub mod rfc3986;
pub mod whatwg;
