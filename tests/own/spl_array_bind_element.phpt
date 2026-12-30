--TEST--
An element of an ArrayObject can be bound to a reference
--FILE--
<?php
$a = new ArrayObject(['k' => 0]);
$v = 1;
$a['k'] = &$v;
$a['new'] = &$v;
$v = 2;
var_dump($a['k'], $a['new']);
try { $a[] = &$v; } catch (Error $e) { echo $e->getMessage(), "\n"; }
?>
--EXPECTF--
int(2)
int(2)

Notice: Indirect modification of overloaded element of ArrayObject has no effect in %s on line %d
Cannot assign by reference to an array dimension of an object
