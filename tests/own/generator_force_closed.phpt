--TEST--
finally blocks of a generator that is destroyed
--FILE--
<?php
// nested try/finally: inner first, then outer
function nested() {
    try {
        try {
            echo "in\n";
            yield 1;
        } finally {
            echo "inner finally\n";
        }
        echo "not reached\n";
    } finally {
        echo "outer finally\n";
    }
    echo "not reached either\n";
}
$g = nested(); $g->current(); unset($g);
echo "-- 1\n";

// catch does not run, finally does
function withcatch() {
    try {
        yield 1;
    } catch (Throwable $e) {
        echo "catch (must not run)\n";
    } finally {
        echo "finally after catch\n";
    }
}
$g = withcatch(); $g->current(); unset($g);
echo "-- 2\n";

// suspended inside the catch body
function incatch() {
    try {
        throw new Exception("x");
    } catch (Exception $e) {
        yield 1;
        echo "not reached\n";
    } finally {
        echo "finally from catch body\n";
    }
}
$g = incatch(); $g->current(); unset($g);
echo "-- 3\n";

// suspended inside a finally block: that finally is not run again, the outer one is
function infinally() {
    try {
        try {
            echo "body\n";
        } finally {
            echo "inner finally start\n";
            yield 1;
            echo "inner finally end (not reached)\n";
        }
    } finally {
        echo "outer finally\n";
    }
}
$g = infinally(); $g->current(); unset($g);
echo "-- 4\n";

// finally that throws: surfaces at the destroying statement
function fthrow() {
    try {
        yield 1;
    } finally {
        echo "finally throws\n";
        throw new RuntimeException("from finally");
    }
}
$g = fthrow(); $g->current();
try {
    unset($g);
    echo "not reached\n";
} catch (RuntimeException $e) {
    echo "caught: ", $e->getMessage(), "\n";
}
echo "-- 6\n";

// finally that throws, caught by an outer try inside the generator
function fthrow2() {
    try {
        try {
            yield 1;
        } finally {
            echo "inner throws\n";
            throw new LogicException("inner");
        }
    } catch (LogicException $e) {
        echo "generator caught ", $e->getMessage(), "\n";
    } finally {
        echo "outer finally\n";
    }
    echo "after\n";
}
$g = fthrow2(); $g->current(); unset($g);
echo "-- 7\n";

// yield inside finally while force-closed: php's Error
function fyield() {
    try {
        yield 1;
    } finally {
        echo "finally yields\n";
        yield 2;
        echo "not reached\n";
    }
}
$g = fyield(); $g->current();
try {
    unset($g);
} catch (Error $e) {
    echo get_class($e), ": ", $e->getMessage(), "\n";
}
echo "-- 8\n";

// yield inside finally, error caught inside the finally
function fyield2() {
    try {
        yield 1;
    } finally {
        try {
            yield 2;
        } catch (Error $e) {
            echo "inner caught: ", $e->getMessage(), "\n";
        }
        echo "finally continues\n";
    }
}
$g = fyield2(); $g->current(); unset($g);
echo "-- 9\n";

// a finally that yields is fine when the generator runs normally
function fyield3() {
    try {
        yield 1;
    } finally {
        yield 2;
    }
}
foreach (fyield3() as $v) echo "v=$v\n";
echo "-- 10\n";

// return inside try, with finally, then destroyed after completion: no second run
function done() {
    try {
        yield 1;
        return 9;
    } finally {
        echo "done finally\n";
    }
}
$g = done();
foreach ($g as $v) { echo "v=$v\n"; }
echo $g->getReturn(), "\n";
unset($g);
echo "-- 11\n";

// generator holds objects with destructors: locals are freed after the finally
class D { function __construct(public $n) {} function __destruct() { echo "destruct {$this->n}\n"; } }
function holds() {
    $d = new D("local");
    try {
        yield 1;
    } finally {
        echo "holds finally\n";
    }
}
$g = holds(); $g->current(); unset($g);
echo "-- 12\n";

// send() and a value from finally state
function counter() {
    $n = 0;
    try {
        while (true) { $n += (yield $n); }
    } finally {
        echo "counter finally n=$n\n";
    }
}
$g = counter(); $g->current(); $g->send(5); $g->send(7); unset($g);
echo "-- 13\n";
--EXPECT--
in
inner finally
outer finally
-- 1
finally after catch
-- 2
finally from catch body
-- 3
body
inner finally start
outer finally
-- 4
finally throws
caught: from finally
-- 6
inner throws
generator caught inner
outer finally
after
-- 7
finally yields
Error: Cannot yield from finally in a force-closed generator
-- 8
inner caught: Cannot yield from finally in a force-closed generator
finally continues
-- 9
v=1
v=2
-- 10
v=1
done finally
9
-- 11
holds finally
destruct local
-- 12
counter finally n=12
-- 13

