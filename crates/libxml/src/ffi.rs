//! The declarations of the bound libxml2 functions and structures, as in
//! the headers of libxml2 2.14 and later.

#![allow(non_snake_case, non_camel_case_types)]

use std::ffi::{c_char, c_int, c_uint, c_ulong, c_void};

pub type xmlChar = u8;

#[repr(C)]
pub struct xmlNode {
    pub _private: *mut c_void,
    pub kind: c_int,
    pub name: *const xmlChar,
    pub children: *mut xmlNode,
    pub last: *mut xmlNode,
    pub parent: *mut xmlNode,
    pub next: *mut xmlNode,
    pub prev: *mut xmlNode,
    pub doc: *mut xmlDoc,
    // The fields below exist in elements, text, comments and the like only;
    // attributes have `ns` here and something else after it.
    pub ns: *mut xmlNs,
    pub content: *mut xmlChar,
    pub properties: *mut xmlNode,
    pub nsDef: *mut xmlNs,
    pub psvi: *mut c_void,
    pub line: u16,
    pub extra: u16,
}

#[repr(C)]
pub struct xmlAttr {
    pub _private: *mut c_void,
    pub kind: c_int,
    pub name: *const xmlChar,
    pub children: *mut xmlNode,
    pub last: *mut xmlNode,
    pub parent: *mut xmlNode,
    pub next: *mut xmlNode,
    pub prev: *mut xmlNode,
    pub doc: *mut xmlDoc,
    pub ns: *mut xmlNs,
    pub atype: c_int,
    pub psvi: *mut c_void,
    pub id: *mut c_void,
}

#[repr(C)]
pub struct xmlDoc {
    pub _private: *mut c_void,
    pub kind: c_int,
    pub name: *mut c_char,
    pub children: *mut xmlNode,
    pub last: *mut xmlNode,
    pub parent: *mut xmlNode,
    pub next: *mut xmlNode,
    pub prev: *mut xmlNode,
    pub doc: *mut xmlDoc,
    pub compression: c_int,
    pub standalone: c_int,
    pub intSubset: *mut xmlDtd,
    pub extSubset: *mut xmlDtd,
    pub oldNs: *mut xmlNs,
    pub version: *mut xmlChar,
    pub encoding: *mut xmlChar,
    pub ids: *mut c_void,
    pub refs: *mut c_void,
    pub URL: *mut xmlChar,
    pub charset: c_int,
    pub dict: *mut c_void,
    pub psvi: *mut c_void,
    pub parseFlags: c_int,
    pub properties: c_int,
}

#[repr(C)]
pub struct xmlDtd {
    pub _private: *mut c_void,
    pub kind: c_int,
    pub name: *const xmlChar,
    pub children: *mut xmlNode,
    pub last: *mut xmlNode,
    pub parent: *mut xmlNode,
    pub next: *mut xmlNode,
    pub prev: *mut xmlNode,
    pub doc: *mut xmlDoc,
    pub notations: *mut c_void,
    pub elements: *mut c_void,
    pub attributes: *mut c_void,
    pub entities: *mut c_void,
    pub ExternalID: *mut xmlChar,
    pub SystemID: *mut xmlChar,
    pub pentities: *mut c_void,
}

#[repr(C)]
pub struct xmlEntity {
    pub _private: *mut c_void,
    pub kind: c_int,
    pub name: *const xmlChar,
    pub children: *mut xmlNode,
    pub last: *mut xmlNode,
    pub parent: *mut xmlDtd,
    pub next: *mut xmlNode,
    pub prev: *mut xmlNode,
    pub doc: *mut xmlDoc,
    pub orig: *mut xmlChar,
    pub content: *mut xmlChar,
    pub length: c_int,
    pub etype: c_int,
    pub ExternalID: *const xmlChar,
    pub SystemID: *const xmlChar,
}

#[repr(C)]
pub struct xmlNotation {
    pub name: *const xmlChar,
    pub PublicID: *const xmlChar,
    pub SystemID: *const xmlChar,
}

#[repr(C)]
pub struct xmlNs {
    pub next: *mut xmlNs,
    pub kind: c_int,
    pub href: *const xmlChar,
    pub prefix: *const xmlChar,
    pub _private: *mut c_void,
    pub context: *mut xmlDoc,
}

#[repr(C)]
pub struct xmlError {
    pub domain: c_int,
    pub code: c_int,
    pub message: *mut c_char,
    pub level: c_int,
    pub file: *mut c_char,
    pub line: c_int,
    pub str1: *mut c_char,
    pub str2: *mut c_char,
    pub str3: *mut c_char,
    pub int1: c_int,
    pub int2: c_int,
    pub ctxt: *mut c_void,
    pub node: *mut c_void,
}

#[repr(C)]
pub struct xmlNodeSet {
    pub nodeNr: c_int,
    pub nodeMax: c_int,
    pub nodeTab: *mut *mut xmlNode,
}

#[repr(C)]
pub struct xmlXPathObject {
    pub kind: c_int,
    pub nodesetval: *mut xmlNodeSet,
    pub boolval: c_int,
    pub floatval: f64,
    pub stringval: *mut xmlChar,
    pub user: *mut c_void,
    pub index: c_int,
    pub user2: *mut c_void,
    pub index2: c_int,
}

/// The start of `xmlXPathParserContext`, up to what a function needs.
#[repr(C)]
pub struct xmlXPathParserContext {
    pub cur: *const xmlChar,
    pub base: *const xmlChar,
    pub error: c_int,
    pub context: *mut xmlXPathContext,
}

/// The start of `xmlXPathContext`, up to what a function needs.
#[repr(C)]
pub struct xmlXPathContext {
    pub doc: *mut xmlDoc,
    pub node: *mut xmlNode,
    // Variables, types, functions, axes, namespaces and positions.
    nb_variables: c_int,
    max_variables: c_int,
    var_hash: *mut c_void,
    nb_types: c_int,
    max_types: c_int,
    types: *mut c_void,
    nb_funcs: c_int,
    max_funcs: c_int,
    func_hash: *mut c_void,
    nb_axis: c_int,
    max_axis: c_int,
    axis: *mut c_void,
    namespaces: *mut c_void,
    ns_count: c_int,
    user: *mut c_void,
    context_size: c_int,
    proximity_position: c_int,
    xptr: c_int,
    here: *mut xmlNode,
    origin: *mut xmlNode,
    ns_hash: *mut c_void,
    var_lookup: *mut c_void,
    var_lookup_data: *mut c_void,
    extra: *mut c_void,
    /// The name and namespace of the function being called.
    pub function: *const xmlChar,
    pub function_uri: *const xmlChar,
}

pub enum xmlParserCtxt {}
pub enum xmlParserInput {}
pub enum xmlSchema {}
pub enum xmlSchemaParserCtxt {}
pub enum xmlSchemaValidCtxt {}
pub enum xmlTextReader {}
pub enum xmlValidCtxt {}
pub enum xmlXIncludeCtxt {}
pub enum xmlSaveCtxt {}
pub enum xmlBuffer {}
pub enum xmlOutputBuffer {}
pub enum xmlTextWriter {}
pub enum xmlCharEncodingHandler {}

pub type ResourceLoader = unsafe extern "C" fn(
    ctxt: *mut c_void,
    url: *const c_char,
    public_id: *const c_char,
    kind: c_int,
    flags: c_int,
    out: *mut *mut xmlParserInput,
) -> c_int;

/// The loader for the whole process, which the DTD of `xmlValidateDocument`
/// goes through.
pub type ExternalEntityLoader =
    unsafe extern "C" fn(url: *const c_char, id: *const c_char, context: *mut c_void) -> *mut xmlParserInput;

pub type StructuredError = unsafe extern "C" fn(data: *mut c_void, error: *const xmlError);
pub type HashScanner = unsafe extern "C" fn(payload: *mut c_void, data: *mut c_void, name: *const xmlChar);
pub type OutputWrite = unsafe extern "C" fn(context: *mut c_void, buffer: *const c_char, length: c_int) -> c_int;
pub type OutputClose = unsafe extern "C" fn(context: *mut c_void) -> c_int;
pub type XPathFunction = unsafe extern "C" fn(context: *mut xmlXPathParserContext, arguments: c_int);

#[link(name = "xml2")]
unsafe extern "C" {
    pub fn xmlParserVersion() -> *const *const c_char;
    pub fn xmlBuildURI(uri: *const xmlChar, base: *const xmlChar) -> *mut xmlChar;
    /// The name of a text node whose content is written as it is.
    pub static xmlStringTextNoenc: [xmlChar; 0];
    // The "free" function is a variable holding the function.
    pub static xmlFree: unsafe extern "C" fn(*mut c_void);
    pub fn xmlStrdup(text: *const xmlChar) -> *mut xmlChar;
    pub static xmlMalloc: unsafe extern "C" fn(usize) -> *mut c_void;
    pub fn xmlHashScan(table: *mut c_void, scanner: HashScanner, data: *mut c_void);

    pub fn xmlSetStructuredErrorFunc(data: *mut c_void, handler: Option<StructuredError>);

    pub fn xmlNewDoc(version: *const xmlChar) -> *mut xmlDoc;
    pub fn htmlNewDocNoDtD(uri: *const xmlChar, external_id: *const xmlChar) -> *mut xmlDoc;
    pub fn xmlFreeDoc(doc: *mut xmlDoc);
    pub fn xmlFreeNode(node: *mut xmlNode);
    pub fn xmlFreeProp(attr: *mut xmlNode);
    pub fn xmlFreeDtd(dtd: *mut xmlDtd);
    pub fn xmlFreeNs(ns: *mut xmlNs);
    pub fn xmlCopyDtd(dtd: *mut xmlDtd) -> *mut xmlDtd;
    pub fn xmlSetTreeDoc(tree: *mut xmlNode, doc: *mut xmlDoc) -> c_int;
    pub fn xmlDocCopyNode(node: *mut xmlNode, doc: *mut xmlDoc, extended: c_int) -> *mut xmlNode;
    pub fn xmlCopyDoc(doc: *mut xmlDoc, recursive: c_int) -> *mut xmlDoc;
    pub fn xmlNewDocNode(doc: *mut xmlDoc, ns: *mut xmlNs, name: *const xmlChar, content: *const xmlChar) -> *mut xmlNode;
    pub fn xmlNewDocTextLen(doc: *mut xmlDoc, content: *const xmlChar, length: c_int) -> *mut xmlNode;
    pub fn xmlNewDocComment(doc: *mut xmlDoc, content: *const xmlChar) -> *mut xmlNode;
    pub fn xmlNewCDataBlock(doc: *mut xmlDoc, content: *const xmlChar, length: c_int) -> *mut xmlNode;
    pub fn xmlNewDocPI(doc: *mut xmlDoc, name: *const xmlChar, content: *const xmlChar) -> *mut xmlNode;
    pub fn xmlCreateIntSubset(
        doc: *mut xmlDoc,
        name: *const xmlChar,
        public_id: *const xmlChar,
        system_id: *const xmlChar,
    ) -> *mut xmlNode;
    pub fn xmlNewDocFragment(doc: *mut xmlDoc) -> *mut xmlNode;
    pub fn xmlNewReference(doc: *const xmlDoc, name: *const xmlChar) -> *mut xmlNode;
    pub fn xmlNewDocProp(doc: *mut xmlDoc, name: *const xmlChar, value: *const xmlChar) -> *mut xmlNode;
    pub fn xmlNewNs(node: *mut xmlNode, href: *const xmlChar, prefix: *const xmlChar) -> *mut xmlNs;
    pub fn xmlSearchNs(doc: *mut xmlDoc, node: *mut xmlNode, prefix: *const xmlChar) -> *mut xmlNs;
    pub fn xmlSearchNsByHref(doc: *mut xmlDoc, node: *mut xmlNode, href: *const xmlChar) -> *mut xmlNs;
    pub fn xmlReconciliateNs(doc: *mut xmlDoc, tree: *mut xmlNode) -> c_int;
    pub fn xmlDOMWrapAdoptNode(
        context: *mut c_void,
        source: *mut xmlDoc,
        node: *mut xmlNode,
        destination: *mut xmlDoc,
        parent: *mut xmlNode,
        options: c_int,
    ) -> c_int;
    pub fn xmlNodeGetContent(node: *const xmlNode) -> *mut xmlChar;
    pub fn xmlGetNsProp(node: *const xmlNode, name: *const xmlChar, namespace: *const xmlChar) -> *mut xmlChar;
    pub fn xmlNodeSetContentLen(node: *mut xmlNode, content: *const xmlChar, length: c_int);
    pub fn xmlNodeSetName(node: *mut xmlNode, name: *const xmlChar);
    pub fn xmlNodeGetBase(doc: *const xmlDoc, node: *const xmlNode) -> *mut xmlChar;
    pub fn xmlGetLineNo(node: *const xmlNode) -> std::ffi::c_long;
    pub fn xmlIsID(doc: *mut xmlDoc, element: *mut xmlNode, attr: *mut xmlNode) -> c_int;
    pub fn xmlGetNodePath(node: *const xmlNode) -> *mut xmlChar;
    pub fn xmlValidateName(value: *const xmlChar, space: c_int) -> c_int;
    pub fn xmlValidateNCName(value: *const xmlChar, space: c_int) -> c_int;
    pub fn xmlValidateQName(value: *const xmlChar, space: c_int) -> c_int;
        pub fn xmlAddIDSafe(attr: *mut xmlNode, value: *const xmlChar) -> c_int;
    pub fn xmlRemoveID(doc: *mut xmlDoc, attr: *mut xmlNode) -> c_int;

    pub fn xmlNewParserCtxt() -> *mut xmlParserCtxt;
    pub fn xmlFreeParserCtxt(ctxt: *mut xmlParserCtxt);
    pub fn xmlCtxtSetResourceLoader(ctxt: *mut xmlParserCtxt, loader: Option<ResourceLoader>, data: *mut c_void);
    pub fn xmlCtxtReadMemory(
        ctxt: *mut xmlParserCtxt,
        buffer: *const c_char,
        size: c_int,
        url: *const c_char,
        encoding: *const c_char,
        options: c_int,
    ) -> *mut xmlDoc;
    pub fn xmlCtxtReadFile(
        ctxt: *mut xmlParserCtxt,
        filename: *const c_char,
        encoding: *const c_char,
        options: c_int,
    ) -> *mut xmlDoc;
    pub fn htmlCtxtReadFile(
        ctxt: *mut xmlParserCtxt,
        filename: *const c_char,
        encoding: *const c_char,
        options: c_int,
    ) -> *mut xmlDoc;
    pub fn htmlNewParserCtxt() -> *mut xmlParserCtxt;
    pub fn htmlFreeParserCtxt(ctxt: *mut xmlParserCtxt);
    pub fn htmlCtxtReadMemory(
        ctxt: *mut xmlParserCtxt,
        buffer: *const c_char,
        size: c_int,
        url: *const c_char,
        encoding: *const c_char,
        options: c_int,
    ) -> *mut xmlDoc;
    pub fn xmlNewInputFromMemory(
        url: *const c_char,
        mem: *const c_void,
        size: usize,
        flags: c_int,
    ) -> *mut xmlParserInput;
    pub fn xmlGetExternalEntityLoader() -> Option<ExternalEntityLoader>;
    pub fn xmlSetExternalEntityLoader(loader: ExternalEntityLoader);
    pub fn xmlNewInputFromUrl(url: *const c_char, flags: c_int, out: *mut *mut xmlParserInput) -> c_int;
    pub fn xmlParseBalancedChunkMemory(
        doc: *mut xmlDoc,
        sax: *mut c_void,
        user_data: *mut c_void,
        depth: c_int,
        string: *const xmlChar,
        list: *mut *mut xmlNode,
    ) -> c_int;

    pub fn xmlBufferCreate() -> *mut xmlBuffer;
    pub fn xmlBufferFree(buffer: *mut xmlBuffer);
    pub fn xmlBufferContent(buffer: *const xmlBuffer) -> *const xmlChar;
    pub fn xmlBufferLength(buffer: *const xmlBuffer) -> c_int;
    pub fn xmlSaveToBuffer(buffer: *mut xmlBuffer, encoding: *const c_char, options: c_int) -> *mut xmlSaveCtxt;
    pub fn xmlSaveDoc(ctxt: *mut xmlSaveCtxt, doc: *mut xmlDoc) -> std::ffi::c_long;
    pub fn xmlSaveTree(ctxt: *mut xmlSaveCtxt, node: *mut xmlNode) -> std::ffi::c_long;
    pub fn xmlSaveClose(ctxt: *mut xmlSaveCtxt) -> c_int;
    pub fn htmlDocDumpMemoryFormat(doc: *mut xmlDoc, mem: *mut *mut xmlChar, size: *mut c_int, format: c_int);
    pub fn htmlNodeDumpFormatOutput(
        buffer: *mut xmlOutputBuffer,
        doc: *mut xmlDoc,
        node: *mut xmlNode,
        encoding: *const c_char,
        format: c_int,
    );
    pub fn xmlFindCharEncodingHandler(name: *const c_char) -> *mut xmlCharEncodingHandler;
    pub fn xmlCharEncCloseFunc(handler: *mut xmlCharEncodingHandler) -> c_int;
    pub fn xmlCharEncInFunc(
        handler: *mut xmlCharEncodingHandler,
        out: *mut xmlBuffer,
        input: *mut xmlBuffer,
    ) -> c_int;
    pub fn xmlBufferAdd(buffer: *mut xmlBuffer, data: *const xmlChar, length: c_int) -> c_int;
    pub fn xmlOutputBufferCreateIO(
        write: Option<OutputWrite>,
        close: Option<OutputClose>,
        context: *mut c_void,
        encoder: *mut xmlCharEncodingHandler,
    ) -> *mut xmlOutputBuffer;
    pub fn xmlOutputBufferClose(buffer: *mut xmlOutputBuffer) -> c_int;
    pub fn xmlOutputBufferWrite(buffer: *mut xmlOutputBuffer, length: c_int, text: *const c_char) -> c_int;

    pub fn xmlC14NDocDumpMemory(
        doc: *mut xmlDoc,
        nodes: *mut xmlNodeSet,
        mode: c_int,
        inclusive_prefixes: *mut *mut xmlChar,
        with_comments: c_int,
        out: *mut *mut xmlChar,
    ) -> c_int;

    pub fn xmlXPathNewContext(doc: *mut xmlDoc) -> *mut xmlXPathContext;
    pub fn xmlXPathFreeContext(context: *mut xmlXPathContext);
    pub fn xmlXPathRegisterNs(context: *mut xmlXPathContext, prefix: *const xmlChar, uri: *const xmlChar) -> c_int;
    pub fn xmlXPathRegisterFuncNS(
        context: *mut xmlXPathContext,
        name: *const xmlChar,
        uri: *const xmlChar,
        function: Option<XPathFunction>,
    ) -> c_int;
    pub fn xmlXPathSetContextNode(node: *mut xmlNode, context: *mut xmlXPathContext) -> c_int;
    pub fn xmlXPathEvalExpression(expression: *const xmlChar, context: *mut xmlXPathContext) -> *mut xmlXPathObject;
    pub fn xmlXPathFreeObject(object: *mut xmlXPathObject);
    pub fn xmlXPathValuePop(context: *mut xmlXPathParserContext) -> *mut xmlXPathObject;
    pub fn xmlXPathValuePush(context: *mut xmlXPathParserContext, value: *mut xmlXPathObject) -> c_int;
    pub fn xmlXPathNewString(value: *const xmlChar) -> *mut xmlXPathObject;
    pub fn xmlXPathNewBoolean(value: c_int) -> *mut xmlXPathObject;
    pub fn xmlXPathNewFloat(value: f64) -> *mut xmlXPathObject;
    pub fn xmlXPathNewNodeSet(node: *mut xmlNode) -> *mut xmlXPathObject;
    pub fn xmlXPathNodeSetAdd(set: *mut xmlNodeSet, node: *mut xmlNode) -> c_int;
    pub fn xmlXPathCastToString(value: *mut xmlXPathObject) -> *mut xmlChar;

    pub fn xmlSchemaNewParserCtxt(url: *const c_char) -> *mut xmlSchemaParserCtxt;
    pub fn xmlSchemaNewMemParserCtxt(buffer: *const c_char, size: c_int) -> *mut xmlSchemaParserCtxt;
    pub fn xmlSchemaSetResourceLoader(ctxt: *mut xmlSchemaParserCtxt, loader: Option<ResourceLoader>, data: *mut c_void);
    pub fn xmlSchemaParse(ctxt: *mut xmlSchemaParserCtxt) -> *mut xmlSchema;
    pub fn xmlSchemaFreeParserCtxt(ctxt: *mut xmlSchemaParserCtxt);
    pub fn xmlSchemaFree(schema: *mut xmlSchema);
    pub fn xmlSchemaNewValidCtxt(schema: *mut xmlSchema) -> *mut xmlSchemaValidCtxt;
    pub fn xmlSchemaFreeValidCtxt(ctxt: *mut xmlSchemaValidCtxt);
    pub fn xmlSchemaSetValidOptions(ctxt: *mut xmlSchemaValidCtxt, options: c_int) -> c_int;
    pub fn xmlSchemaValidateDoc(ctxt: *mut xmlSchemaValidCtxt, doc: *mut xmlDoc) -> c_int;

    pub fn xmlRelaxNGNewParserCtxt(url: *const c_char) -> *mut xmlSchemaParserCtxt;
    pub fn xmlRelaxNGNewMemParserCtxt(buffer: *const c_char, size: c_int) -> *mut xmlSchemaParserCtxt;
    pub fn xmlRelaxNGSetResourceLoader(ctxt: *mut xmlSchemaParserCtxt, loader: Option<ResourceLoader>, data: *mut c_void);
    pub fn xmlRelaxNGParse(ctxt: *mut xmlSchemaParserCtxt) -> *mut xmlSchema;
    pub fn xmlRelaxNGFreeParserCtxt(ctxt: *mut xmlSchemaParserCtxt);
    pub fn xmlRelaxNGFree(schema: *mut xmlSchema);
    pub fn xmlRelaxNGNewValidCtxt(schema: *mut xmlSchema) -> *mut xmlSchemaValidCtxt;
    pub fn xmlRelaxNGFreeValidCtxt(ctxt: *mut xmlSchemaValidCtxt);
    pub fn xmlRelaxNGValidateDoc(ctxt: *mut xmlSchemaValidCtxt, doc: *mut xmlDoc) -> c_int;

    pub fn xmlReaderForMemory(
        buffer: *const c_char,
        size: c_int,
        url: *const c_char,
        encoding: *const c_char,
        options: c_int,
    ) -> *mut xmlTextReader;
    pub fn xmlReaderForIO(
        read: unsafe extern "C" fn(*mut c_void, *mut c_char, c_int) -> c_int,
        close: Option<unsafe extern "C" fn(*mut c_void) -> c_int>,
        context: *mut c_void,
        url: *const c_char,
        encoding: *const c_char,
        options: c_int,
    ) -> *mut xmlTextReader;
    pub fn xmlFreeTextReader(reader: *mut xmlTextReader);
    pub fn xmlTextReaderRead(reader: *mut xmlTextReader) -> c_int;
    pub fn xmlTextReaderNext(reader: *mut xmlTextReader) -> c_int;
    pub fn xmlTextReaderMoveToElement(reader: *mut xmlTextReader) -> c_int;
    pub fn xmlTextReaderMoveToFirstAttribute(reader: *mut xmlTextReader) -> c_int;
    pub fn xmlTextReaderMoveToNextAttribute(reader: *mut xmlTextReader) -> c_int;
    pub fn xmlTextReaderAttributeCount(reader: *mut xmlTextReader) -> c_int;
    pub fn xmlTextReaderDepth(reader: *mut xmlTextReader) -> c_int;
    pub fn xmlTextReaderHasAttributes(reader: *mut xmlTextReader) -> c_int;
    pub fn xmlTextReaderHasValue(reader: *mut xmlTextReader) -> c_int;
    pub fn xmlTextReaderIsDefault(reader: *mut xmlTextReader) -> c_int;
    pub fn xmlTextReaderIsEmptyElement(reader: *mut xmlTextReader) -> c_int;
    pub fn xmlTextReaderNodeType(reader: *mut xmlTextReader) -> c_int;
    pub fn xmlTextReaderIsValid(reader: *mut xmlTextReader) -> c_int;
    pub fn xmlTextReaderConstBaseUri(reader: *mut xmlTextReader) -> *const xmlChar;
    pub fn xmlTextReaderConstLocalName(reader: *mut xmlTextReader) -> *const xmlChar;
    pub fn xmlTextReaderConstName(reader: *mut xmlTextReader) -> *const xmlChar;
    pub fn xmlTextReaderConstNamespaceUri(reader: *mut xmlTextReader) -> *const xmlChar;
    pub fn xmlTextReaderConstPrefix(reader: *mut xmlTextReader) -> *const xmlChar;
    pub fn xmlTextReaderConstValue(reader: *mut xmlTextReader) -> *const xmlChar;
    pub fn xmlTextReaderConstXmlLang(reader: *mut xmlTextReader) -> *const xmlChar;
    pub fn xmlTextReaderReadInnerXml(reader: *mut xmlTextReader) -> *mut xmlChar;
    pub fn xmlTextReaderReadOuterXml(reader: *mut xmlTextReader) -> *mut xmlChar;
    pub fn xmlTextReaderReadString(reader: *mut xmlTextReader) -> *mut xmlChar;
    pub fn xmlTextReaderExpand(reader: *mut xmlTextReader) -> *mut xmlNode;
    pub fn xmlTextReaderMoveToAttribute(reader: *mut xmlTextReader, name: *const xmlChar) -> c_int;
    pub fn xmlTextReaderMoveToAttributeNo(reader: *mut xmlTextReader, number: c_int) -> c_int;
    pub fn xmlTextReaderMoveToAttributeNs(reader: *mut xmlTextReader, name: *const xmlChar, uri: *const xmlChar) -> c_int;
    pub fn xmlTextReaderGetAttribute(reader: *mut xmlTextReader, name: *const xmlChar) -> *mut xmlChar;
    pub fn xmlTextReaderGetAttributeNo(reader: *mut xmlTextReader, number: c_int) -> *mut xmlChar;
    pub fn xmlTextReaderGetAttributeNs(reader: *mut xmlTextReader, name: *const xmlChar, uri: *const xmlChar) -> *mut xmlChar;
    pub fn xmlTextReaderLookupNamespace(reader: *mut xmlTextReader, prefix: *const xmlChar) -> *mut xmlChar;
    pub fn xmlTextReaderGetParserProp(reader: *mut xmlTextReader, property: c_int) -> c_int;
    pub fn xmlTextReaderSetParserProp(reader: *mut xmlTextReader, property: c_int, value: c_int) -> c_int;
    pub fn xmlTextReaderSchemaValidate(reader: *mut xmlTextReader, url: *const c_char) -> c_int;
    pub fn xmlTextReaderRelaxNGSetSchema(reader: *mut xmlTextReader, schema: *mut xmlSchema) -> c_int;

    pub fn xmlNewValidCtxt() -> *mut xmlValidCtxt;
    pub fn xmlFreeValidCtxt(ctxt: *mut xmlValidCtxt);
    pub fn xmlValidateDocument(ctxt: *mut xmlValidCtxt, doc: *mut xmlDoc) -> c_int;

    pub fn xmlXIncludeNewContext(doc: *mut xmlDoc) -> *mut xmlXIncludeCtxt;
    pub fn xmlXIncludeSetResourceLoader(ctxt: *mut xmlXIncludeCtxt, loader: Option<ResourceLoader>, data: *mut c_void);
    pub fn xmlXIncludeSetFlags(ctxt: *mut xmlXIncludeCtxt, flags: c_int) -> c_int;
    pub fn xmlXIncludeProcessNode(ctxt: *mut xmlXIncludeCtxt, tree: *mut xmlNode) -> c_int;
    pub fn xmlXIncludeFreeContext(ctxt: *mut xmlXIncludeCtxt);

    pub fn xmlNewTextWriter(out: *mut xmlOutputBuffer) -> *mut xmlTextWriter;
    pub fn xmlFreeTextWriter(writer: *mut xmlTextWriter);
    pub fn xmlTextWriterFlush(writer: *mut xmlTextWriter) -> c_int;
    pub fn xmlTextWriterSetIndent(writer: *mut xmlTextWriter, indent: c_int) -> c_int;
    pub fn xmlTextWriterSetIndentString(writer: *mut xmlTextWriter, text: *const xmlChar) -> c_int;
    pub fn xmlTextWriterStartDocument(
        writer: *mut xmlTextWriter,
        version: *const c_char,
        encoding: *const c_char,
        standalone: *const c_char,
    ) -> c_int;
    pub fn xmlTextWriterEndDocument(writer: *mut xmlTextWriter) -> c_int;
    pub fn xmlTextWriterStartComment(writer: *mut xmlTextWriter) -> c_int;
    pub fn xmlTextWriterEndComment(writer: *mut xmlTextWriter) -> c_int;
    pub fn xmlTextWriterWriteComment(writer: *mut xmlTextWriter, content: *const xmlChar) -> c_int;
    pub fn xmlTextWriterStartElement(writer: *mut xmlTextWriter, name: *const xmlChar) -> c_int;
    pub fn xmlTextWriterStartElementNS(
        writer: *mut xmlTextWriter,
        prefix: *const xmlChar,
        name: *const xmlChar,
        uri: *const xmlChar,
    ) -> c_int;
    pub fn xmlTextWriterEndElement(writer: *mut xmlTextWriter) -> c_int;
    pub fn xmlTextWriterFullEndElement(writer: *mut xmlTextWriter) -> c_int;
    pub fn xmlTextWriterWriteElement(writer: *mut xmlTextWriter, name: *const xmlChar, content: *const xmlChar) -> c_int;
    pub fn xmlTextWriterWriteElementNS(
        writer: *mut xmlTextWriter,
        prefix: *const xmlChar,
        name: *const xmlChar,
        uri: *const xmlChar,
        content: *const xmlChar,
    ) -> c_int;
    pub fn xmlTextWriterStartAttribute(writer: *mut xmlTextWriter, name: *const xmlChar) -> c_int;
    pub fn xmlTextWriterStartAttributeNS(
        writer: *mut xmlTextWriter,
        prefix: *const xmlChar,
        name: *const xmlChar,
        uri: *const xmlChar,
    ) -> c_int;
    pub fn xmlTextWriterEndAttribute(writer: *mut xmlTextWriter) -> c_int;
    pub fn xmlTextWriterWriteAttribute(writer: *mut xmlTextWriter, name: *const xmlChar, content: *const xmlChar) -> c_int;
    pub fn xmlTextWriterWriteAttributeNS(
        writer: *mut xmlTextWriter,
        prefix: *const xmlChar,
        name: *const xmlChar,
        uri: *const xmlChar,
        content: *const xmlChar,
    ) -> c_int;
    pub fn xmlTextWriterStartPI(writer: *mut xmlTextWriter, target: *const xmlChar) -> c_int;
    pub fn xmlTextWriterEndPI(writer: *mut xmlTextWriter) -> c_int;
    pub fn xmlTextWriterWritePI(writer: *mut xmlTextWriter, target: *const xmlChar, content: *const xmlChar) -> c_int;
    pub fn xmlTextWriterStartCDATA(writer: *mut xmlTextWriter) -> c_int;
    pub fn xmlTextWriterEndCDATA(writer: *mut xmlTextWriter) -> c_int;
    pub fn xmlTextWriterWriteCDATA(writer: *mut xmlTextWriter, content: *const xmlChar) -> c_int;
    pub fn xmlTextWriterWriteString(writer: *mut xmlTextWriter, content: *const xmlChar) -> c_int;
    pub fn xmlTextWriterWriteRaw(writer: *mut xmlTextWriter, content: *const xmlChar) -> c_int;
    pub fn xmlTextWriterStartDTD(
        writer: *mut xmlTextWriter,
        name: *const xmlChar,
        public_id: *const xmlChar,
        system_id: *const xmlChar,
    ) -> c_int;
    pub fn xmlTextWriterEndDTD(writer: *mut xmlTextWriter) -> c_int;
    pub fn xmlTextWriterWriteDTD(
        writer: *mut xmlTextWriter,
        name: *const xmlChar,
        public_id: *const xmlChar,
        system_id: *const xmlChar,
        subset: *const xmlChar,
    ) -> c_int;
    pub fn xmlTextWriterStartDTDElement(writer: *mut xmlTextWriter, name: *const xmlChar) -> c_int;
    pub fn xmlTextWriterEndDTDElement(writer: *mut xmlTextWriter) -> c_int;
    pub fn xmlTextWriterWriteDTDElement(writer: *mut xmlTextWriter, name: *const xmlChar, content: *const xmlChar) -> c_int;
    pub fn xmlTextWriterStartDTDAttlist(writer: *mut xmlTextWriter, name: *const xmlChar) -> c_int;
    pub fn xmlTextWriterEndDTDAttlist(writer: *mut xmlTextWriter) -> c_int;
    pub fn xmlTextWriterWriteDTDAttlist(writer: *mut xmlTextWriter, name: *const xmlChar, content: *const xmlChar) -> c_int;
    pub fn xmlTextWriterStartDTDEntity(writer: *mut xmlTextWriter, parameter: c_int, name: *const xmlChar) -> c_int;
    pub fn xmlTextWriterEndDTDEntity(writer: *mut xmlTextWriter) -> c_int;
    pub fn xmlTextWriterWriteDTDEntity(
        writer: *mut xmlTextWriter,
        parameter: c_int,
        name: *const xmlChar,
        public_id: *const xmlChar,
        system_id: *const xmlChar,
        notation: *const xmlChar,
        content: *const xmlChar,
    ) -> c_int;
}

/// The bytes of a terminated string, empty for a null pointer.
///
/// # Safety
/// A non-null `text` must point to a terminated string that lives for `'a`.
pub unsafe fn bytes<'a, T>(text: *const T) -> &'a [u8] {
    if text.is_null() {
        return &[];
    }
    // SAFETY: the caller's promise.
    unsafe { std::ffi::CStr::from_ptr(text.cast::<c_char>()).to_bytes() }
}

/// A string the library allocated: copied and freed.
///
/// # Safety
/// A non-null `text` must be a terminated string owned by the caller.
pub unsafe fn take(text: *mut xmlChar) -> Option<Vec<u8>> {
    if text.is_null() {
        return None;
    }
    // SAFETY: the caller's promise; `xmlFree` is the library's own.
    unsafe {
        let copy = bytes(text).to_vec();
        xmlFree(text.cast());
        Some(copy)
    }
}

/// A terminated copy of `text`, which ends at its first NUL byte as PHP's
/// strings do for the library.
pub fn cstring(text: &[u8]) -> std::ffi::CString {
    let end = text.iter().position(|&b| b == 0).unwrap_or(text.len());
    std::ffi::CString::new(&text[..end]).unwrap_or_default()
}

/// The pointer of an optional string, null for none.
pub fn pointer(text: &Option<std::ffi::CString>) -> *const xmlChar {
    text.as_ref().map_or(std::ptr::null(), |t| t.as_ptr().cast())
}

// The push parser and the SAX callbacks, for `sax.rs`.

/// The callbacks of `xmlSAXHandler` in the order of the header. Those that
/// stay unset are declared as plain pointers.
#[repr(C)]
pub struct xmlSAXHandler {
    pub unused_first: [*const c_void; 5],
    pub getEntity: Option<unsafe extern "C" fn(*mut c_void, *const xmlChar) -> *mut xmlEntity>,
    pub entityDecl: *const c_void,
    pub notationDecl: Option<unsafe extern "C" fn(*mut c_void, *const xmlChar, *const xmlChar, *const xmlChar)>,
    pub unused_declarations: [*const c_void; 2],
    pub unparsedEntityDecl:
        Option<unsafe extern "C" fn(*mut c_void, *const xmlChar, *const xmlChar, *const xmlChar, *const xmlChar)>,
    pub unused_document: [*const c_void; 3],
    pub startElement: Option<unsafe extern "C" fn(*mut c_void, *const xmlChar, *mut *const xmlChar)>,
    pub endElement: Option<unsafe extern "C" fn(*mut c_void, *const xmlChar)>,
    pub reference: *const c_void,
    pub characters: Option<unsafe extern "C" fn(*mut c_void, *const xmlChar, c_int)>,
    pub ignorableWhitespace: *const c_void,
    pub processingInstruction: Option<unsafe extern "C" fn(*mut c_void, *const xmlChar, *const xmlChar)>,
    pub comment: Option<unsafe extern "C" fn(*mut c_void, *const xmlChar)>,
    pub unused_errors: [*const c_void; 4],
    pub cdataBlock: Option<unsafe extern "C" fn(*mut c_void, *const xmlChar, c_int)>,
    pub externalSubset: *const c_void,
    pub initialized: c_uint,
    pub _private: *mut c_void,
    pub startElementNs: Option<
        unsafe extern "C" fn(
            *mut c_void,
            *const xmlChar,
            *const xmlChar,
            *const xmlChar,
            c_int,
            *mut *const xmlChar,
            c_int,
            c_int,
            *mut *const xmlChar,
        ),
    >,
    pub endElementNs: Option<unsafe extern "C" fn(*mut c_void, *const xmlChar, *const xmlChar, *const xmlChar)>,
    pub serror: *const c_void,
}

/// The fields of `xmlParserCtxt` that have no function to read them; what lies
/// between is padding.
#[repr(C)]
pub struct xmlParserCtxtFields {
    pub sax: *mut xmlSAXHandler,
    padding1: [u8; 8],
    pub myDoc: *mut xmlDoc,
    pub wellFormed: c_int,
    padding5: [u8; 28],
    pub input: *mut xmlParserInputFields,
    padding2: [u8; 72],
    pub errNo: c_int,
    padding3: [u8; 132],
    pub instate: c_int,
    padding4: [u8; 60],
    pub inSubset: c_int,
}

/// The start of `xmlParserInput`.
#[repr(C)]
pub struct xmlParserInputFields {
    pub buf: *mut c_void,
    pub filename: *const c_char,
    pub directory: *const c_char,
    pub base: *const xmlChar,
    pub cur: *const xmlChar,
    pub end: *const xmlChar,
    pub length: c_int,
    pub line: c_int,
    pub col: c_int,
    pub consumed: c_ulong,
}

// The offsets the C compiler gives these on a 64-bit system.
const _: () = {
    assert!(std::mem::offset_of!(xmlParserCtxtFields, wellFormed) == 24);
    assert!(std::mem::offset_of!(xmlParserCtxtFields, input) == 56);
    assert!(std::mem::offset_of!(xmlParserCtxtFields, errNo) == 136);
    assert!(std::mem::offset_of!(xmlParserCtxtFields, instate) == 272);
    assert!(std::mem::offset_of!(xmlParserCtxtFields, inSubset) == 336);
    assert!(std::mem::offset_of!(xmlSAXHandler, initialized) == 216);
    assert!(std::mem::size_of::<xmlSAXHandler>() == 256);
};

#[link(name = "xml2")]
unsafe extern "C" {
    pub fn xmlCreatePushParserCtxt(
        sax: *const xmlSAXHandler,
        user_data: *mut c_void,
        chunk: *const c_char,
        size: c_int,
        filename: *const c_char,
    ) -> *mut xmlParserCtxtFields;
    pub fn xmlParseChunk(ctxt: *mut xmlParserCtxtFields, chunk: *const c_char, size: c_int, terminate: c_int) -> c_int;
    pub fn xmlCtxtSetOptions(ctxt: *mut xmlParserCtxtFields, options: c_int) -> c_int;
    pub fn xmlCtxtGetLastError(ctxt: *mut c_void) -> *const xmlError;
    pub fn xmlGetDocEntity(doc: *const xmlDoc, name: *const xmlChar) -> *mut xmlEntity;
    pub fn xmlStopParser(ctxt: *mut xmlParserCtxtFields);
    pub fn xmlGetPredefinedEntity(name: *const xmlChar) -> *mut xmlEntity;
}
