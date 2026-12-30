--TEST--
Typed properties are enforced through references
--FILE--
<?php
class A { public int $i = 1; public ?string $s = null; public array $a = []; public static int $st = 0; public int|float $n = 1; public float $f = 1.0; }
function t($f) { try { $f(); } catch (\Error $e) { echo get_class($e), ": ", $e->getMessage(), "\n"; } }
$o = new A;
t(function() use ($o) { $r = &$o->i; $r = "abc"; }); var_dump($o->i);
t(function() use ($o) { $r = &$o->i; $r = "12"; var_dump($o->i); });
t(function() use ($o) { $r = &$o->f; $r = 5; var_dump($o->f); });
t(function() use ($o) { $r = &$o->i; $r .= "x"; }); var_dump($o->i);
t(function() use ($o) { $r = &$o->i; $r = PHP_INT_MAX; $r++; }); var_dump($o->i);
t(function() use ($o) { $o->i = 3; $r = &$o->i; $r += 1.5; }); var_dump($o->i);
t(function() use ($o) { $x = [&$o->i]; $x[0] = []; }); var_dump($o->i);
t(function() use ($o) { $x = [&$o->i]; foreach ($x as &$v) $v = null; }); var_dump($o->i);
t(function() use ($o) { $x = ["a" => new stdClass]; foreach ($x as $o->i) {} }); var_dump($o->i);
t(function() use ($o) { $r = &A::$st; $r = "zz"; }); var_dump(A::$st);
t(function() use ($o) { $r = &$o->s; sscanf("12", "%d", $r); }); var_dump($o->s);
t(function() use ($o) { $r = &$o->a; sort($r); $r[] = 1; var_dump($o->a); $r = 4; });
t(function() use ($o) { $r = &$o->i; preg_match('/a/', 'a', $r); }); var_dump($o->i);
t(function() use ($o) { $s = "q"; $o->i = &$s; }); var_dump($o->i);
t(function() use ($o) { $r = &$o->n; $o->f = &$r; }); 
t(function() use ($o) { $r = &$o->i; $o->s = &$r; });
function set(&$p) { $p = "nope"; }
t(function() use ($o) { set($o->i); }); var_dump($o->i);
t(function() use ($o) { [$o->i] = ["k"]; }); var_dump($o->i);
t(function() { $o = new A; $r = &$o->i; unset($o); $r = "free"; var_dump($r); });
t(function() { $o = new A; $r = &$o->i; unset($o->i); $r = "free"; var_dump($r); });
t(function() use ($o) { foreach ($o as &$v) { $v = "w"; } });
--EXPECTF--
TypeError: Cannot assign string to reference held by property A::$i of type int
int(1)
int(12)
float(5)
TypeError: Cannot assign string to reference held by property A::$i of type int
int(12)
TypeError: Cannot increment a reference held by property A::$i of type int past its maximal value
int(9223372036854775807)

Deprecated: Implicit conversion from float 4.5 to int loses precision in %s on line 10
int(4)
TypeError: Cannot assign array to reference held by property A::$i of type int
int(4)
TypeError: Cannot assign null to reference held by property A::$i of type int
int(4)
TypeError: Cannot assign stdClass to property A::$i of type int
int(4)
TypeError: Cannot assign string to reference held by property A::$st of type int
int(0)
string(2) "12"
array(1) {
  [0]=>
  int(1)
}
TypeError: Cannot assign int to reference held by property A::$a of type array
TypeError: Cannot assign array to reference held by property A::$i of type int
int(4)
TypeError: Cannot assign string to property A::$i of type int
int(4)
TypeError: Reference with value of type int held by property A::$n of type int|float is not compatible with property A::$f of type float
TypeError: Reference with value of type int held by property A::$i of type int is not compatible with property A::$s of type ?string
TypeError: Cannot assign string to reference held by property A::$i of type int
int(4)
TypeError: Cannot assign string to property A::$i of type int
int(4)
string(4) "free"
string(4) "free"
TypeError: Cannot assign string to reference held by property A::$i of type int
