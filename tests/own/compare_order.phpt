--TEST--
Order of objects, enums, closures and NaN
--FILE--
<?php
class R { function __construct(public $v, public $w = 0) {} }
var_dump(new R(1) < new R(2), new R(2) < new R(1), new R(1) <=> new R(2), new R(2) <=> new R(1), new R(1) == new R(1));
var_dump(new R(1) <= new R(1), new R(1, 5) < new R(1, 6), new R(2, 0) > new R(1, 9), new R(2) >= new R(2));
$a = [new R(3), new R(1), new R(2)];
sort($a);
echo json_encode($a), "\n";
rsort($a);
echo json_encode($a), "\n";
usort($a, fn($x, $y) => $x <=> $y);
echo json_encode($a), "\n";
echo json_encode(max(new R(1), new R(5), new R(3))), json_encode(min(new R(4), new R(2))), "\n";
echo json_encode(max([new R(1), new R(7)])), "\n";
class S { function __construct(public int $a, public int $b) {} }
class T { public int $a; public int $b; }
$t1 = new T; $t2 = new T; $t2->a = 1;
var_dump($t1 <=> $t2, $t2 <=> $t1, $t1 == new T);
var_dump(new R(1) <=> new S(1, 1), new R(1) < new S(2, 2), new R(1) > new S(0, 0));
$p = new stdClass; $p->a = 1; $q = new stdClass; $q->a = 2; $q->b = 1;
var_dump($p <=> $q, $q <=> $p, $p < $q);
$p2 = new stdClass; $p2->b = 1;
var_dump($p <=> $p2, $p == $p2);
enum E { case A; case B; }
var_dump(E::A < E::B, E::A > E::B, E::A <=> E::B, E::A == E::A, E::A == E::B);
var_dump([1, 2] < [1, 3], [1, 2] <=> [1, 2, 3], ['a' => 1] <=> ['b' => 1], ['a' => 1] < ['b' => 1], ['a' => 1] > ['b' => 1]);
var_dump([new R(1)] < [new R(2)], [new R(2)] <=> [new R(1)]);
var_dump(NAN <=> 1, 1 <=> NAN, NAN < 1, NAN > 1, NAN >= NAN, NAN <= NAN);
var_dump(new R(1) <=> null, null <=> new R(1), new R(1) > [1], new R(1) == true, [] < new R(1));
var_dump(max(1, NAN), max(NAN, 1), min(1, NAN), min(NAN, 1), max('a', 'b', 'c'), min(1, 1.0, 1));
$f = fn() => 1; $g = fn() => 1;
var_dump($f == $f, $f == $g, $f < $g, $f <=> $g);
var_dump(strlen(...) == strlen(...));
$cycle = new stdClass; $cycle->self = $cycle; $c2 = new stdClass; $c2->self = $c2;
try { var_dump($cycle == $c2); } catch (Error $e) { echo $e->getMessage(), "\n"; }
var_dump(in_array(new R(1), [new R(2), new R(1)]), array_search(new R(2), [new R(1), new R(2)]));
switch (new R(1)) { case new R(2): echo "two\n"; break; case new R(1): echo "one\n"; break; }
--EXPECT--
bool(true)
bool(false)
int(-1)
int(1)
bool(true)
bool(true)
bool(true)
bool(true)
bool(true)
[{"v":1,"w":0},{"v":2,"w":0},{"v":3,"w":0}]
[{"v":3,"w":0},{"v":2,"w":0},{"v":1,"w":0}]
[{"v":1,"w":0},{"v":2,"w":0},{"v":3,"w":0}]
{"v":5,"w":0}{"v":2,"w":0}
{"v":7,"w":0}
int(1)
int(1)
bool(true)
int(1)
bool(false)
bool(false)
int(-1)
int(1)
bool(true)
int(1)
bool(false)
bool(false)
bool(false)
int(1)
bool(true)
bool(false)
bool(true)
int(-1)
int(1)
bool(false)
bool(false)
bool(true)
int(1)
int(1)
int(1)
bool(false)
bool(false)
bool(false)
bool(false)
int(1)
int(-1)
bool(true)
bool(true)
bool(true)
float(NAN)
int(1)
float(NAN)
int(1)
string(1) "c"
int(1)
bool(true)
bool(false)
bool(false)
int(1)
bool(true)
Nesting level too deep - recursive dependency?
bool(true)
int(1)
one

