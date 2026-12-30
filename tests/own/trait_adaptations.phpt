--TEST--
Combinations of traits and adaptations
--FILE--
<?php
// diamond: same method through two traits, no conflict
trait Base { function hi() { return "hi"; } static function make() { return new static; } }
trait L { use Base; function l() { return "l"; } }
trait R { use Base; function r() { return "r"; } }
class D { use L, R; }
echo (new D)->hi(), (new D)->l(), (new D)->r(), get_class(D::make()), "\n";
// own method wins over trait, alias to the trait one
trait O { function f() { return "trait f"; } function g() { return "trait g"; } }
class W { use O { f as protected traitF; } function f() { return "own f+" . $this->traitF(); } }
echo (new W)->f(), (new W)->g(), "\n";
// abstract from trait satisfied by parent
abstract class P { function need() { return "parent need"; } }
trait A1 { abstract function need(); function go() { return $this->need(); } }
class Ch extends P { use A1; }
echo (new Ch)->go(), "\n";
// interface method satisfied by trait with alias
interface I { function run(); }
trait Runner { function exec() { return "exec"; } }
class Impl implements I { use Runner { exec as run; } }
echo (new Impl)->run(), (new Impl)->exec(), "\n";
var_dump((new Impl) instanceof I);
// trait method overrides parent's method
class Par { function who() { return "par"; } function call() { return $this->who(); } }
trait Over { function who() { return "trait+" . parent::who(); } }
class Kid extends Par { use Over; }
echo (new Kid)->call(), "\n";
// as private then call from within, subclass cannot call
trait Pv { function secret() { return "s"; } }
class Own { use Pv { secret as private; } function open() { return $this->secret(); } }
class Sub extends Own { function try() { try { return $this->secret(); } catch (Error $e) { return $e->getMessage(); } } }
echo (new Own)->open(), (new Sub)->try(), "\n";
// static var in method used by two classes and alias
trait Cnt { function inc() { static $n = 0; return ++$n; } }
class C1 { use Cnt { inc as inc2; } } class C2 { use Cnt; }
$a = new C1; $b = new C2;
echo $a->inc(), $a->inc(), $a->inc2(), $a->inc2(), $b->inc(), $b->inc2 ?? "", "\n";
// callable strings and array callables with alias
echo call_user_func([new C1, 'inc2']), call_user_func('C1::inc2' === '' ? '' : [new C1, 'INC2']), "\n";
// static alias called statically and with static::
trait St { static function create() { return static::class; } static function name() { return self::class; } }
class S1 { use St { create as build; } } class S2 extends S1 {}
echo S1::build(), S2::build(), S2::create(), S2::name(), "\n";
// closures inside aliased methods keep working
trait Cl { function mk() { return function() { return __CLASS__ . ":" . static::class . ":" . __TRAIT__; }; } }
class K1 { use Cl { mk as mk2; } }
echo ((new K1)->mk2())(), ((new K1)->mk())(), "\n";
// get_class_methods from inside and outside, private hidden
class Vis { use Pv { secret as private sec2; } private function p() {} protected function q() {} public function pub() { return get_class_methods($this); } }
echo implode(",", get_class_methods('Vis')), "|", implode(",", (new Vis)->pub()), "\n";
// method_exists / is_callable with alias private
var_dump(method_exists('Vis', 'sec2'), is_callable([new Vis, 'sec2']));
// __call fallback for hidden alias
class Mg { use Pv { secret as private hid; } function __call($n, $a) { return "magic:$n"; } }
echo (new Mg)->hid(), (new Mg)->secret(), "\n";
// reflection of alias
$rm = new ReflectionMethod('K1', 'mk2'); echo $rm->name, " ", $rm->getDeclaringClass()->name, " ", $rm->class, "\n";
$rc = new ReflectionClass('C1'); echo implode(",", array_map(fn($m) => $m->name, $rc->getMethods())), "\n";
// static property in trait per class
trait Sp { public static $count = 0; static function bump() { return ++static::$count; } }
class Q1 { use Sp; } class Q2 { use Sp; }
Q1::bump(); Q1::bump(); Q2::bump(); echo Q1::$count, Q2::$count, "\n";
--EXPECT--
hilrD
own f+trait ftrait g
parent need
execexec
bool(true)
trait+par
sCall to private method Own::secret() from scope Sub
12121
34
S1S2S2S1
K1:K1:ClK1:K1:Cl
pub,secret|p,q,pub,sec2,secret
bool(true)
bool(false)
magic:hids
mk2 K1 K1
inc2,inc
21

