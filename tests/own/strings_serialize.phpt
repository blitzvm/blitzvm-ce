--TEST--
serialize and unserialize round trips and bad data
--FILE--
<?php
class A { public $a = 1; protected $b = 2; private $c = [1.5, true, null, "x"]; }
$o = new A;
$s = serialize($o);
echo strlen($s), "\n";
var_dump(unserialize($s) == $o);
$x = 1;
$shared = [&$x, &$x, new stdClass];
$shared[] = $shared[2];
echo $s = serialize($shared), "\n";
$u = unserialize($s);
$u[0] = 5;
echo $u[1], "\n";
enum E { case X; case Y; }
echo $s = serialize([E::X, E::X]), "\n";
var_dump(unserialize($s));
class S { public $a = 1; public $b = 2; function __sleep() { return ['a', 'zz']; } function __wakeup() { echo "wakeup\n"; } }
echo $s = @serialize(new S), "\n";
unserialize($s);
class M { function __construct(public $v = null) {} function __serialize() { return ['v' => $this->v]; } function __unserialize($d) { echo "unserialize\n"; $this->v = $d['v']; } }
var_dump(unserialize(serialize(new M(3)))->v);
echo serialize(unserialize('O:3:"Foo":1:{s:1:"a";i:1;}')), "\n";
foreach (['', 'i:1', 'i:1;x', 'a:1:{i:0;i:1;', 'a:1:{d:1;i:1;}', 'a:+0:{}', 'a:2:{i:0;i:1;i:0;R:2;}', 'E:3:"E:Z";'] as $bad) {
    echo "$bad => ";
    var_dump(unserialize($bad));
}
var_dump(unserialize('a:1:{i:0;a:0:{}}', ['max_depth' => 1]));
try { unserialize('N;', ['max_depth' => -1]); } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
--EXPECTF--
92
bool(true)
a:4:{i:0;i:1;i:1;R:2;i:2;O:8:"stdClass":0:{}i:3;r:3;}
5
a:2:{i:0;E:3:"E:X";i:1;r:2;}
array(2) {
  [0]=>
  enum(E::X)
  [1]=>
  enum(E::X)
}
O:1:"S":1:{s:1:"a";i:1;}
wakeup
unserialize
int(3)
O:3:"Foo":1:{s:1:"a";i:1;}
 => 
Warning: unserialize(): Error at offset 0 of 0 bytes in %s on line 25
bool(false)
i:1 => 
Warning: unserialize(): Error at offset 0 of 3 bytes in %s on line 25
bool(false)
i:1;x => 
Warning: unserialize(): Extra data starting at offset 4 of 5 bytes in %s on line 25
int(1)
a:1:{i:0;i:1; => 
Warning: unserialize(): Error at offset 13 of 13 bytes in %s on line 25
bool(false)
a:1:{d:1;i:1;} => 
Warning: unserialize(): Error at offset 9 of 14 bytes in %s on line 25
bool(false)
a:+0:{} => 
Warning: unserialize(): Error at offset 0 of 7 bytes in %s on line 25
bool(false)
a:2:{i:0;i:1;i:0;R:2;} => 
Warning: unserialize(): Error at offset 21 of 22 bytes in %s on line 25
bool(false)
E:3:"E:Z"; => 
Warning: unserialize(): Undefined constant E::Z in %s on line 25

Warning: unserialize(): Error at offset 10 of 10 bytes in %s on line 25
bool(false)
array(1) {
  [0]=>
  array(0) {
  }
}
unserialize(): Option "max_depth" must be greater than or equal to 0