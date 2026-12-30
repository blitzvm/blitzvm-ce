--TEST--
SNMP: the functions that set the library's options take the cases of their enums
--EXTENSIONS--
snmp
--FILE--
<?php
var_dump(snmp_set_mib_option(Snmp\Mib::Replace, false));
var_dump(snmp_set_output_option(Snmp\Output::HexText, false));
var_dump(snmp_set_string_output_format(Snmp\StringOutput::Guess));
var_dump(snmp_set_oid_output_format(Snmp\OidOutput::Numeric));
var_dump(snmp_set_oid_numeric_print(Snmp\OidOutput::Module));
?>
--EXPECT--
NULL
NULL
NULL
bool(true)
bool(true)
