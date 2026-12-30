--TEST--
var_export of cycles, enums and resources
--FILE--
<?php
// var_export: circular references give NULL and a warning, in arrays, objects and through references; nesting deeper than the stack an Error.
enum Suit: string { case H = 'h'; }
class P { public $a = 1; protected $b = [1]; private $c; public ?P $next = null; public Suit $s = Suit::H; }
$obj = new stdClass; $obj->p =& $obj; var_dump(var_export($obj, true));
$a = [1]; $a[] = &$a; var_export($a); echo "\n";
$o = new stdClass; $o->x = [$o, 'k' => new P]; $o->{"q'\\"} = STDIN; var_export($o); echo "\n";
$s = new stdClass; var_export([$s, $s, [], [[]], Suit::H, fn() => 1]); echo "\n";
$v = [1, 2]; $x = ['r' => &$v, 's' => &$s]; var_export($x); echo "\n"; var_export(Suit::H); var_export(new P); echo "\n";
var_export([PHP_INT_MIN, 1.0, -0.0, NAN, "a\0b'\\", null, true, 'k"' => 1e100]); echo "\n";
class D { public $self; public function __debugInfo() { return [var_export($this, true)]; } } $d = new D; $d->self = $d; var_dump($d);
set_error_handler(function ($n, $m) { echo "[$n] $m\n"; return true; });
for ($i = 0; $i < 2; $i++) { echo strlen(var_export($obj, true)), "\n"; var_export($a); echo "\n"; }
set_error_handler(function ($n, $m) { throw new ErrorException($m); });
try { var_export($obj, true); } catch (ErrorException $e) { echo 'thrown: ', $e->getMessage(), "\n"; }
restore_error_handler(); restore_error_handler();
--EXPECTF--

Warning: var_export does not handle circular references in %s on line 5
string(33) "(object) array(
   'p' => NULL,
)"

Warning: var_export does not handle circular references in %s on line 6
array (
  0 => 1,
  1 => NULL,
)

Warning: var_export does not handle circular references in %s on line 7
(object) array(
   'x' => 
  array (
    0 => NULL,
    'k' => 
    \P::__set_state(array(
       'a' => 1,
       'b' => 
      array (
        0 => 1,
      ),
       'c' => NULL,
       'next' => NULL,
       's' => 
      \Suit::H,
    )),
  ),
   'q\'\\' => NULL,
)
array (
  0 => 
  (object) array(
  ),
  1 => 
  (object) array(
  ),
  2 => 
  array (
  ),
  3 => 
  array (
    0 => 
    array (
    ),
  ),
  4 => 
  \Suit::H,
  5 => 
  \Closure::__set_state(array(
  )),
)
array (
  'r' => 
  array (
    0 => 1,
    1 => 2,
  ),
  's' => 
  (object) array(
  ),
)
\Suit::H\P::__set_state(array(
   'a' => 1,
   'b' => 
  array (
    0 => 1,
  ),
   'c' => NULL,
   'next' => NULL,
   's' => 
  \Suit::H,
))
array (
  0 => -9223372036854775807-1,
  1 => 1.0,
  2 => -0.0,
  3 => NAN,
  4 => 'a' . "\0" . 'b\'\\',
  5 => NULL,
  6 => true,
  'k"' => 1.0E+100,
)

Warning: var_export does not handle circular references in %s on line 11
object(D)#6 (1) {
  [0]=>
  string(44) "\D::__set_state(array(
   'self' => NULL,
))"
}
[2] var_export does not handle circular references
33
[2] var_export does not handle circular references
array (
  0 => 1,
  1 => NULL,
)
[2] var_export does not handle circular references
33
[2] var_export does not handle circular references
array (
  0 => 1,
  1 => NULL,
)
thrown: var_export does not handle circular references

