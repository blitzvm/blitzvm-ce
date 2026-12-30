--TEST--
Compile-time checks: magic
--FILE--
<?php
class A {
    public function __set($name) {}
}
--EXPECTF--
Fatal error: Method A::__set() must take exactly 2 arguments in %s on line 3
