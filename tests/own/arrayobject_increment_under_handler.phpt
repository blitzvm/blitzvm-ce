--TEST--
++ on an ArrayObject element under an error handler
--FILE--
<?php
set_error_handler(function ($no, $msg) { echo "handler: $msg\n"; global $ao; if (isset($GLOBALS['drop'])) { $ao = null; } return true; });
class A extends ArrayObject { function offsetGet($k): mixed { echo "get $k\n"; return parent::offsetGet($k); } function offsetSet($k, $v): void { echo "set $k ", var_export($v, true), "\n"; parent::offsetSet($k, $v); } }
$ao = new ArrayObject([]);
$ao["a"]++;
++$ao["b"];
$ao["c"] += 5;
$ao["d"] .= "s";
$ao["e"]--;
var_dump($ao);
$ao = new A([]);
$ao["a"]++;
var_dump(++$ao["b"]);
$ao["c"][] = 1;
var_dump(count($ao));
$drop = true;
$ao = new ArrayObject([]);
$ao["z"]++;
var_dump($ao);
--EXPECT--
handler: Undefined array key "a"
handler: Undefined array key "b"
handler: Undefined array key "c"
handler: Undefined array key "d"
handler: Undefined array key "e"
handler: Decrement on type null has no effect, this will change in the next major version of PHP
object(ArrayObject)#2 (1) {
  ["storage":"ArrayObject":private]=>
  array(5) {
    ["a"]=>
    int(1)
    ["b"]=>
    int(1)
    ["c"]=>
    int(5)
    ["d"]=>
    string(1) "s"
    ["e"]=>
    NULL
  }
}
get a
handler: Undefined array key "a"
handler: Indirect modification of overloaded element of A has no effect
get b
handler: Undefined array key "b"
handler: Indirect modification of overloaded element of A has no effect
int(1)
get c
handler: Undefined array key "c"
handler: Indirect modification of overloaded element of A has no effect
int(0)
handler: Undefined array key "z"
NULL
