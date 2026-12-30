--TEST--
++ and compound assignment at a null offset of an ArrayObject change the element
--FILE--
<?php
error_reporting(E_ALL);
$y = new ArrayObject();
$y[null]++; var_dump($y[""]);
$y[null] += 5; var_dump($y[""]);
$y[null] .= 'a'; var_dump($y[""]);
?>
--EXPECTF--
Deprecated: Using null as an array offset is deprecated, use an empty string instead in %s on line 4

Warning: Undefined array key "" in %s on line 4
int(1)

Deprecated: Using null as an array offset is deprecated, use an empty string instead in %s on line 5
int(1)

Deprecated: Using null as an array offset is deprecated, use an empty string instead in %s on line 6
int(1)