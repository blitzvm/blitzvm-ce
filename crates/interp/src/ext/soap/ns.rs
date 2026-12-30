//! The namespaces SOAP, WSDL and XML Schema are written in.

pub const SOAP_1_1_ENVELOPE: &[u8] = b"http://schemas.xmlsoap.org/soap/envelope/";
pub const SOAP_1_1_ENCODING: &[u8] = b"http://schemas.xmlsoap.org/soap/encoding/";
pub const SOAP_1_2_ENVELOPE: &[u8] = b"http://www.w3.org/2003/05/soap-envelope";
pub const SOAP_1_2_ENCODING: &[u8] = b"http://www.w3.org/2003/05/soap-encoding";
pub const RPC_SOAP12: &[u8] = b"http://www.w3.org/2003/05/soap-rpc";
pub const WSDL: &[u8] = b"http://schemas.xmlsoap.org/wsdl/";
pub const WSDL_SOAP11: &[u8] = b"http://schemas.xmlsoap.org/wsdl/soap/";
pub const WSDL_SOAP12: &[u8] = b"http://schemas.xmlsoap.org/wsdl/soap12/";
pub const WSDL_HTTP11: &[u8] = b"http://schemas.xmlsoap.org/wsdl/http/";
pub const WSDL_HTTP12: &[u8] = b"http://www.w3.org/2003/05/soap/bindings/HTTP/";
pub const WSDL_HTTP_TRANSPORT: &[u8] = b"http://schemas.xmlsoap.org/soap/http";
pub const XSD: &[u8] = b"http://www.w3.org/2001/XMLSchema";
pub const XSD_1999: &[u8] = b"http://www.w3.org/1999/XMLSchema";
pub const XSD_DRAFT_2000: &[u8] = b"http://www.w3.org/2000/10/XMLSchema";
pub const XSI: &[u8] = b"http://www.w3.org/2001/XMLSchema-instance";
pub const XML: &[u8] = b"http://www.w3.org/XML/1998/namespace";
pub const APACHE: &[u8] = b"http://xml.apache.org/xml-soap";

/// The prefix a namespace is declared with, for those that have a usual one.
pub fn usual_prefix(href: &[u8]) -> Option<&'static [u8]> {
    Some(match href {
        XSD => b"xsd",
        XSI => b"xsi",
        XML => b"xml",
        SOAP_1_1_ENCODING => b"SOAP-ENC",
        SOAP_1_2_ENCODING => b"enc",
        _ => return None,
    })
}
