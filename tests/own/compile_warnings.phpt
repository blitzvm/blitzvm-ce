--TEST--
Compile-time checks: warnings
--FILE--
<?php
class A {
    private function __get($n) { return 1; }
}
function f($a = 1, $b) {
    switch ($a) {
        case 1:
            continue;
    }
}
echo "ran\n";
--EXPECTF--
Warning: The magic method A::__get() must have public visibility in %s on line 3

Deprecated: f(): Optional parameter $a declared before required parameter $b is implicitly treated as a required parameter in %s on line 5

Warning: "continue" targeting switch is equivalent to "break" in %s on line 8
ran
