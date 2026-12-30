--TEST--
foreach by reference over generators
--FILE--
<?php
function &iter(array &$array) { foreach ($array as $key => &$value) { yield $key => $value; } }
$array = [1, 2, 3];
foreach (iter($array) as &$value) { $value *= -1; }
unset($value);
echo implode(",", $array), "\n";
function &gen(array &$array) { yield $array[1]; }
$array = [1, 2, 3];
foreach (gen($array) as &$val) { $val *= 10; }
unset($val);
echo implode(",", $array), "\n";
function main() {
    $x = 5;
    $g = (function &() use (&$x) { yield $x; })();
    foreach ($g as &$v) { $v = 9; }
    echo $x, "\n";
}
function &h(&$s) { yield $s; yield $s; }
$x = 5; foreach (h($x) as $k => &$v) { $v++; } unset($v);
echo $x, "\n";
function plain() { yield 1; }
try { foreach (plain() as &$p) {} } catch (Exception $e) { echo $e->getMessage(), "\n"; }
$a = [1, 2]; foreach (iter($a) as $k => $v) { echo "$k=$v "; } echo "\n";
$g = iter($a); echo $g->current(), $g->key(), "\n";
foreach ([1, 2] as &$q) {} unset($q);
--EXPECT--
-1,-2,-3
1,20,3
7
You can only iterate a generator by-reference if it declared that it yields by-reference
0=1 1=2 
10

