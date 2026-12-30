--TEST--
A throwable that declares its message and code public is reported with them
--FILE--
<?php
class Shown extends Exception {
    public $message = "default";
}
echo strtok((string) new Shown(), "\n"), "\n";
echo strtok((string) new Shown("given"), "\n"), "\n";
throw new Shown("uncaught");
?>
--EXPECTF--
Shown: default in %s:%d
Shown: given in %s:%d

Fatal error: Uncaught Shown: uncaught in %s:%d
Stack trace:
#0 {main}
  thrown in %s on line %d
