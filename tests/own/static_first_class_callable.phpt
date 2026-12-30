--TEST--
static:: in first-class callables of P::s(...)
--FILE--
<?php
class P {
    public static function s() { echo static::class, "\n"; return static fn() => static::class; }
    public static function make() { return P::s(...); }
    public static function selfm() { return self::s(...); }
    public static function parentm() { return null; }
    public static function st() { return static::s(...); }
    public function inst() { return P::s(...); }
}
class C extends P {
    public static function viaParent() { return parent::s(...); }
    public static function viaName() { return P::s(...); }
}
class U { public static function go() { return C::s(...); } }
foreach ([P::s(...), C::s(...), C::make(), C::selfm(), C::st(), (new C)->inst(), C::viaParent(), C::viaName(), U::go()] as $f) {
    $f();
    $r = new ReflectionFunction($f);
    var_dump($r->getClosureCalledClass()?->name, $r->getClosureScopeClass()?->name);
}
$a = Closure::fromCallable('C::make'); $a()();
call_user_func(C::viaName());
array_map(C::selfm(), []);
--EXPECT--
P
string(1) "P"
string(1) "P"
C
string(1) "C"
string(1) "P"
P
string(1) "P"
string(1) "P"
C
string(1) "C"
string(1) "P"
C
string(1) "C"
string(1) "P"
P
string(1) "P"
string(1) "P"
C
string(1) "C"
string(1) "P"
P
string(1) "P"
string(1) "P"
C
string(1) "C"
string(1) "P"
P
P
