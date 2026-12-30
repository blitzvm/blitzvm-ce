--TEST--
Endless recursion through a generator or a magic method is a catchable Error
--INI--
memory_limit=-1
--FILE--
<?php
function g() { yield 1; deeper(); }
function deeper() { deeper(); }
try {
    foreach (g() as $v) {}
} catch (Error $e) {
    echo substr($e->getMessage(), 0, 31), "\n";
}
?>
--EXPECT--
Maximum call stack size of 8339
