--TEST--
method_exists, is_callable, forward_static_call, serialize precision, escaping, the array pointer
--FILE--
<?php
class P { private function hidden() {} }
class C extends P {}
var_dump(method_exists('C', 'hidden'), method_exists(new C, 'hidden'));

class A {
    public static function who() { return static::class; }
    public static function test() { return [forward_static_call('A::who'), forward_static_call_array(['A', 'who'], [])]; }
}
class B extends A {}
echo implode(' ', B::test()), "\n";

abstract class D { abstract function f(); }
class E extends D { function f() {} function t() { return is_callable(['D', 'f']); } }
var_dump((new E)->t());

ini_set('serialize_precision', 20);
echo serialize(0.1), "\n";

echo escapeshellarg("a\xffb\u{e9}1'"), "\n";
echo escapeshellcmd("\u{e9}(1)"), "\n";

$a = [1, 2, 3];
next($a); next($a); next($a);
unset($a[2]);
$a[] = 4;
var_dump(current($a));

var_dump(set_include_path(''));
?>
--EXPECT--
bool(false)
bool(true)
B B
bool(false)
d:0.10000000000000000555;
'abé''1'\'''
é''\(1\)
int(4)
bool(false)
