--TEST--
A warning names file and line
--FILE--
<?php
$list = [1, 2];
var_dump($list[5]);
echo "after\n";
--EXPECTF--
Warning: Undefined array key 5 in %s on line 3
NULL
after
