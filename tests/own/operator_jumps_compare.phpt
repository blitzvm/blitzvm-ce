--TEST--
Comparisons as conditions
--FILE--
<?php
//
set_error_handler(function ($no, $text) { echo "[$text]"; return true; });
$a = 1; $n = NAN; $u = null; $s='a'; $m = [['a'=>1],['b'=>1]];
var_dump($a < $n, $a > $n, $a <= $n, $a >= $n, $a == $n, $n < 1, $n < 1.5);
echo ($a < $n ? 'bad' : 'ok'), ($a >= $n ? 'bad' : 'ok'), ($n < 1 ? 'bad' : 'ok'), ($n > 1.5 ? 'bad' : 'ok'), ($s < $n ? 'bad' : 'ok'), ($m[0] < $m[1] ? 'bad' : 'ok'), "\n";
if ($a < $n) echo "bad\n"; if (!($a < $n)) echo "ok\n"; while ($a < $n) { echo "bad\n"; break; } function f($a, $n) { if ($a < $n) echo "bad\n"; if ($a > $n) echo "bad\n"; if ($a < 5 && $n < 5) echo "bad"; if ($n <= 5.5 || $n > 3) echo "bad"; for ($i = 0; $i < $n; $i++) { echo "bad"; break; } $k = 0; do { if ($k++) { echo "bad"; break; } } while ($a <= $n); if ($a <= $n) echo "bad\n"; else echo "ok\n"; if ($m = [1] < [1, 2]) echo "ok"; if (['a' => 1] < ['b' => 1]) echo 'bad'; if (['a' => 1] > ['b' => 1]) echo 'bad'; if (new ArrayObject < new stdClass) echo 'bad'; return $n < 0 ? 'bad' : 'ok'; } echo f(1, NAN), f(1.5, NAN), f('a', NAN), f(null, NAN), f([], NAN);
echo "\n";
function f2($a, $n) {
for ($i = 0; $i < $n; $i++) { echo "A"; break; }
for ($i = 0; $i < $n; ++$i) { echo "B"; break; }
$k = 0; do { if ($k++) { echo "C"; break; } } while ($a <= $n);
while ($a < $n) { echo "D"; break; }
if ($n <= 5.5 || $n > 3) echo "E"; if ($a < 5 && $n < 5) echo "F";
if ($n <= 5.5) echo "G"; if ($n > 3) echo "H"; if ($n < 5) echo "I"; if (!($n < 5)) echo "j"; if (!($a >= $n)) echo 'k'; echo "\n"; }
f2(1, NAN); f2(1.5, NAN); f2('a', NAN); f2(null, NAN); f2([], NAN);
class T { function __construct(public $s) {} function __toString(): string { return $this->s; } }
$z = 'z'; $t = new T('b'); $b = 'b';
var_dump($z < $t, $z > $t, $z <= $t, $z >= $t, $t < $z, $t > $z, $b < $t, $b <= $t, $t >= $b, $t > $b, $z <=> $t, $t <=> $z);
echo $z < $t ? 'bad' : 'ok', $z > $t ? 'ok' : 'bad', $z <= $t ? 'bad' : 'ok', $z >= $t ? 'ok' : 'bad', $t < $z ? 'ok' : 'bad', $t > $z ? 'bad' : 'ok', $t <= $z ? 'ok' : 'bad', $t >= $z ? 'bad' : 'ok', $b < $t ? 'bad' : 'ok', $b <= $t ? 'ok' : 'bad', $b > $t ? 'bad' : 'ok', $b >= $t ? 'ok' : 'bad', "\n";
echo $t < 'z' ? 'ok' : 'bad', 'z' < $t ? 'bad' : 'ok', $t == 'b' ? 'ok' : 'bad', $t != 'b' ? 'bad' : 'ok', 'b' == $t ? 'ok' : 'bad', $t > 'z' ? 'bad' : 'ok', "\n";
$e = new Exception('x'); echo $e > 'A' ? 'ok' : 'bad', 'A' < $e ? 'ok' : 'bad', 'zz' < $e ? 'bad' : 'ok', "\n";
$o = new stdClass; if ($o > 5) echo "never\n"; elseif ($o < 1.5) echo "1.0 is less\n"; $l = [1]; $l[1] = &$l; $k = [1]; $k[1] = &$k; try { if ($l < $k) echo 'x'; } catch (Error $e) { echo $e->getMessage(), "\n"; }
$s = new T('m'); for ($i = 'k'; $i < $s; $i++) echo $i; while ($s > $i--) { echo 'w'; break; } try { if (new class { function __toString() { throw new Exception('in'); } } < 'a') echo 'x'; } catch (Exception $e) { echo $e->getMessage(), $e->getLine() > 1 ? 'ok' : '', "\n"; }
--EXPECTF--
bool(false)
bool(false)
bool(false)
bool(false)
bool(false)
bool(false)
bool(false)
okokokokokok
ok
ok
okokok
okokok
okokbad
badbad
okokbad
ok
okok
jk
jk
jk
CDjk
j
bool(false)
bool(true)
bool(false)
bool(true)
bool(true)
bool(false)
bool(false)
bool(true)
bool(true)
bool(false)
int(1)
int(-1)
okokokokokokokokokokokok
okokokokokok
okokok
[Object of class stdClass could not be converted to int][Object of class stdClass could not be converted to float]1.0 is less
Nesting level too deep - recursive dependency?
k[Increment on non-numeric string is deprecated, use str_increment() instead]l[Increment on non-numeric string is deprecated, use str_increment() instead][Decrement on non-numeric string has no effect and is deprecated]inok

