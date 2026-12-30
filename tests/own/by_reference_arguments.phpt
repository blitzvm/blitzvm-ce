--TEST--
By-reference arguments in traces and func_get_args()
--FILE--
<?php
function f(array &$a, $b = 1) { $a[] = 2; debug_print_backtrace(); var_dump(func_get_args(), func_num_args()); $b = 9; var_dump(func_get_args()); var_dump(debug_backtrace()[0]['args']); }
$x = [1]; f($x); var_dump($x);
function g(...$r) { foreach ($r as &$v) $v++; var_dump(func_get_args(), func_get_arg(1)); }
function h(&...$r) { $r[0]++; var_dump(func_get_args()); debug_print_backtrace(); }
$p = 1; $q = 2; g($p, $q); h($p, $q); var_dump($p);
function gen(&$z) { $z++; yield func_get_args(); debug_print_backtrace(); }
$z = 1; foreach (gen($z) as $v) var_dump($v); echo $z, "\n";
$arr = [3,1,2]; usort($arr, function($a, $b) { return $a <=> $b; }); var_dump($arr); sort($arr); array_push($arr, 4); echo json_encode($arr), "\n";
--EXPECTF--
#0 %s(3): f(Array)
array(1) {
  [0]=>
  array(2) {
    [0]=>
    int(1)
    [1]=>
    int(2)
  }
}
int(1)
array(1) {
  [0]=>
  array(2) {
    [0]=>
    int(1)
    [1]=>
    int(2)
  }
}
array(1) {
  [0]=>
  array(2) {
    [0]=>
    int(1)
    [1]=>
    int(2)
  }
}
array(2) {
  [0]=>
  int(1)
  [1]=>
  int(2)
}
array(2) {
  [0]=>
  int(1)
  [1]=>
  int(2)
}
int(2)
array(2) {
  [0]=>
  int(2)
  [1]=>
  int(2)
}
#0 %s(6): h(2, 2)
int(2)
array(1) {
  [0]=>
  int(2)
}
#0 %s(8): gen(2)
2
array(3) {
  [0]=>
  int(1)
  [1]=>
  int(2)
  [2]=>
  int(3)
}
[1,2,3,4]
