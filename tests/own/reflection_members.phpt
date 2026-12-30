--TEST--
Reflection: visibility of writes, hooks, enum methods, parameter defaults
--FILE--
<?php
class P { public int $a = 1; public private(set) string $b = 'x'; public string $h { get => 'v'; } }
enum E { case A; public function f() {} }
function f(?stdClass $a = null, $b = 0, array $c = []) {}
function g(?string $s = null) { static $n = strlen('ab'); }
var_dump((new ReflectionProperty(P::class, 'a'))->isWritable(null, new P));
var_dump((new ReflectionProperty(P::class, 'b'))->isWritable(null, new P));
var_dump((new ReflectionProperty(P::class, 'b'))->isWritable(P::class, new P));
var_dump((new ReflectionProperty(P::class, 'h'))->getHook(PropertyHookType::Get)->name);
var_dump(get_class((new ReflectionMethod(E::class, 'f'))->getDeclaringClass()));
var_dump(ReflectionMethod::createFromMethodName('E::f')->name);
foreach (['f', 'g'] as $n) { foreach ((new ReflectionFunction($n))->getParameters() as $p) echo $p, "\n"; }
var_dump((new ReflectionFunction('g'))->getStaticVariables());
--EXPECT--
bool(true)
bool(false)
bool(true)
string(7) "$h::get"
string(14) "ReflectionEnum"
string(1) "f"
Parameter #0 [ <optional> ?stdClass $a = NULL ]
Parameter #1 [ <optional> $b = 0 ]
Parameter #2 [ <optional> array $c = [] ]
Parameter #0 [ <optional> ?string $s = NULL ]
array(1) {
  ["n"]=>
  NULL
}