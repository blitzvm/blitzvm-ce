--TEST--
Compile-time checks: #[\Override] without a parent method
--FILE--
<?php
interface I { function a(); }
class C implements I {
    public function a() {}
    #[\Override]
    public function b() {}
}
echo "not reached\n";
--EXPECTF--
Fatal error: C::b() has #[\Override] attribute, but no matching parent method exists in %s on line 6
