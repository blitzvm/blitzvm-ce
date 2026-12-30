--TEST--
What a destructor throws when foreach is left is caught around the loop
--FILE--
<?php
class D { function __construct(public $n) {} function __destruct() { echo "destruct {$this->n}\n"; throw new Exception("from {$this->n}"); } }
function gen($n) { $d = new D($n); yield 1; yield 2; }
class It implements IteratorAggregate { function __construct(public $n) {} function getIterator(): Iterator { return gen($this->n); } }
function brk() {
    try {
        foreach (gen("break") as $v) { break; }
        echo "after loop\n";
    } catch (Exception $e) { echo "caught ", $e->getMessage(), "\n"; }
    echo "end\n";
}
function cont() {
    try {
        foreach ([1, 2] as $o) {
            foreach (gen("continue$o") as $v) { continue 2; }
        }
        echo "after loop\n";
    } catch (Exception $e) { echo "caught ", $e->getMessage(), "\n"; }
    echo "end\n";
}
function ret() {
    try {
        foreach (gen("return") as $v) { return "value"; }
    } catch (Exception $e) { echo "caught ", $e->getMessage(), "\n"; }
    finally { echo "finally\n"; }
    return "fallthrough";
}
function agg() {
    try {
        foreach (new It("aggregate") as $v) { break; }
        echo "after loop\n";
    } catch (Exception $e) { echo "caught ", $e->getMessage(), "\n"; }
}
function obj() {
    try {
        foreach (new D("object") as $v) { }
        echo "after loop\n";
    } catch (Exception $e) { echo "caught ", $e->getMessage(), "\n"; }
}
function objbrk() {
    try {
        foreach (new class("props") extends D { public $p = 1; } as $v) { break; }
        echo "after loop\n";
    } catch (Exception $e) { echo "caught ", $e->getMessage(), "\n"; }
}
brk(); cont(); var_dump(ret()); agg(); obj(); objbrk();
--EXPECT--
destruct break
caught from break
end
destruct continue1
caught from continue1
end
destruct return
caught from return
finally
string(11) "fallthrough"
destruct aggregate
caught from aggregate
destruct object
caught from object
destruct props
caught from props
