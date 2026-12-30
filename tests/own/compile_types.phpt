--TEST--
Compile-time checks: types
--FILE--
<?php
function f(): int|string|INT {}
--EXPECTF--
Fatal error: Duplicate type int is redundant in %s on line 2
