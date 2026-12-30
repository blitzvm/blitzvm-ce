--TEST--
A destructor that throws at shutdown
--FILE--
<?php
class D { function __construct(public string $n) { echo "+$this->n "; } function __destruct() { echo "-$this->n "; } }
class E { function __destruct() { throw new Exception("shutdown"); } } $a = new E; $b = new D("b"); echo "end\n";
--EXPECTF--
+b end
-b 
Fatal error: Uncaught Exception: shutdown in %s:3
Stack trace:
#0 [internal function]: E->__destruct()
#1 {main}
  thrown in %s on line 3

