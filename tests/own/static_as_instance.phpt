--TEST--
A static property read through -> is remarked on, and so are static members used on a trait
--FILE--
<?php
class A { public static $p = 1; }
$a = new A;
$a->p = 5;
echo $a->p, A::$p, "\n";
function &gen() { yield strlen("x"); }
foreach (gen() as &$v) var_dump($v);
trait T { static $s = 2; static function u() { echo "u\n"; } }
T::u();
echo T::$s, "\n";
class S implements Serializable { function serialize() {} function unserialize($d) {} }
?>
--EXPECTF--
Notice: Accessing static property A::$p as non static in %s on line %d

Deprecated: Creation of dynamic property A::$p is deprecated in %s on line %d

Notice: Accessing static property A::$p as non static in %s on line %d
51

Notice: Only variable references should be yielded by reference in %s on line %d
int(1)

Deprecated: Calling static trait method T::u is deprecated, it should only be called on a class using the trait in %s on line %d
u

Deprecated: Accessing static trait property T::$s is deprecated, it should only be accessed on a class using the trait in %s on line %d
2

Deprecated: S implements the Serializable interface, which is deprecated. Implement __serialize() and __unserialize() instead (or in addition, if support for old PHP versions is necessary) in %s on line %d
