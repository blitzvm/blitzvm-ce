--TEST--
Asymmetric visibility and types of static properties
--FILE--
<?php
function t(string $label, callable $f) {
    try { $r = $f(); echo $label, ": ", json_encode($r), "\n"; }
    catch (Throwable $e) { echo $label, ": ", get_class($e), ": ", $e->getMessage(), "\n"; }
}

class A {
    public static $pub = 1;
    protected static $prot = 2;
    private static $priv = 3;
    public static $arr = [];
    public static int $typed = 5;
    public private(set) static int $asym = 7;
    public static function writeSelf() { self::$pub = 10; self::$prot = 20; self::$priv = 30; return [self::$pub, self::$prot, self::$priv]; }
    public static function writeStatic() { static::$pub = 11; static::$prot = 21; static::$priv = 31; return [static::$pub, static::$prot, static::$priv]; }
    public static function writeName() { A::$pub = 12; A::$prot = 22; A::$priv = 32; return [A::$pub, A::$prot, A::$priv]; }
    public static function nested() { static::$arr['x']['y'] = 1; self::$arr['x']['z'] = 2; A::$arr['w'][] = 3; return self::$arr; }
    public static function unsetNested() { unset(static::$arr['x']['y']); unset(self::$arr['w']); return self::$arr; }
    public static function asym() { self::$asym = 8; static::$asym++; return self::$asym; }
    public static function typed() { static::$typed = "42"; return static::$typed; }
}
class B extends A {
    public static $own = 'b';
    public static $pub = 100;           // redeclared
    public static function inh() { self::$pub = 101; parent::$pub = 102; static::$prot = 201; return [self::$pub, parent::$pub, static::$prot]; }
    public static function priv() { return self::$priv; }
    public static function privWrite() { self::$priv = 1; }
}
class C extends B {}

t("self", fn() => A::writeSelf());
t("static A", fn() => A::writeStatic());
t("static B", fn() => B::writeStatic());
t("static C", fn() => C::writeStatic());
t("name", fn() => A::writeName());
t("inh", fn() => B::inh());
t("pub values", fn() => [A::$pub, B::$pub, C::$pub]);
t("outside pub", function () { A::$pub = 5; B::$pub = 6; C::$pub = 7; return [A::$pub, B::$pub, C::$pub]; });
t("outside prot", function () { A::$prot = 5; });
t("outside priv", function () { A::$priv = 5; });
t("nested", fn() => A::nested());
t("nested B", fn() => B::nested());
t("unset nested", fn() => C::unsetNested());
t("outside nested", function () { A::$arr['q']['r'] = 9; B::$arr['q']['s'] = 8; unset(A::$arr['q']['r']); return A::$arr; });
t("asym inside", fn() => A::asym());
t("asym outside", function () { A::$asym = 9; });
t("asym read", fn() => A::$asym);
t("typed", fn() => A::typed());
t("typed bad", function () { A::$typed = "abc"; });

trait T {
    public static $tp = 1;
    protected static $tq = 2;
    private static $tr = 3;
    public static $tarr = [];
    public static function w() { self::$tp = 5; static::$tq = 6; self::$tr = 7; self::$tarr['a']['b'] = 1; return [self::$tp, static::$tq, self::$tr, self::$tarr]; }
}
class U1 { use T; }
class U2 { use T; }
class U3 extends U1 {}
t("trait U1", fn() => U1::w());
t("trait U2", fn() => U2::w());
t("trait U3", fn() => U3::w());
t("trait outside", function () { U1::$tp = 50; U2::$tp = 60; U3::$tp = 70; return [U1::$tp, U2::$tp, U3::$tp]; });
t("trait outside prot", function () { U1::$tq = 1; });
t("trait outside priv", function () { U2::$tr = 1; });

// classes declared after first use, through eval and include
t("early", fn() => A::writeSelf());
eval('class E1 { public static $p = 1; protected static $q = 2; public static $a = []; static function w() { static::$q = 3; static::$a["k"]["j"] = 4; return [static::$p, static::$q, static::$a]; } }
class E2 extends E1 { public static $p = 9; }');
t("eval E1", fn() => E1::w());
t("eval E2", fn() => E2::w());
t("eval outside", function () { E1::$p = 2; E2::$p = 3; E1::$a['z']['y'] = 1; return [E1::$p, E2::$p, E1::$a]; });
t("eval outside prot", function () { E1::$q = 5; });
$f = sys_get_temp_dir() . '/r407_inc_' . getmypid() . '.php';
file_put_contents($f, '<?php class I1 { public static $p = 1; private static $q = 2; protected static $r = 3; public static $a = [];
 static function w() { self::$q = 4; static::$r = 5; static::$a["k"]["j"] = 6; return [self::$p, self::$q, static::$r, self::$a]; } }
class I2 extends I1 { public static $p = 8; }
trait IT { public static $t = 1; public static function w2() { self::$t = 2; static::$t++; return self::$t; } }
class I3 { use IT; }');
include $f;
unlink($f);
t("inc I1", fn() => I1::w());
t("inc I2", fn() => I2::w());
t("inc outside", function () { I1::$p = 20; I2::$p = 30; I1::$a['m']['n'] = 1; return [I1::$p, I2::$p, I1::$a]; });
t("inc outside priv", function () { I1::$q = 5; });
t("inc trait", fn() => I3::w2());
t("inc trait outside", function () { I3::$t = 40; return I3::$t; });
t("late A", fn() => [A::writeStatic(), A::nested()]);

// spl kind through subclasses
class MyAO extends ArrayObject { public $x = 1; }
class MyAO2 extends MyAO {}
$o = new MyAO2([1, 2]);
$o['k'] = 3; $o->x = 5; $o->x += 2;
echo count($o), " ", $o->x, " ", json_encode($o->getArrayCopy()), "\n";
--EXPECT--
self: [10,20,30]
static A: [11,21,31]
static B: [11,21,31]
static C: [11,21,31]
name: [12,22,32]
inh: [101,102,201]
pub values: [102,101,101]
outside pub: [5,7,7]
outside prot: Error: Cannot access protected property A::$prot
outside priv: Error: Cannot access private property A::$priv
nested: {"x":{"y":1,"z":2},"w":[3]}
nested B: {"x":{"y":1,"z":2},"w":[3,3]}
unset nested: {"x":{"z":2}}
outside nested: {"x":{"z":2},"q":{"s":8}}
asym inside: 9
asym outside: Error: Cannot modify private(set) property A::$asym from global scope
asym read: 9
typed: 42
typed bad: TypeError: Cannot assign string to property A::$typed of type int
trait U1: [5,6,7,{"a":{"b":1}}]
trait U2: [5,6,7,{"a":{"b":1}}]
trait U3: [5,6,7,{"a":{"b":1}}]
trait outside: [70,60,70]
trait outside prot: Error: Cannot access protected property U1::$tq
trait outside priv: Error: Cannot access private property U2::$tr
early: [10,20,30]
eval E1: [1,3,{"k":{"j":4}}]
eval E2: [9,3,{"k":{"j":4}}]
eval outside: [2,3,{"k":{"j":4},"z":{"y":1}}]
eval outside prot: Error: Cannot access protected property E1::$q
inc I1: [1,4,5,{"k":{"j":6}}]
inc I2: [1,4,5,{"k":{"j":6}}]
inc outside: [20,30,{"k":{"j":6},"m":{"n":1}}]
inc outside priv: Error: Cannot access private property I1::$q
inc trait: 3
inc trait outside: 40
late A: [[11,21,31],{"x":{"z":2,"y":1},"q":{"s":8},"w":[3]}]
3 7 {"0":1,"1":2,"k":3}

