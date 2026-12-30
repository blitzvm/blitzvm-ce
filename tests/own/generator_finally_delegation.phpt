--TEST--
finally blocks through yield from
--FILE--
<?php
function inner() {
    try {
        echo "inner start\n";
        yield 1;
        yield 2;
    } finally {
        echo "inner finally\n";
    }
}
function outer() {
    try {
        echo "outer start\n";
        yield from inner();
        yield 3;
    } finally {
        echo "outer finally\n";
    }
}

// destroyed in the middle of the delegation: the delegate first
$g = outer(); $g->current();
unset($g);
echo "-- 1\n";

// the delegate is also held elsewhere: it keeps running
$in = inner();
function outer2($in) {
    try {
        yield from $in;
    } finally {
        echo "outer2 finally\n";
    }
}
$g = outer2($in); $g->current();
unset($g);
echo "after outer2\n";
unset($in);
echo "-- 2\n";

// three levels
function a() { try { yield 1; } finally { echo "a finally\n"; } }
function b() { try { yield from a(); } finally { echo "b finally\n"; } }
function c() { try { yield from b(); } finally { echo "c finally\n"; } }
$g = c(); $g->current(); unset($g);
echo "-- 3\n";

// delegation with an outer finally and a plain delegate (no finally)
function plain() { yield 1; yield 2; }
function wrap() { try { yield from plain(); } finally { echo "wrap finally\n"; } }
$g = wrap(); $g->current(); unset($g);
echo "-- 4\n";

// foreach over a generator inside a try, loop abandoned by an exception
function source() {
    try {
        yield 1; yield 2; yield 3;
    } finally {
        echo "source finally\n";
    }
}
function consume() {
    try {
        foreach (source() as $v) {
            echo "v=$v\n";
            if ($v == 2) throw new Exception("stop");
        }
    } catch (Exception $e) {
        echo "caught ", $e->getMessage(), "\n";
    }
    echo "consume done\n";
}
consume();
echo "-- 5\n";

// foreach inside the generator's try over another generator: the loop's iterator
// is freed before the generator's own finally
function pipe() {
    try {
        foreach (source() as $v) {
            yield $v;
        }
    } finally {
        echo "pipe finally\n";
    }
}
$g = pipe(); $g->current(); unset($g);
echo "-- 6\n";

// a generator stored in an object property, released with the object
class Holder {
    public $gen;
    function __construct() { $this->gen = source(); $this->gen->current(); }
    function __destruct() { echo "holder destruct\n"; }
}
$h = new Holder;
$h = null;
echo "-- 7\n";

// generator in an array
$list = [source(), source()];
foreach ($list as $x) $x->current();
unset($x);
$list = [];
echo "-- 8\n";

// generator destroyed during exception unwinding
function thrower() {
    $g = source();
    $g->current();
    throw new Exception("unwinding");
}
try { thrower(); } catch (Exception $e) { echo "caught ", $e->getMessage(), "\n"; }
echo "-- 9\n";

// request end with generators still suspended
$keep1 = source(); $keep1->current();
$keep2 = outer(); $keep2->current();
echo "end of script\n";
--EXPECT--
outer start
inner start
inner finally
outer finally
-- 1
inner start
outer2 finally
after outer2
inner finally
-- 2
a finally
b finally
c finally
-- 3
wrap finally
-- 4
v=1
v=2
source finally
caught stop
consume done
-- 5
source finally
pipe finally
-- 6
holder destruct
source finally
-- 7
source finally
source finally
-- 8
source finally
caught unwinding
-- 9
outer start
inner start
end of script
inner finally
outer finally
source finally

