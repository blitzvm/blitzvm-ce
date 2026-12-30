--TEST--
Compile-time checks: jumps
--FILE--
<?php
function f() {
    while (true) {
        break 2;
    }
}
--EXPECTF--
Fatal error: Cannot 'break' 2 levels in %s on line 4
