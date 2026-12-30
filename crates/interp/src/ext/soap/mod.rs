//! SOAP 1.1 and 1.2 clients and servers, with WSDL and XML Schema, over
//! libxml2.
//!
//! A close port of php-src ext/soap/soap.c (BSD-3-Clause, The PHP Group and
//! Contributors; authors Brad Lafountain, Shane Caraveo, Dmitry Stogov; see
//! THIRD_PARTY_NOTICES.md).

mod client;
mod defaults;
mod describe;
mod encoding;
mod fail;
mod http;
mod incoming;
mod ns;
mod objects;
mod outgoing;
mod packet;
mod schema;
mod sdl;
mod server;
mod state;
mod typemap;
mod types;
mod wsdl;
mod xml;

use crate::builtin::{declared, Builtin};
use crate::control::Result;
use crate::ext::standard::file::basedir;
use crate::interp::Interp;
use crate::ext::optional::Extension;
use indexmap::IndexMap;
use std::rc::Rc;

fn methods(methods: &mut IndexMap<String, Rc<Builtin>>) {
    let mut add = |name: &str, handler| {
        methods.insert(name.to_string(), Rc::new(declared(name, handler)));
    };
    add("SoapParam::__construct", objects::param_construct);
    add("SoapHeader::__construct", objects::header_construct);
    add("SoapVar::__construct", objects::var_construct);
    add("SoapFault::__construct", objects::fault_construct);
    add("SoapFault::__toString", objects::fault_to_string);
    add("SoapClient::__construct", client::construct);
    add("SoapClient::__call", client::call_method);
    add("SoapClient::__soapCall", client::soap_call);
    add("SoapClient::__getFunctions", client::get_functions);
    add("SoapClient::__getTypes", client::get_types);
    add("SoapClient::__getLastRequest", client::get_last_request);
    add("SoapClient::__getLastResponse", client::get_last_response);
    add("SoapClient::__getLastRequestHeaders", client::get_last_request_headers);
    add("SoapClient::__getLastResponseHeaders", client::get_last_response_headers);
    add("SoapClient::__doRequest", client::do_request);
    add("SoapClient::__setCookie", client::set_cookie);
    add("SoapClient::__getCookies", client::get_cookies);
    add("SoapClient::__setSoapHeaders", client::set_soap_headers);
    add("SoapClient::__setLocation", client::set_location);
    add("SoapServer::__construct", server::construct);
    add("SoapServer::setPersistence", server::set_persistence);
    add("SoapServer::setClass", server::set_class);
    add("SoapServer::setObject", server::set_object);
    add("SoapServer::getFunctions", server::get_functions);
    add("SoapServer::addFunction", server::add_function);
    add("SoapServer::handle", server::handle);
    add("SoapServer::fault", server::fault);
    add("SoapServer::addSoapHeader", server::add_soap_header);
    add("SoapServer::__getLastResponse", server::get_last_response);
}

pub const EXTENSION: Extension = Extension {
    name: "soap",
    listed: true,
    functions: objects::functions,
    methods,
    prelude: include_str!("soap.php"),
    constants: include_str!("constants.tsv"),
    ini: &[
        ("soap.wsdl_cache_enabled", "1"),
        ("soap.wsdl_cache_dir", "/tmp"),
        ("soap.wsdl_cache_ttl", "86400"),
        ("soap.wsdl_cache", "1"),
        ("soap.wsdl_cache_limit", "5"),
    ],
    owns: |name| matches!(name, "use_soap_error_handler" | "is_soap_fault"),
    start: |_| Ok(()),
    alter: cache_directory_allowed,
};

/// `soap.wsdl_cache_dir` is judged by what follows the depth and the mode
/// (`OnUpdateCacheDir`).
fn cache_directory_allowed(interp: &Interp, name: &str, value: &[u8]) -> Result<bool> {
    if name != "soap.wsdl_cache_dir" {
        return Ok(true);
    }
    let directory = value.splitn(3, |&b| b == b';').last().unwrap_or_default();
    Ok(directory.is_empty() || basedir::allowed(interp, "ini_set", directory)?)
}
