--TEST--
A parent calls its own private method
--FILE--
<?php
// zend_get_parent_private_method (ZEND_ACC_CHANGED): a parent's code calls its own private method.
class P {
    private function m() { return 'P::m'; }
    private function n() { return 'P::n'; }
    private function k() { return 'P::k'; }
    private static function s() { return 'P::s'; }
    public function go() { return $this->m() . ' ' . $this->n() . ' ' . $this->k(); }
    public function on($o) { return $o->m(); }
    public function dyn($n) { return $this->$n(); }
    public function cb() { return call_user_func([$this, 'm']) . ' ' . $this->m(...)() . ' ' . implode(array_map([$this, 'm'], [1])) . ' ' . Closure::fromCallable([$this, 'm'])() . ' ' . [$this, 'm'](); }
    public function clo() { return (function () { return $this->m(); })(); }
    public function st() { return self::s() . ' ' . static::s() . ' ' . $this->s(); }
    public function named() { return $this->m(...[]) . ' ' . $this->v(x: 1); }
    private function v($x) { return "P::v$x"; }
}
class C extends P {
    public function m() { return 'C::m'; }
    protected function n() { return 'C::n'; }
    private function k() { return 'C::k'; }
    public static function s() { return 'C::s'; }
    public function v($x) { return "C::v$x"; }
    public function child() { return $this->m() . ' ' . $this->n() . ' ' . $this->k(); }
}
class G extends C { public function m() { return 'G::m'; } public function grand() { return $this->m() . ' ' . $this->n(); } }
class E extends P { }
class EG extends E { public function m() { return 'EG::m'; } }
foreach ([new P, new C, new G, new EG, new P] as $o) {
    echo get_class($o), ': ', $o->go(), ' | ', $o->clo(), ' | ', $o->dyn('m'), ' ', $o->dyn('n'), ' | ', $o->cb(), ' | ', $o->st(), ' | ', $o->named(), "\n";
}
echo (new C)->child(), ' | ', (new G)->child(), ' | ', (new G)->grand(), ' | ', (new C)->m(), ' | ', (new EG)->m(), "\n";
foreach ([new P, new C, new EG, new P] as $o) { echo (new P)->on($o), "\n"; }
class Z { public function m() { return 'Z::m'; } }
foreach ([new Z, new C, new Z, new P] as $o) { echo (new P)->on($o), "\n"; }
// a trait supplies the child's method, or the parent's private one
trait T { public function m() { return 'T::m in ' . self::class; } }
class CT extends P { use T; }
class TOnly { use T; }
trait TP { private function q() { return 'q in ' . self::class; } public function goq() { return $this->q(); } }
class TA { use TP; }
class TB extends TA { public function q() { return 'TB::q'; } }
class TC extends TA { use TP; }
echo (new CT)->go(), ' ', (new CT)->m(), ' ', (new TOnly)->m(), ' ', (new P)->on(new TOnly), "\n";
echo (new TA)->goq(), ' | ', (new TB)->goq(), ' | ', (new TC)->goq(), ' | ', (new TB)->q(), "\n";
// __call is not asked when the parent's private method is meant
class PM { private function m() { return 'PM::m'; } public function go() { return $this->m(); } public function __call($n, $a) { return "__call $n"; } }
class CM extends PM { private function m() { return 'CM::m'; } }
echo (new CM)->go(), ' ', (new CM)->m(), "\n";
--EXPECTF--
P: P::m P::n P::k | P::m | P::m P::n | P::m P::m P::m P::m P::m | P::s P::s P::s | P::m P::v1
C: P::m P::n P::k | P::m | P::m P::n | P::m P::m P::m P::m P::m | P::s C::s P::s | P::m P::v1
G: P::m P::n P::k | P::m | P::m P::n | P::m P::m P::m P::m P::m | P::s C::s P::s | P::m P::v1
EG: P::m P::n P::k | P::m | P::m P::n | P::m P::m P::m P::m P::m | P::s P::s P::s | P::m P::v1
P: P::m P::n P::k | P::m | P::m P::n | P::m P::m P::m P::m P::m | P::s P::s P::s | P::m P::v1
C::m C::n C::k | G::m C::n C::k | G::m C::n | C::m | EG::m
P::m
P::m
P::m
P::m
Z::m
P::m
Z::m
P::m
P::m P::n P::k T::m in CT T::m in TOnly T::m in TOnly
q in TA | q in TA | q in TC | TB::q
PM::m __call m

