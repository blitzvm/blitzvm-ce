--TEST--
An uncaught exception
--FILE--
<?php
function fail() { throw new RuntimeException("broken"); }
fail();
--EXPECTF--
Fatal error: Uncaught RuntimeException: broken in %s:2
Stack trace:
#0 %s(3): fail()
#1 {main}
  thrown in %s on line 2
