--TEST--
Writing a property of an array
--FILE--
<?php
function t($f) { try { $f(); } catch (Error $e) { echo get_class($e), ": ", $e->getMessage(), "\n"; } }
t(function () { $a = []; $a->p = 1; });
t(function () { $a = [1]; $a->p .= "x"; });
t(function () { $a = [1]; $a->p++; });
t(function () { $a = [1]; --$a->p; });
t(function () { $a = [1]; $a->p[] = 1; });
t(function () { $a = [1]; $a->p["k"] = 1; });
t(function () { $a = [1]; $a->p->q = 1; });
t(function () { $a = [1]; $r = &$a->p; });
t(function () { $a = [1]; foreach ([1] as $a->p) {} });
t(function () { $a = [1]; [$a->p] = [2]; });
t(function () { $a = [1]; unset($a->p); echo "unset ok\n"; });
t(function () { $a = [1]; var_dump($a->p ?? "none", isset($a->p), $a->p); });
t(function () { $a = null; $a->p = 1; });
t(function () { $a = "str"; $a->p = 1; });
t(function () { $a = [1]; $a->{"q"} = print("rhs\n"); });
t(function () { $a = [[1]]; $a[0]->p = 1; });
--EXPECTF--
Error: Attempt to assign property "p" on array
Error: Attempt to assign property "p" on array
Error: Attempt to increment/decrement property "p" on array
Error: Attempt to increment/decrement property "p" on array
Error: Attempt to modify property "p" on array
Error: Attempt to modify property "p" on array
Error: Attempt to modify property "p" on array
Error: Attempt to modify property "p" on array
Error: Attempt to assign property "p" on array
Error: Attempt to assign property "p" on array
unset ok

Warning: Attempt to read property "p" on array in %s on line 14
string(4) "none"
bool(false)
NULL
Error: Attempt to assign property "p" on null
Error: Attempt to assign property "p" on string
rhs
Error: Attempt to assign property "q" on array
Error: Attempt to assign property "p" on array
