--TEST--
The first object or static access of a class evaluates its defaults
--FILE--
<?php
class B { static $x = [FOO => 1]; }
class C extends B {}
class D { public $q = NOPE; static $s = 1; public static function f() { echo "f\n"; } }
foreach (['new B', 'new C', 'new B', 'static', 'static'] as $use) {
    try {
        match ($use) {
            'new B' => new B,
            'new C' => new C,
            'static' => print D::$s,
        };
        echo "no error\n";
    } catch (Error $e) {
        echo $e->getMessage(), "\n";
    }
}
D::f();
define('FOO', 'k');
define('NOPE', 2);
new C;
var_dump(B::$x, D::$s, (new D)->q);
// F has nothing to work out, so what its parent names is not looked for.
class E { const Y = MISSING; }
class F extends E { const Y = 1; public $p = 2; }
var_dump((new F)->p);
?>
--EXPECT--
Undefined constant "FOO"
Undefined constant "FOO"
Undefined constant "FOO"
Undefined constant "NOPE"
Undefined constant "NOPE"
f
array(1) {
  ["k"]=>
  int(1)
}
int(1)
int(2)
int(2)
