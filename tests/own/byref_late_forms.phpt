--TEST--
Unknown named parameters
--FILE--
<?php
//
function a($x) { return func_get_args(); } function b($x = 1, $y = 2) { return func_num_args(); } function c(...$r) { return $r; } function d($x, ...$r) { return [func_get_args(), $r]; } function e() { return func_get_arg(0); }
class M { function m($x = 0) { return func_get_args(); } static function s($x = 0) { return func_num_args(); } function __construct($q = 0) { func_get_args(); } }
function t($n, $f) { try { echo $n, ' ', json_encode($f()), "\n"; } catch (Throwable $e) { echo $n, ' ', get_class($e), ' ', $e->getMessage(), "\n"; } }
t('a', fn() => a(1, zz: 2)); t('a2', fn() => a(...[1, 'zz' => 2])); t('a3', fn() => call_user_func_array('a', [1, 'zz' => 2])); t('a4', fn() => a(x: 1)); t('a5', fn() => a(...['x' => 1])); t('b', fn() => b(1, zz: 2)); t('b2', fn() => b(y: 5)); t('b3', fn() => b(...['y' => 5]));
t('c', fn() => c(1, zz: 2)); t('d', fn() => d(1, 2, zz: 3)); t('d2', fn() => d(...[1, 2, 'zz' => 3])); t('e', fn() => e(zz: 1)); t('e2', fn() => e(...['zz' => 1])); t('a6', fn() => a(...[1, 2, 3])); t('a7', fn() => a(1, x: 2));
t('m', fn() => (new M)->m(zz: 1)); t('m2', fn() => (new M)->m(...['zz' => 1])); t('s', fn() => M::s(zz: 1)); t('s2', fn() => M::s(...['zz' => 1])); t('new', fn() => new M(zz: 1)); t('new2', fn() => new M(...['zz' => 1])); t('cu', fn() => call_user_func([new M, 'm'], zz: 1));
if (1) { function late($x) { return func_get_args(); } }
t('cl', fn() => (function ($x = 0) { return func_get_args(); })(zz: 1)); t('late', fn() => late(1, zz: 2)); t('late2', fn() => late(...[1, 'zz' => 2])); t('late3', fn() => late(x: 1)); t('many', fn() => a(...range(1, 20)));
--EXPECTF--
a a Error Unknown named parameter $zz
a2 a2 Error Unknown named parameter $zz
a3 a3 Error Unknown named parameter $zz
a4 [1]
a5 [1]
b b Error Unknown named parameter $zz
b2 2
b3 2
c {"0":1,"zz":2}
d [[1,2],{"0":2,"zz":3}]
d2 [[1,2],{"0":2,"zz":3}]
e e Error Unknown named parameter $zz
e2 e2 Error Unknown named parameter $zz
a6 [1,2,3]
a7 a7 Error Named parameter $x overwrites previous argument
m m Error Unknown named parameter $zz
m2 m2 Error Unknown named parameter $zz
s s Error Unknown named parameter $zz
s2 s2 Error Unknown named parameter $zz
new new Error Unknown named parameter $zz
new2 new2 Error Unknown named parameter $zz
cu cu Error Unknown named parameter $zz
cl cl Error Unknown named parameter $zz
late late Error Unknown named parameter $zz
late2 late2 Error Unknown named parameter $zz
late3 [1]
many [1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20]

