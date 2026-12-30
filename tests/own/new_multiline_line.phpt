--TEST--
The line of new over several lines
--FILE--
<?php
//
class E extends Exception { function __construct() { parent::__construct("e"); } }
class F { function __construct(public int $a = 0) { echo "ctor line ", (new Exception)->getLine(), "\n"; } }
function mk() {
    return new
        E(
        );
}
try { mk(); } catch (Exception $e) { echo $e->getLine(), "\n"; }
$x = [
    new
    Exception("a"),
    new Exception(
        "b"
    ),
    new
      \Exception
      ("c"),
];
foreach ($x as $e) echo $e->getLine(), "\n";
$y =
    new
    F(
       1
    );
try {
    throw
      new
      Exception("t");
} catch (Exception $e) { echo $e->getLine(), "\n"; }
$cls = 'Exception';
$z = new
   $cls("dyn");
echo $z->getLine(), "\n";
try {
    $s = new
       NoSuchClass();
} catch (Error $e) { echo $e->getMessage(), ' ', $e->getLine(), "\n"; }
class Ctor { function __construct() { throw new LogicException("in ctor"); } }
try {
    $c = new
        Ctor(
        );
} catch (LogicException $e) { echo $e->getLine(), "\n"; }
--EXPECT--
13
14
18
ctor line 4
30
34
Class "NoSuchClass" not found 38
40

