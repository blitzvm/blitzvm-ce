--TEST--
count() of an element whose constructor did not run throws with no frame for count()
--EXTENSIONS--
simplexml
--FILE--
<?php
class A extends SimpleXMLElement {}
class B extends SimpleXMLElement { function count(): int { echo "mine\n"; return 7; } }
$o = (new ReflectionClass('A'))->newInstanceWithoutConstructor();
try { count($o); } catch (Error $e) { echo $e->getMessage(), "\n", $e->getTraceAsString(), "\n"; }
var_dump(count(new B('<a/>')), count(new A('<a><b/><b/></a>')));
?>
--EXPECT--
SimpleXMLElement is not properly initialized
#0 {main}
mine
int(7)
int(2)
