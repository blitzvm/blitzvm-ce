--TEST--
Static calls do not reach a parent private method past the class own one
--FILE--
<?php
// zend_std_get_static_method: self::, static::, parent::, a class name, $cls:: and $cls::$name().
function t(callable $f) { try { echo $f(), "\n"; } catch (Error $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; } }
class A {
    private static function priv($x = 0) { return "A::priv($x) " . static::class; }
    protected static function prot($x = 0) { return "A::prot($x) " . static::class; }
    private function inst() { return 'A::inst ' . static::class; }
    protected function instProt() { return 'A::instProt ' . static::class; }
    public static function viaSelf() { return self::priv(1) . ' ' . self::prot(2); }
    public static function viaStatic() { return static::priv(3); }
    public static function viaName() { return A::priv(4) . ' ' . B::prot(5); }
    public function viaInst() { return self::inst() . ' ' . A::instProt() . ' ' . static::inst(); }
    public static function viaStaticProt() { return static::prot(6); }
}
class B extends A {
    public static function up() { return parent::priv(); }
    public static function upProt() { return parent::prot(); }
    public static function selfPriv() { return self::priv(); }
    public static function name() { return A::priv(); }
    public function upInst() { return parent::inst(); }
    public function upInstProt() { return parent::instProt() . ' ' . self::instProt() . ' ' . A::instProt(); }
}
class C extends A { private static function priv($x = 0) { return "C::priv($x)"; } protected static function prot($x = 0) { return "C::prot($x)"; } }
class S {
    private static function priv() { return 'direct'; }
    protected static function prot() { return 'direct'; }
    private function inst() { return 'direct'; }
    public static function __callStatic($n, $a) { return "__callStatic($n," . json_encode($a) . ') ' . static::class; }
}
class SC extends S { public static function up() { return parent::priv(1) . ' ' . parent::prot() . ' ' . self::priv(2) . ' ' . static::priv(3); } }
class Both {
    private function inst() { return 'direct'; }
    private static function st() { return 'direct'; }
    public function __call($n, $a) { return "__call($n)"; }
    public static function __callStatic($n, $a) { return "__callStatic($n)"; }
}
class BothC extends Both { public function go() { return parent::inst() . ' ' . Both::st() . ' ' . self::inst() . ' ' . static::inst() . ' ' . self::nope(); } public static function sgo() { return parent::inst() . ' ' . Both::st(); } }
echo "-- class name from outside\n";
t(fn() => A::priv());
t(fn() => A::prot());
t(fn() => A::inst());
t(fn() => B::priv());
t(fn() => S::priv(1));
t(fn() => S::Prot());
t(fn() => S::inst());
t(fn() => Both::inst());
echo "-- inside\n";
t(fn() => A::viaSelf());
t(fn() => B::viaSelf());
t(fn() => A::viaStatic());
t(fn() => B::viaStatic());
t(fn() => C::viaStatic());
t(fn() => C::viaStaticProt());
t(fn() => A::viaName());
t(fn() => (new A)->viaInst());
t(fn() => (new B)->viaInst());
echo "-- child\n";
t(fn() => B::up());
t(fn() => B::upProt());
t(fn() => B::selfPriv());
t(fn() => B::name());
t(fn() => (new B)->upInst());
t(fn() => (new B)->upInstProt());
t(fn() => SC::up());
t(fn() => (new BothC)->go());
t(fn() => BothC::sgo());
echo "-- run-time class and name\n";
foreach (['A', 'S', 'B'] as $cls) {
    t(fn() => $cls::priv());
    t(fn() => $cls::prot(1));
    foreach (['priv', 'Prot'] as $n) {
        t(fn() => $cls::$n());
        t(fn() => $cls::{$n}(...[1]));
    }
}
t(fn() => A::{'priv'}());
$o = new A;
t(fn() => $o::priv());
echo "-- named and spread\n";
t(fn() => A::priv(x: 1));
t(fn() => A::priv(...[1]));
t(fn() => S::priv(...['x' => 1]));
t(fn() => S::priv(x: 1));
echo "-- class declared later\n";
if (true) {
    class Late { private static function priv() { return 'direct'; } protected static function prot() { return 'direct'; } public static function ok() { return 'ok ' . LateC::prot2(); } }
    class LateC extends Late { protected static function prot2() { return 'direct'; } }
    class LateM { private static function priv() { return 'direct'; } public static function __callStatic($n, $a) { return "__callStatic($n)"; } }
}
for ($i = 0; $i < 2; $i++) {
    t(fn() => Late::priv());
    t(fn() => Late::ok());
    t(fn() => LateM::priv());
}
--EXPECTF--
-- class name from outside
Error: Call to private method A::priv() from global scope
Error: Call to protected method A::prot() from global scope
Error: Call to private method A::inst() from global scope
Error: Call to private method A::priv() from global scope
__callStatic(priv,[1]) S
__callStatic(Prot,[]) S
__callStatic(inst,[]) S
__callStatic(inst)
-- inside
A::priv(1) A A::prot(2) A
A::priv(1) B A::prot(2) B
A::priv(3) A
A::priv(3) B
Error: Call to private method C::priv() from scope A
C::prot(6)
A::priv(4) A A::prot(5) B
A::inst A A::instProt A A::inst A
A::inst B A::instProt B A::inst B
-- child
Error: Call to private method A::priv() from scope B
A::prot(0) B
Error: Call to private method A::priv() from scope B
Error: Call to private method A::priv() from scope B
Error: Call to private method A::inst() from scope B
A::instProt B A::instProt B A::instProt B
__callStatic(priv,[1]) SC direct __callStatic(priv,[2]) SC __callStatic(priv,[3]) SC
__call(inst) __call(st) __call(inst) __call(inst) __call(nope)
__callStatic(inst) __callStatic(st)
-- run-time class and name
Error: Call to private method A::priv() from global scope
Error: Call to protected method A::prot() from global scope
Error: Call to private method A::priv() from global scope
Error: Call to private method A::priv() from global scope
Error: Call to protected method A::Prot() from global scope
Error: Call to protected method A::Prot() from global scope
__callStatic(priv,[]) S
__callStatic(prot,[1]) S
__callStatic(priv,[]) S
__callStatic(priv,[1]) S
__callStatic(Prot,[]) S
__callStatic(Prot,[1]) S
Error: Call to private method A::priv() from global scope
Error: Call to protected method A::prot() from global scope
Error: Call to private method A::priv() from global scope
Error: Call to private method A::priv() from global scope
Error: Call to protected method A::Prot() from global scope
Error: Call to protected method A::Prot() from global scope
Error: Call to private method A::priv() from global scope
Error: Call to private method A::priv() from global scope
-- named and spread
Error: Call to private method A::priv() from global scope
Error: Call to private method A::priv() from global scope
__callStatic(priv,{"x":1}) S
__callStatic(priv,{"x":1}) S
-- class declared later
Error: Call to private method Late::priv() from global scope
ok direct
__callStatic(priv)
Error: Call to private method Late::priv() from global scope
ok direct
__callStatic(priv)

