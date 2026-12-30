--TEST--
strtr() converts the replacement of a single pair whether or not it is found
--FILE--
<?php
try {
    strtr('x', [new stdClass]);
} catch (Error $e) {
    echo $e->getMessage(), "\n";
}
--EXPECT--
Object of class stdClass could not be converted to string
