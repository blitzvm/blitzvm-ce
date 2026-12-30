--TEST--
Operands and their side effects
--FILE--
<?php
set_error_handler(function ($n, $s) { echo "{", $s, "}"; return true; });
class AA implements ArrayAccess { public $s = ['k' => '3 z']; function offsetExists($o): bool { echo "E"; return isset($this->s[$o]); } function offsetGet($o): mixed { echo "G"; return $this->s[$o]; } function offsetSet($o, $v): void { echo "S"; $this->s[$o] = $v; } function offsetUnset($o): void {} }
class H { public $h { get { echo "hg "; return '5 h'; } set { echo "hs:$value "; } } public int $i = 5; public $u; static $st = '8 s'; public ?H $n = null; } $h = new H; $h->h += 2; echo $h->h + 1, ' '; $h->h++; echo "\n"; H::$st += 1; echo H::$st; H::$st = '2 s'; H::$st *= 3; echo H::$st, ' '; $h->u = '1 u'; $h->u -= 5; echo $h->u, ' '; $h->i += '3'; var_dump($h->i); try { $h->i += '3 x'; } catch (Throwable $e) { echo 'T'; } var_dump($h->i);
function side($v) { echo "<$v>"; return $v; } $arr = ['x' => '6 x']; $arr[side('x')] += side('2 b'); echo json_encode($arr); echo side('3 a') + side('4 b') . "\n"; $i = 0; $l = ['1 a', '2 b', '3 c']; $l[$i++] += 1; $l[$i++] .= $i; $l[$i] <<= 1; echo json_encode([$l, $i]), "\n";
$g = '7 g'; function gg() { global $g; $g += 1; static $s = '1 s'; $s += 1; $c = function () use (&$s) { $s = "$s z"; $s -= 1; return $s; }; return [$g, $s, $c()]; } echo json_encode(gg()), "\n"; $GLOBALS['g2'] = '1 k'; $GLOBALS['g2'] += 4; echo $g2, "\n"; $big = ['a' => ['b' => '5 deep']]; $ref = &$big['a']['b']; $big['a']['b'] += 1; echo $ref, ' '; $copy = $big; $copy['a']['b'] = 'q'; echo json_encode($big), "\n";
foreach (['+', '-', '*', '/', '%', '**', '<<', '>>', '|', '&', '^'] as $op) { $x = '9 x'; try { eval("\$r = \$x $op 2; \$x $op= 2;"); echo $op, $r, ',', $x, ' '; } catch (Throwable $e) { echo $op, $e->getMessage(), ' '; } } echo "\n"; try { echo 1 % '0 a'; } catch (Throwable $e) { echo get_class($e), $e->getMessage(); } try { echo 5 / null; } catch (Throwable $e) { echo $e->getMessage(); } try { echo 1 << '-1 a'; } catch (Throwable $e) { echo $e->getMessage(), "\n"; }
function rec($n) { set_error_handler(function ($a, $b) use ($n) { echo "[$n]"; $q = '1 nested' + 1; return true; }); $r = "$n v" + 1; restore_error_handler(); return $r; } echo @rec(1), @rec(2), "\n"; array_map(fn($v) => print($v + 1), ['1 m', '2 n']); usort($l, fn($p, $q) => "$p x" - "$q y"); echo json_encode($l), "\n"; echo str_repeat('ab', 2) | 'xy', bin2hex('a' ^ 'b1'), "\n";
$m = new class { public $p = '3 p'; function t() { $this->p += 1; $o = $this; $o->p .= ' w'; return $o->p-- . $this->p . ++$this->p; } }; echo $m->t(), "\n"; switch ('1 x' + 1) { case 2: echo 'two'; } echo [1, 2, 3]['1'] + '1 q', "\n";
--EXPECT--
hg {A non-numeric value encountered}hs:7 hg {A non-numeric value encountered}6 hg {Increment on non-numeric string is deprecated, use str_increment() instead}hs:5 i 
{A non-numeric value encountered}9{A non-numeric value encountered}6 {A non-numeric value encountered}-4 int(8)
{A non-numeric value encountered}int(11)
<x><2 b>{A non-numeric value encountered}{A non-numeric value encountered}{"x":8}<3 a><4 b>{A non-numeric value encountered}{A non-numeric value encountered}7
{A non-numeric value encountered}{A non-numeric value encountered}[[2,"2 b2",6],2]
{A non-numeric value encountered}{A non-numeric value encountered}{A non-numeric value encountered}[8,2,1]
{A non-numeric value encountered}5
{A non-numeric value encountered}6 {"a":{"b":"q"}}
{A non-numeric value encountered}{A non-numeric value encountered}+11,11 {A non-numeric value encountered}{A non-numeric value encountered}-7,7 {A non-numeric value encountered}{A non-numeric value encountered}*18,18 {A non-numeric value encountered}{A non-numeric value encountered}/4.5,4.5 {A non-numeric value encountered}{A non-numeric value encountered}%1,1 {A non-numeric value encountered}{A non-numeric value encountered}**81,81 {A non-numeric value encountered}{A non-numeric value encountered}<<36,36 {A non-numeric value encountered}{A non-numeric value encountered}>>2,2 {A non-numeric value encountered}{A non-numeric value encountered}|11,11 {A non-numeric value encountered}{A non-numeric value encountered}&0,0 {A non-numeric value encountered}{A non-numeric value encountered}^11,11 
{A non-numeric value encountered}DivisionByZeroErrorModulo by zeroDivision by zero{A non-numeric value encountered}Bit shift by negative number
[1]2[2]3
{A non-numeric value encountered}2{A non-numeric value encountered}3{A non-numeric value encountered}{A non-numeric value encountered}{A non-numeric value encountered}{A non-numeric value encountered}[2,"2 b2",6]
y{ab03
{A non-numeric value encountered}{Decrement on non-numeric string has no effect and is deprecated}{Increment on non-numeric string is deprecated, use str_increment() instead}4 w4 w4 x
{A non-numeric value encountered}two{A non-numeric value encountered}3

