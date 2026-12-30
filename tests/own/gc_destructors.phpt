--TEST--
Destructors of objects in cycles
--FILE--
<?php
//
// its object, and the collector reruns once after destructors (php's zend_gc_collect_cycles).
// No unset()/scrub() workarounds: with a destructible class, frames release their variables
//

class D {
    public $peer;
    public function __construct(public string $name) {}
    public function __destruct() { echo "destruct {$this->name}\n"; }
}
class Plain { public $peer; }
class Resurrect {
    public $peer;
    public static $saved = [];
    public function __destruct() {
        echo "resurrect\n";
        self::$saved[] = $this;
    }
}
class Nested {
    public $peer;
    public function __destruct() {
        echo "nested gc: ", gc_collect_cycles(), "\n";
    }
}
class Thrower {
    public $peer;
    public function __destruct() { throw new Exception("from destructor"); }
}

function dtor_pair() {
    $a = new D("a");
    $b = new D("b");
    $a->peer = $b;
    $b->peer = $a;
}
function mixed_cycle() {
    $a = new D("m");
    $p = new Plain;
    $a->peer = $p;
    $p->peer = $a;
}
function resurrect() {
    $r = new Resurrect;
    $r->peer = $r;
}
function nested() {
    $n = new Nested;
    $n->peer = $n;
}
function thrower() {
    $t = new Thrower;
    $t->peer = $t;
}

dtor_pair();
echo "pair: ", gc_collect_cycles(), "\n";
echo "pair again: ", gc_collect_cycles(), "\n";
mixed_cycle();
echo "mixed: ", gc_collect_cycles(), "\n";
resurrect();
echo "resurrect: ", gc_collect_cycles(), "\n";
echo "saved: ", count(Resurrect::$saved), "\n";
echo "resurrect again: ", gc_collect_cycles(), "\n";
Resurrect::$saved = [];
echo "released: ", gc_collect_cycles(), "\n";
nested();
echo "outer: ", gc_collect_cycles(), "\n";
echo "collected so far ", gc_status()['collected'], "\n";
thrower();
try {
    gc_collect_cycles();
} catch (Exception $e) {
    echo "caught: ", $e->getMessage(), "\n";
}
unset($e);
// php collects the thrower in the rerun of the throwing call; here the next call does it.
gc_collect_cycles();
echo "collected in all ", gc_status()['collected'], "\n";
echo "end\n";
--EXPECTF--
pair: destruct a
destruct b
2
pair again: 0
mixed: destruct m
2
resurrect: resurrect
0
saved: 1
resurrect again: 0
released: 1
outer: nested gc: 0
1
collected so far 6
caught: from destructor
collected in all 7
end

