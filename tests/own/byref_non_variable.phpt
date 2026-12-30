--TEST--
What can and cannot be passed by reference
--FILE--
<?php
// A non-variable sent to a by-reference parameter: php throws while sending, the callee never runs, later arguments are not evaluated.
$log = [];
function say($s) { global $log; $log[] = $s; return $s; }
function f(&$a, &$b = null) { say('f ran'); $b++; }
function g() { say('g ran'); return 1; }
function v(&...$r) { say('v ran'); foreach ($r as &$x) { $x++; } }
function w($a, &$b) { say('w ran'); $b = 9; }
class L {
  function m(&$a, &$b = null) { say('m ran'); $b++; }
  static function s(&$a, &$b = null) { say('s ran'); $b++; }
  function __construct(&$a = null, &$b = null) { say('ctor ran'); }
  function __invoke(&$a) { say('invoke ran'); }
}
set_error_handler(function ($n, $s) { echo "[", $n, ": ", $s, "] "; return true; });
function run($name, $t) {
  global $log; $log = [];
  try { $t(); echo "$name: no error"; } catch (Error $e) { echo "$name: ", get_class($e), ': ', str_replace(__FILE__, 'F', $e->getMessage()); }
  echo ' [', implode(',', $log), "]\n";
}
$x = 0; $o = new L;
run('f positional', function () use (&$x) { f($z = 5, $x); });
run('f named', function () use (&$x) { f(a: $z = 5, b: $x); });
run('f named reversed', function () use (&$x) { f(b: $x, a: $z = 5); });
run('f named second', function () use (&$x) { f(a: $x, b: $z = 5); });
run('method', function () use (&$x, $o) { $o->m($z = 5, $x); });
run('method named', function () use (&$x, $o) { $o->m(b: $x, a: 7); });
run('static', function () use (&$x) { L::s($z = 5, $x); });
run('static named', function () use (&$x) { L::s(b: $x, a: 7); });
run('literal', function () use (&$x) { f(5, $x); });
run('second arg', function () use (&$x) { f($x, $z = 5); });
run('order', function () { f($z = 5, g()); });
run('order second', function () use (&$x) { f($x, 3 + g()); });
run('value then ref', function () { w(g(), 3); });
run('new', function () { new L(5); });
run('new named', function () { new L(b: 5); });
run('variadic', function () use (&$x) { v($x, 3); });
run('variadic first', function () { v(1); });
run('try finally', function () { try { f($z = 5); } finally { say('finally'); } });
run('try catch inside', function () { try { f($z = 5); } catch (Error $e) { say('caught inside'); } });
run('call result', function () { f(g()); });
run('call result method', function () use ($o) { $o->m(g()); });
run('expression', function () { f(1 + 2); });
run('array literal', function () { f([1, 2]); });
run('constant', function () { f(PHP_INT_MAX); });
run('ternary', function () use (&$x) { f($x ? 1 : 2); });
class H1 { function h(&$a) { say('h ran'); } function t() { $this->h(5); } }
run('this method in class', function () { (new H1)->t(); });
class H2 { static function h(&$a) { say('h ran'); } function t() { self::h(5); } function u() { static::h(5); } }
run('this static in class', function () { (new H2)->t(); });
run('static:: in class', function () { (new H2)->u(); });
class H3 extends L { function __construct() { parent::__construct(5); } }
run('parent ctor', function () { new H3; });
run('by-value ok', function () { w(1, $q); echo '(ok)'; });
echo "done\n";
--EXPECTF--
f positional: Error: f(): Argument #1 ($a) could not be passed by reference []
f named: Error: f(): Argument #1 ($a) could not be passed by reference []
f named reversed: Error: f(): Argument #1 ($a) could not be passed by reference []
f named second: Error: f(): Argument #2 ($b) could not be passed by reference []
method: Error: L::m(): Argument #1 ($a) could not be passed by reference []
method named: Error: L::m(): Argument #1 ($a) could not be passed by reference []
static: Error: L::s(): Argument #1 ($a) could not be passed by reference []
static named: Error: L::s(): Argument #1 ($a) could not be passed by reference []
literal: Error: f(): Argument #1 ($a) could not be passed by reference []
second arg: Error: f(): Argument #2 ($b) could not be passed by reference []
order: Error: f(): Argument #1 ($a) could not be passed by reference []
order second: Error: f(): Argument #2 ($b) could not be passed by reference [g ran]
value then ref: Error: w(): Argument #2 ($b) could not be passed by reference [g ran]
new: Error: L::__construct(): Argument #1 ($a) could not be passed by reference []
new named: Error: L::__construct(): Argument #2 ($b) could not be passed by reference []
variadic: Error: v(): Argument #2 could not be passed by reference []
variadic first: Error: v(): Argument #1 could not be passed by reference []
try finally: Error: f(): Argument #1 ($a) could not be passed by reference [finally]
try catch inside: no error [caught inside]
[8: Only variables should be passed by reference] call result: no error [g ran,f ran]
[8: Only variables should be passed by reference] call result method: no error [g ran,m ran]
expression: Error: f(): Argument #1 ($a) could not be passed by reference []
array literal: Error: f(): Argument #1 ($a) could not be passed by reference []
constant: Error: f(): Argument #1 ($a) could not be passed by reference []
ternary: Error: f(): Argument #1 ($a) could not be passed by reference []
this method in class: Error: H1::h(): Argument #1 ($a) could not be passed by reference []
this static in class: Error: H2::h(): Argument #1 ($a) could not be passed by reference []
static:: in class: Error: H2::h(): Argument #1 ($a) could not be passed by reference []
parent ctor: Error: L::__construct(): Argument #1 ($a) could not be passed by reference []
(ok)by-value ok: no error [w ran]
done

