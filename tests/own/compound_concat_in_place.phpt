--TEST--
.= on an element or a property, stored plainly or not
--FILE--
<?php
class P { public $plain = 'a'; public string $typed = 'b'; public private(set) string $priv = 'c';
    public readonly string $ro; public string $hooked = 'd' { set { echo "set $value\n"; $this->hooked = $value; } }
    public function __construct() { $this->ro = 'r'; } }
class M { private $data = ['x' => 'm']; public function __get($n) { return $this->data[$n]; }
    public function __set($n, $v) { echo "__set $n $v\n"; $this->data[$n] = $v; } }
$o = new P;
$o->plain .= '1';
$o->typed .= 2;
$o->hooked .= '3';
$o->dyn = 'e';
$o->dyn .= '4';
foreach (['priv', 'ro'] as $name) {
    try { $o->$name .= 'z'; } catch (Error $e) { echo $e->getMessage(), "\n"; }
}
var_dump($o);
$m = new M;
$m->x .= '5';
$a = ['k' => ['l' => 'f']];
$copy = $a;
$a['k']['l'] .= '6';
$s = 'g';
$b = [&$s];
$b[0] .= '7';
$b[0] .= $b[0];
echo $a['k']['l'], $copy['k']['l'], " $s\n";
$ao = new ArrayObject(['x' => 'h']);
$ao['x'] .= '8';
echo $ao['x'], "\n";
?>
--EXPECTF--
set d3

Deprecated: Creation of dynamic property P::$dyn is deprecated in %s on line %d
Cannot modify private(set) property P::$priv from global scope
Cannot modify readonly property P::$ro
object(P)#1 (6) {
  ["plain"]=>
  string(2) "a1"
  ["typed"]=>
  string(2) "b2"
  ["priv"]=>
  string(1) "c"
  ["ro"]=>
  string(1) "r"
  ["hooked"]=>
  string(2) "d3"
  ["dyn"]=>
  string(2) "e4"
}
__set x m5
f6f g7g7
h8
