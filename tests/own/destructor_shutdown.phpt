--TEST--
Destructors at the end of a script go from the newest variable
--FILE--
<?php
class D { function __construct(public string $n) { echo "+$this->n "; } function __destruct() { echo "-$this->n "; } }
$a = new D("a"); $b = new D("b"); $c = new D("c"); echo "end\n";
--EXPECTF--
+a +b +c end
-c -b -a 
