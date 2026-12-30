--TEST--
Traces show what the parameters hold when the trace is made
--INI--
zend.exception_ignore_args=0
--FILE--
<?php
class A {} class B {}
function f($x, $y = 2) { $x = new B; $y++; throw new Exception('x'); }
try { f(new A, 3); } catch (Exception $e) { $t = $e->getTrace()[0]['args']; echo get_class($t[0]), ' ', $t[1], "\n"; }
function g(...$a) { $a = 1; debug_print_backtrace(); }
g(1, 2);
function h($x) { $x = 'changed'; var_dump(debug_backtrace()[0]['args']); }
h('orig', 'extra');
$v = ['a'];
function k(array $list) { $list[] = 'b'; echo (new Exception)->getTraceAsString(), "\n"; var_dump(debug_backtrace()[0]['args'][0]); }
k($v);
var_dump($v);
?>
--EXPECTF--
B 4
#0 %s(6): g(1, 2)
array(2) {
  [0]=>
  string(7) "changed"
  [1]=>
  string(5) "extra"
}
#0 %s(11): k(Array)
#1 {main}
array(2) {
  [0]=>
  string(1) "a"
  [1]=>
  string(1) "b"
}
array(1) {
  [0]=>
  string(1) "a"
}
