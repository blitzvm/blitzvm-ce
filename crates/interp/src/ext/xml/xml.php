<?php
// The class of ext/xml; its functions are implemented in Rust.

final class XMLParser
{
    public function __construct() { throw new Error('Cannot directly construct XMLParser, use xml_parser_create() or xml_parser_create_ns() instead'); }
}
