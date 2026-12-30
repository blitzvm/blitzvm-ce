--TEST--
Objects made and released in destructors
--FILE--
<?php
// destructors that release, create and call; visibility; inheritance; the strict switch
class A { public $kid; function __construct(public $n) {} function __destruct() { echo "d{$this->n} in\n"; $this->kid = null; echo "d{$this->n} out\n"; } }
$a = new A(1); $a->kid = new A(2); $a->kid->kid = new A(3); $a = null; echo "after chain\n";
class B { function __construct(public $n) {} function __destruct() { echo "dB{$this->n}\n"; if ($this->n < 3) { $t = new B($this->n + 1); } echo "dB{$this->n} end\n"; } }
$b = new B(1); $b = null; echo "after spawn\n";
class P { function __destruct() { echo "P::__destruct ", static::class, "\n"; } }
class Q extends P {}
class R extends P { function __destruct() { echo "R first\n"; parent::__destruct(); } }
$q = new Q; $q = null; $r = new R; $r = null; echo "after inherit\n";
class Plain { public $v; }
function early() { $p = new Plain; $p->v = new A('held'); return 1; }
early(); echo "after early\n";
class Cnt { static $n = 0; function __destruct() { self::$n++; } }
for ($i = 0; $i < 1000; $i++) { $c = new Cnt; }
$c = null; var_dump(Cnt::$n);
function many() { for ($i = 0; $i < 100; $i++) { $x = [new Cnt, new Cnt]; } }
many(); var_dump(Cnt::$n);
$x = new A('explicit'); $x->__destruct(); echo "after explicit\n"; $x = null; echo "after explicit null\n";
$w = new A('weak'); $wr = WeakReference::create($w); $w = null; var_dump($wr->get());
class L { function __construct(public $n) {} function __destruct() { echo str_repeat("-", 2), "L{$this->n} ", strlen("x"), "\n"; } }
function three() { $a = new L(1); $b = new L(2); $c = new L(3); }
three(); echo "after three\n";
function boom() { $a = new L(4); $b = new L(5); throw new Exception("boom"); }
try { boom(); } catch (Exception $e) { echo "caught ", $e->getMessage(), "\n"; }
echo "end\n";
--EXPECTF--
d1 in
d2 in
d3 in
d3 out
d2 out
d1 out
after chain
dB1
dB1 end
dB2
dB2 end
dB3
dB3 end
after spawn
P::__destruct Q
R first
P::__destruct R
after inherit
dheld in
dheld out
after early
int(1000)
int(1200)
dexplicit in
dexplicit out
after explicit
dexplicit in
dexplicit out
after explicit null
dweak in
dweak out
NULL
--L1 1
--L2 1
--L3 1
after three
--L4 1
--L5 1
caught boom
end

