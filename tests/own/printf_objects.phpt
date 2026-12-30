--TEST--
printf converts an object with a number as (int) does
--EXTENSIONS--
gmp
simplexml
--FILE--
<?php
$sxe = simplexml_load_string('<a>12</a>');
var_dump(sprintf('%d %x %.1f', gmp_init(42), gmp_init(255), gmp_init(3)), sprintf('%d %.1f', $sxe, $sxe));
var_dump(sprintf('%d', new stdClass));
?>
--EXPECTF--
string(9) "42 ff 3.0"
string(7) "12 12.0"

Warning: Object of class stdClass could not be converted to int in %s on line %d
string(1) "1"
