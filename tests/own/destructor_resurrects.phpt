--TEST--
A destructor that keeps its object
--FILE--
<?php
class D { function __construct(public string $n) { echo "+$this->n "; } function __destruct() { echo "-$this->n "; } }
class Z { static $keep; function __destruct() { echo "Z "; Z::$keep = $this; } } $z = new Z; unset($z); echo "| "; Z::$keep = null; echo "|\n";
--EXPECTF--
Z | |

