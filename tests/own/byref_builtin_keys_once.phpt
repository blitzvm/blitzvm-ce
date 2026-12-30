--TEST--
A by-reference builtin evaluates the keys of its place once; shifted references give values
--FILE--
<?php
function f(){ echo "f;"; return 0; }
$h = [[1], [3, 2], [5]]; $i = 0;
array_push($h[$i++], 8); var_dump($i); echo json_encode($h), "\n";
$h = [[2,1]]; sort($h[f()]); echo json_encode($h), "\n";
$m = [[], []]; $n = 0; preg_match('/b/', 'abc', $m[$n++]); echo $n, json_encode($m), "\n";
$a = [[1,2,3], [4,5]]; $k = [0]; echo end($a[next($k) ?: 0]), "\n";
$k = [0, 1]; echo end($a[next($k)]), " ", current($k), "\n";
$x = 0; $g = [[3,1,2]]; array_splice($g[$x++], 0, 1); echo $x, json_encode($g), "\n";
class O { public $p = [[1]]; function __construct(public $q = [[9]]) {} }
function o() { echo "o;"; static $o = new O; return $o; }
array_push(o()->p[f()], 2); echo json_encode(o()->p), "\n";
$v = 1; $a = [&$v, 2]; $x = [array_shift($a)]; $v = 5; var_dump($x);
$v = 1; $a = [2, &$v]; $x = [array_pop($a)]; $v = 5; var_dump($x);
$v = 1; $a = ['k' => &$v]; $x = ['y' => array_shift($a)]; $v = 7; var_dump($x);
$v = [1]; $a = [&$v]; $y = array_shift($a); $v[] = 2; var_dump($y);
$v = 3; $a = [&$v]; $x = [current($a), reset($a), end($a), next($a)]; $v = 4; var_dump($x);
?>
--EXPECT--
int(1)
[[1,8],[3,2],[5]]
f;[[1,2]]
1[["b"],[]]
3
5 1
1[[1,2]]
o;f;o;[[1,2]]
array(1) {
  [0]=>
  int(1)
}
array(1) {
  [0]=>
  int(1)
}
array(1) {
  ["y"]=>
  int(1)
}
array(1) {
  [0]=>
  int(1)
}
array(4) {
  [0]=>
  int(3)
  [1]=>
  int(3)
  [2]=>
  int(3)
  [3]=>
  bool(false)
}