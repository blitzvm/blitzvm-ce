--TEST--
ini_get_all() and ini_parse_quantity()
--FILE--
<?php
var_dump(ini_parse_quantity('2M'), ini_get_all('pcre', false));
ini_set('precision', '10');
var_dump(ini_get_all()['precision']);
--EXPECT--
int(2097152)
array(3) {
  ["pcre.backtrack_limit"]=>
  string(7) "1000000"
  ["pcre.jit"]=>
  string(1) "1"
  ["pcre.recursion_limit"]=>
  string(6) "100000"
}
array(4) {
  ["global_value"]=>
  string(2) "14"
  ["local_value"]=>
  string(2) "10"
  ["builtin_default_value"]=>
  string(2) "14"
  ["access"]=>
  int(7)
}
