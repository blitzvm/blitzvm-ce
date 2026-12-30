--TEST--
array_splice and array_map keep references; compact, extract and array_intersect corner cases
--FILE--
<?php
$x = 1;
$a = [0, 1];
array_splice($a, 1, 1, [&$x]);
$b = array_map(null, [&$x], [2]);
$x = 5;
echo $a[1], " ", $b[0][0], "\n";

$self = ["a", &$self];
try { compact($self); } catch (Error $e) { echo $e->getMessage(), "\n"; }
var_dump(@compact(1));

var_dump(extract(["GLOBALS" => 1]));
var_dump(array_intersect([new stdClass], []));
?>
--EXPECT--
5 5
Recursion detected
array(0) {
}
int(1)
array(0) {
}
