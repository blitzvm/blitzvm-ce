--TEST--
An unclosed ${...} with a fallback names the brace it lacks
--FILE--
<?php
var_dump(parse_ini_string("a=\${unset_name:-x\n"));
var_dump(parse_ini_string("[\${unset_name:-x\n"));
var_dump(parse_ini_string("[section\n"));
?>
--EXPECTF--
Warning: syntax error, unexpected end of file, expecting '}' in Unknown on line 1
 in %s on line %d
bool(false)

Warning: syntax error, unexpected end of file, expecting '}' in Unknown on line 1
 in %s on line %d
bool(false)

Warning: syntax error, unexpected end of file, expecting ']' in Unknown on line 1
 in %s on line %d
bool(false)
