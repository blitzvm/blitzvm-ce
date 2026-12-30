--TEST--
WeakReference and WeakMap do not keep objects alive
--FILE--
<?php
$o = new stdClass;
$r = WeakReference::create($o);
var_dump($r === WeakReference::create($o), $r->get() === $o);
$m = new WeakMap;
$m[$o] = 'value';
var_dump(count($m), $m[$o]);
unset($o);
var_dump($r->get(), count($m));
--EXPECT--
bool(true)
bool(true)
int(1)
string(5) "value"
NULL
int(0)