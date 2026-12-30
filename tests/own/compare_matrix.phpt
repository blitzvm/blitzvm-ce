--TEST--
Comparisons of every kind of value
--FILE--
<?php
set_error_handler(function($n, $m) { echo "[E$n $m]"; return true; });
class P { public $a = 1; }
class Q { public $a = 2; }
class Str { function __toString() { return "abc"; } }
$f = fn() => 1;
enum En { case A; }
$vals = [
  'null' => null, 'false' => false, 'true' => true, 'zero' => 0, 'one' => 1, 'neg' => -1,
  'f0' => 0.0, 'f1' => 1.5, 'nan' => NAN, 'inf' => INF,
  'es' => '', 's0' => '0', 's1' => '1', 'sabc' => 'abc', 'sabd' => 'abd', 'sn' => '1e1', 'sp' => ' 5',
  'ea' => [], 'a1' => [1], 'a2' => [1, 2], 'ak' => ['a' => 1], 'ak2' => ['b' => 1],
  'op' => new P, 'oq' => new Q, 'ostr' => new Str, 'cl' => $f, 'en' => En::A,
];
foreach ($vals as $k1 => $v1) {
  foreach ($vals as $k2 => $v2) {
    echo "$k1 $k2: ";
    echo (int)($v1 < $v2), (int)($v1 <= $v2), (int)($v1 > $v2), (int)($v1 >= $v2), (int)($v1 == $v2), ' ', $v1 <=> $v2, "\n";
  }
}
--EXPECT--
null null: 01011 0
null false: 01011 0
null true: 11000 -1
null zero: 01011 0
null one: 11000 -1
null neg: 11000 -1
null f0: 01011 0
null f1: 11000 -1
null nan: 11000 -1
null inf: 11000 -1
null es: 01011 0
null s0: 11000 -1
null s1: 11000 -1
null sabc: 11000 -1
null sabd: 11000 -1
null sn: 11000 -1
null sp: 11000 -1
null ea: 01011 0
null a1: 11000 -1
null a2: 11000 -1
null ak: 11000 -1
null ak2: 11000 -1
null op: 11000 -1
null oq: 11000 -1
null ostr: 11000 -1
null cl: 11000 -1
null en: 11000 -1
false null: 01011 0
false false: 01011 0
false true: 11000 -1
false zero: 01011 0
false one: 11000 -1
false neg: 11000 -1
false f0: 01011 0
false f1: 11000 -1
false nan: 11000 -1
false inf: 11000 -1
false es: 01011 0
false s0: 01011 0
false s1: 11000 -1
false sabc: 11000 -1
false sabd: 11000 -1
false sn: 11000 -1
false sp: 11000 -1
false ea: 01011 0
false a1: 11000 -1
false a2: 11000 -1
false ak: 11000 -1
false ak2: 11000 -1
false op: 11000 -1
false oq: 11000 -1
false ostr: 11000 -1
false cl: 11000 -1
false en: 11000 -1
true null: 00110 1
true false: 00110 1
true true: 01011 0
true zero: 00110 1
true one: 01011 0
true neg: 01011 0
true f0: 00110 1
true f1: 01011 0
true nan: 01011 0
true inf: 01011 0
true es: 00110 1
true s0: 00110 1
true s1: 01011 0
true sabc: 01011 0
true sabd: 01011 0
true sn: 01011 0
true sp: 01011 0
true ea: 00110 1
true a1: 01011 0
true a2: 01011 0
true ak: 01011 0
true ak2: 01011 0
true op: 01011 0
true oq: 01011 0
true ostr: 01011 0
true cl: 01011 0
true en: 01011 0
zero null: 01011 0
zero false: 01011 0
zero true: 11000 -1
zero zero: 01011 0
zero one: 11000 -1
zero neg: 00110 1
zero f0: 01011 0
zero f1: 11000 -1
zero nan: 00000 1
zero inf: 11000 -1
zero es: 00110 1
zero s0: 01011 0
zero s1: 11000 -1
zero sabc: 11000 -1
zero sabd: 11000 -1
zero sn: 11000 -1
zero sp: 11000 -1
zero ea: 11000 -1
zero a1: 11000 -1
zero a2: 11000 -1
zero ak: 11000 -1
zero ak2: 11000 -1
zero op: [E8 Object of class P could not be converted to int]1[E8 Object of class P could not be converted to int]1[E8 Object of class P could not be converted to int]0[E8 Object of class P could not be converted to int]0[E8 Object of class P could not be converted to int]0 [E8 Object of class P could not be converted to int]-1
zero oq: [E8 Object of class Q could not be converted to int]1[E8 Object of class Q could not be converted to int]1[E8 Object of class Q could not be converted to int]0[E8 Object of class Q could not be converted to int]0[E8 Object of class Q could not be converted to int]0 [E8 Object of class Q could not be converted to int]-1
zero ostr: [E8 Object of class Str could not be converted to int]1[E8 Object of class Str could not be converted to int]1[E8 Object of class Str could not be converted to int]0[E8 Object of class Str could not be converted to int]0[E8 Object of class Str could not be converted to int]0 [E8 Object of class Str could not be converted to int]-1
zero cl: [E8 Object of class Closure could not be converted to int]1[E8 Object of class Closure could not be converted to int]1[E8 Object of class Closure could not be converted to int]0[E8 Object of class Closure could not be converted to int]0[E8 Object of class Closure could not be converted to int]0 [E8 Object of class Closure could not be converted to int]-1
zero en: 00000 1
one null: 00110 1
one false: 00110 1
one true: 01011 0
one zero: 00110 1
one one: 01011 0
one neg: 00110 1
one f0: 00110 1
one f1: 11000 -1
one nan: 00000 1
one inf: 11000 -1
one es: 00110 1
one s0: 00110 1
one s1: 01011 0
one sabc: 11000 -1
one sabd: 11000 -1
one sn: 11000 -1
one sp: 11000 -1
one ea: 11000 -1
one a1: 11000 -1
one a2: 11000 -1
one ak: 11000 -1
one ak2: 11000 -1
one op: [E8 Object of class P could not be converted to int]0[E8 Object of class P could not be converted to int]1[E8 Object of class P could not be converted to int]0[E8 Object of class P could not be converted to int]1[E8 Object of class P could not be converted to int]1 [E8 Object of class P could not be converted to int]0
one oq: [E8 Object of class Q could not be converted to int]0[E8 Object of class Q could not be converted to int]1[E8 Object of class Q could not be converted to int]0[E8 Object of class Q could not be converted to int]1[E8 Object of class Q could not be converted to int]1 [E8 Object of class Q could not be converted to int]0
one ostr: [E8 Object of class Str could not be converted to int]0[E8 Object of class Str could not be converted to int]1[E8 Object of class Str could not be converted to int]0[E8 Object of class Str could not be converted to int]1[E8 Object of class Str could not be converted to int]1 [E8 Object of class Str could not be converted to int]0
one cl: [E8 Object of class Closure could not be converted to int]0[E8 Object of class Closure could not be converted to int]1[E8 Object of class Closure could not be converted to int]0[E8 Object of class Closure could not be converted to int]1[E8 Object of class Closure could not be converted to int]1 [E8 Object of class Closure could not be converted to int]0
one en: 00000 1
neg null: 00110 1
neg false: 00110 1
neg true: 01011 0
neg zero: 11000 -1
neg one: 11000 -1
neg neg: 01011 0
neg f0: 11000 -1
neg f1: 11000 -1
neg nan: 00000 1
neg inf: 11000 -1
neg es: 00110 1
neg s0: 11000 -1
neg s1: 11000 -1
neg sabc: 11000 -1
neg sabd: 11000 -1
neg sn: 11000 -1
neg sp: 11000 -1
neg ea: 11000 -1
neg a1: 11000 -1
neg a2: 11000 -1
neg ak: 11000 -1
neg ak2: 11000 -1
neg op: [E8 Object of class P could not be converted to int]1[E8 Object of class P could not be converted to int]1[E8 Object of class P could not be converted to int]0[E8 Object of class P could not be converted to int]0[E8 Object of class P could not be converted to int]0 [E8 Object of class P could not be converted to int]-1
neg oq: [E8 Object of class Q could not be converted to int]1[E8 Object of class Q could not be converted to int]1[E8 Object of class Q could not be converted to int]0[E8 Object of class Q could not be converted to int]0[E8 Object of class Q could not be converted to int]0 [E8 Object of class Q could not be converted to int]-1
neg ostr: [E8 Object of class Str could not be converted to int]1[E8 Object of class Str could not be converted to int]1[E8 Object of class Str could not be converted to int]0[E8 Object of class Str could not be converted to int]0[E8 Object of class Str could not be converted to int]0 [E8 Object of class Str could not be converted to int]-1
neg cl: [E8 Object of class Closure could not be converted to int]1[E8 Object of class Closure could not be converted to int]1[E8 Object of class Closure could not be converted to int]0[E8 Object of class Closure could not be converted to int]0[E8 Object of class Closure could not be converted to int]0 [E8 Object of class Closure could not be converted to int]-1
neg en: 00000 1
f0 null: 01011 0
f0 false: 01011 0
f0 true: 11000 -1
f0 zero: 01011 0
f0 one: 11000 -1
f0 neg: 00110 1
f0 f0: 01011 0
f0 f1: 11000 -1
f0 nan: 00000 1
f0 inf: 11000 -1
f0 es: 00110 1
f0 s0: 01011 0
f0 s1: 11000 -1
f0 sabc: 11000 -1
f0 sabd: 11000 -1
f0 sn: 11000 -1
f0 sp: 11000 -1
f0 ea: 11000 -1
f0 a1: 11000 -1
f0 a2: 11000 -1
f0 ak: 11000 -1
f0 ak2: 11000 -1
f0 op: [E8 Object of class P could not be converted to float]1[E8 Object of class P could not be converted to float]1[E8 Object of class P could not be converted to float]0[E8 Object of class P could not be converted to float]0[E8 Object of class P could not be converted to float]0 [E8 Object of class P could not be converted to float]-1
f0 oq: [E8 Object of class Q could not be converted to float]1[E8 Object of class Q could not be converted to float]1[E8 Object of class Q could not be converted to float]0[E8 Object of class Q could not be converted to float]0[E8 Object of class Q could not be converted to float]0 [E8 Object of class Q could not be converted to float]-1
f0 ostr: [E8 Object of class Str could not be converted to float]1[E8 Object of class Str could not be converted to float]1[E8 Object of class Str could not be converted to float]0[E8 Object of class Str could not be converted to float]0[E8 Object of class Str could not be converted to float]0 [E8 Object of class Str could not be converted to float]-1
f0 cl: [E8 Object of class Closure could not be converted to float]1[E8 Object of class Closure could not be converted to float]1[E8 Object of class Closure could not be converted to float]0[E8 Object of class Closure could not be converted to float]0[E8 Object of class Closure could not be converted to float]0 [E8 Object of class Closure could not be converted to float]-1
f0 en: 00000 1
f1 null: 00110 1
f1 false: 00110 1
f1 true: 01011 0
f1 zero: 00110 1
f1 one: 00110 1
f1 neg: 00110 1
f1 f0: 00110 1
f1 f1: 01011 0
f1 nan: 00000 1
f1 inf: 11000 -1
f1 es: 00110 1
f1 s0: 00110 1
f1 s1: 00110 1
f1 sabc: 11000 -1
f1 sabd: 11000 -1
f1 sn: 11000 -1
f1 sp: 11000 -1
f1 ea: 11000 -1
f1 a1: 11000 -1
f1 a2: 11000 -1
f1 ak: 11000 -1
f1 ak2: 11000 -1
f1 op: [E8 Object of class P could not be converted to float]0[E8 Object of class P could not be converted to float]0[E8 Object of class P could not be converted to float]1[E8 Object of class P could not be converted to float]1[E8 Object of class P could not be converted to float]0 [E8 Object of class P could not be converted to float]1
f1 oq: [E8 Object of class Q could not be converted to float]0[E8 Object of class Q could not be converted to float]0[E8 Object of class Q could not be converted to float]1[E8 Object of class Q could not be converted to float]1[E8 Object of class Q could not be converted to float]0 [E8 Object of class Q could not be converted to float]1
f1 ostr: [E8 Object of class Str could not be converted to float]0[E8 Object of class Str could not be converted to float]0[E8 Object of class Str could not be converted to float]1[E8 Object of class Str could not be converted to float]1[E8 Object of class Str could not be converted to float]0 [E8 Object of class Str could not be converted to float]1
f1 cl: [E8 Object of class Closure could not be converted to float]0[E8 Object of class Closure could not be converted to float]0[E8 Object of class Closure could not be converted to float]1[E8 Object of class Closure could not be converted to float]1[E8 Object of class Closure could not be converted to float]0 [E8 Object of class Closure could not be converted to float]1
f1 en: 00000 1
nan null: 00110 1
nan false: 00110 1
nan true: 01011 0
nan zero: 00000 1
nan one: 00000 1
nan neg: 00000 1
nan f0: 00000 1
nan f1: 00000 1
nan nan: 00000 1
nan inf: 00000 1
nan es: 00000 1
nan s0: 00000 1
nan s1: 00000 1
nan sabc: 00000 1
nan sabd: 00000 1
nan sn: 00000 1
nan sp: 00000 1
nan ea: 11000 -1
nan a1: 11000 -1
nan a2: 11000 -1
nan ak: 11000 -1
nan ak2: 11000 -1
nan op: [E8 Object of class P could not be converted to float]0[E8 Object of class P could not be converted to float]0[E8 Object of class P could not be converted to float]0[E8 Object of class P could not be converted to float]0[E8 Object of class P could not be converted to float]0 [E8 Object of class P could not be converted to float]1
nan oq: [E8 Object of class Q could not be converted to float]0[E8 Object of class Q could not be converted to float]0[E8 Object of class Q could not be converted to float]0[E8 Object of class Q could not be converted to float]0[E8 Object of class Q could not be converted to float]0 [E8 Object of class Q could not be converted to float]1
nan ostr: [E8 Object of class Str could not be converted to float]0[E8 Object of class Str could not be converted to float]0[E8 Object of class Str could not be converted to float]0[E8 Object of class Str could not be converted to float]0[E8 Object of class Str could not be converted to float]0 [E8 Object of class Str could not be converted to float]1
nan cl: [E8 Object of class Closure could not be converted to float]0[E8 Object of class Closure could not be converted to float]0[E8 Object of class Closure could not be converted to float]0[E8 Object of class Closure could not be converted to float]0[E8 Object of class Closure could not be converted to float]0 [E8 Object of class Closure could not be converted to float]1
nan en: 00000 1
inf null: 00110 1
inf false: 00110 1
inf true: 01011 0
inf zero: 00110 1
inf one: 00110 1
inf neg: 00110 1
inf f0: 00110 1
inf f1: 00110 1
inf nan: 00000 1
inf inf: 01011 0
inf es: 00110 1
inf s0: 00110 1
inf s1: 00110 1
inf sabc: 11000 -1
inf sabd: 11000 -1
inf sn: 00110 1
inf sp: 00110 1
inf ea: 11000 -1
inf a1: 11000 -1
inf a2: 11000 -1
inf ak: 11000 -1
inf ak2: 11000 -1
inf op: [E8 Object of class P could not be converted to float]0[E8 Object of class P could not be converted to float]0[E8 Object of class P could not be converted to float]1[E8 Object of class P could not be converted to float]1[E8 Object of class P could not be converted to float]0 [E8 Object of class P could not be converted to float]1
inf oq: [E8 Object of class Q could not be converted to float]0[E8 Object of class Q could not be converted to float]0[E8 Object of class Q could not be converted to float]1[E8 Object of class Q could not be converted to float]1[E8 Object of class Q could not be converted to float]0 [E8 Object of class Q could not be converted to float]1
inf ostr: [E8 Object of class Str could not be converted to float]0[E8 Object of class Str could not be converted to float]0[E8 Object of class Str could not be converted to float]1[E8 Object of class Str could not be converted to float]1[E8 Object of class Str could not be converted to float]0 [E8 Object of class Str could not be converted to float]1
inf cl: [E8 Object of class Closure could not be converted to float]0[E8 Object of class Closure could not be converted to float]0[E8 Object of class Closure could not be converted to float]1[E8 Object of class Closure could not be converted to float]1[E8 Object of class Closure could not be converted to float]0 [E8 Object of class Closure could not be converted to float]1
inf en: 00000 1
es null: 01011 0
es false: 01011 0
es true: 11000 -1
es zero: 11000 -1
es one: 11000 -1
es neg: 11000 -1
es f0: 11000 -1
es f1: 11000 -1
es nan: 00000 1
es inf: 11000 -1
es es: 01011 0
es s0: 11000 -1
es s1: 11000 -1
es sabc: 11000 -1
es sabd: 11000 -1
es sn: 11000 -1
es sp: 11000 -1
es ea: 11000 -1
es a1: 11000 -1
es a2: 11000 -1
es ak: 11000 -1
es ak2: 11000 -1
es op: 11000 -1
es oq: 11000 -1
es ostr: 11000 -1
es cl: 11000 -1
es en: 00000 1
s0 null: 00110 1
s0 false: 01011 0
s0 true: 11000 -1
s0 zero: 01011 0
s0 one: 11000 -1
s0 neg: 00110 1
s0 f0: 01011 0
s0 f1: 11000 -1
s0 nan: 00000 1
s0 inf: 11000 -1
s0 es: 00110 1
s0 s0: 01011 0
s0 s1: 11000 -1
s0 sabc: 11000 -1
s0 sabd: 11000 -1
s0 sn: 11000 -1
s0 sp: 11000 -1
s0 ea: 11000 -1
s0 a1: 11000 -1
s0 a2: 11000 -1
s0 ak: 11000 -1
s0 ak2: 11000 -1
s0 op: 11000 -1
s0 oq: 11000 -1
s0 ostr: 11000 -1
s0 cl: 11000 -1
s0 en: 00000 1
s1 null: 00110 1
s1 false: 00110 1
s1 true: 01011 0
s1 zero: 00110 1
s1 one: 01011 0
s1 neg: 00110 1
s1 f0: 00110 1
s1 f1: 11000 -1
s1 nan: 00000 1
s1 inf: 11000 -1
s1 es: 00110 1
s1 s0: 00110 1
s1 s1: 01011 0
s1 sabc: 11000 -1
s1 sabd: 11000 -1
s1 sn: 11000 -1
s1 sp: 11000 -1
s1 ea: 11000 -1
s1 a1: 11000 -1
s1 a2: 11000 -1
s1 ak: 11000 -1
s1 ak2: 11000 -1
s1 op: 11000 -1
s1 oq: 11000 -1
s1 ostr: 11000 -1
s1 cl: 11000 -1
s1 en: 00000 1
sabc null: 00110 1
sabc false: 00110 1
sabc true: 01011 0
sabc zero: 00110 1
sabc one: 00110 1
sabc neg: 00110 1
sabc f0: 00110 1
sabc f1: 00110 1
sabc nan: 00000 1
sabc inf: 00110 1
sabc es: 00110 1
sabc s0: 00110 1
sabc s1: 00110 1
sabc sabc: 01011 0
sabc sabd: 11000 -1
sabc sn: 00110 1
sabc sp: 00110 1
sabc ea: 11000 -1
sabc a1: 11000 -1
sabc a2: 11000 -1
sabc ak: 11000 -1
sabc ak2: 11000 -1
sabc op: 11000 -1
sabc oq: 11000 -1
sabc ostr: 01011 0
sabc cl: 11000 -1
sabc en: 00000 1
sabd null: 00110 1
sabd false: 00110 1
sabd true: 01011 0
sabd zero: 00110 1
sabd one: 00110 1
sabd neg: 00110 1
sabd f0: 00110 1
sabd f1: 00110 1
sabd nan: 00000 1
sabd inf: 00110 1
sabd es: 00110 1
sabd s0: 00110 1
sabd s1: 00110 1
sabd sabc: 00110 1
sabd sabd: 01011 0
sabd sn: 00110 1
sabd sp: 00110 1
sabd ea: 11000 -1
sabd a1: 11000 -1
sabd a2: 11000 -1
sabd ak: 11000 -1
sabd ak2: 11000 -1
sabd op: 11000 -1
sabd oq: 11000 -1
sabd ostr: 00110 1
sabd cl: 11000 -1
sabd en: 00000 1
sn null: 00110 1
sn false: 00110 1
sn true: 01011 0
sn zero: 00110 1
sn one: 00110 1
sn neg: 00110 1
sn f0: 00110 1
sn f1: 00110 1
sn nan: 00000 1
sn inf: 11000 -1
sn es: 00110 1
sn s0: 00110 1
sn s1: 00110 1
sn sabc: 11000 -1
sn sabd: 11000 -1
sn sn: 01011 0
sn sp: 00110 1
sn ea: 11000 -1
sn a1: 11000 -1
sn a2: 11000 -1
sn ak: 11000 -1
sn ak2: 11000 -1
sn op: 11000 -1
sn oq: 11000 -1
sn ostr: 11000 -1
sn cl: 11000 -1
sn en: 00000 1
sp null: 00110 1
sp false: 00110 1
sp true: 01011 0
sp zero: 00110 1
sp one: 00110 1
sp neg: 00110 1
sp f0: 00110 1
sp f1: 00110 1
sp nan: 00000 1
sp inf: 11000 -1
sp es: 00110 1
sp s0: 00110 1
sp s1: 00110 1
sp sabc: 11000 -1
sp sabd: 11000 -1
sp sn: 11000 -1
sp sp: 01011 0
sp ea: 11000 -1
sp a1: 11000 -1
sp a2: 11000 -1
sp ak: 11000 -1
sp ak2: 11000 -1
sp op: 11000 -1
sp oq: 11000 -1
sp ostr: 11000 -1
sp cl: 11000 -1
sp en: 00000 1
ea null: 01011 0
ea false: 01011 0
ea true: 11000 -1
ea zero: 00110 1
ea one: 00110 1
ea neg: 00110 1
ea f0: 00110 1
ea f1: 00110 1
ea nan: 00110 1
ea inf: 00110 1
ea es: 00110 1
ea s0: 00110 1
ea s1: 00110 1
ea sabc: 00110 1
ea sabd: 00110 1
ea sn: 00110 1
ea sp: 00110 1
ea ea: 01011 0
ea a1: 11000 -1
ea a2: 11000 -1
ea ak: 11000 -1
ea ak2: 11000 -1
ea op: 11000 -1
ea oq: 11000 -1
ea ostr: 11000 -1
ea cl: 11000 -1
ea en: 00000 1
a1 null: 00110 1
a1 false: 00110 1
a1 true: 01011 0
a1 zero: 00110 1
a1 one: 00110 1
a1 neg: 00110 1
a1 f0: 00110 1
a1 f1: 00110 1
a1 nan: 00110 1
a1 inf: 00110 1
a1 es: 00110 1
a1 s0: 00110 1
a1 s1: 00110 1
a1 sabc: 00110 1
a1 sabd: 00110 1
a1 sn: 00110 1
a1 sp: 00110 1
a1 ea: 00110 1
a1 a1: 01011 0
a1 a2: 11000 -1
a1 ak: 00000 1
a1 ak2: 00000 1
a1 op: 11000 -1
a1 oq: 11000 -1
a1 ostr: 11000 -1
a1 cl: 11000 -1
a1 en: 00000 1
a2 null: 00110 1
a2 false: 00110 1
a2 true: 01011 0
a2 zero: 00110 1
a2 one: 00110 1
a2 neg: 00110 1
a2 f0: 00110 1
a2 f1: 00110 1
a2 nan: 00110 1
a2 inf: 00110 1
a2 es: 00110 1
a2 s0: 00110 1
a2 s1: 00110 1
a2 sabc: 00110 1
a2 sabd: 00110 1
a2 sn: 00110 1
a2 sp: 00110 1
a2 ea: 00110 1
a2 a1: 00110 1
a2 a2: 01011 0
a2 ak: 00110 1
a2 ak2: 00110 1
a2 op: 11000 -1
a2 oq: 11000 -1
a2 ostr: 11000 -1
a2 cl: 11000 -1
a2 en: 00000 1
ak null: 00110 1
ak false: 00110 1
ak true: 01011 0
ak zero: 00110 1
ak one: 00110 1
ak neg: 00110 1
ak f0: 00110 1
ak f1: 00110 1
ak nan: 00110 1
ak inf: 00110 1
ak es: 00110 1
ak s0: 00110 1
ak s1: 00110 1
ak sabc: 00110 1
ak sabd: 00110 1
ak sn: 00110 1
ak sp: 00110 1
ak ea: 00110 1
ak a1: 00000 1
ak a2: 11000 -1
ak ak: 01011 0
ak ak2: 00000 1
ak op: 11000 -1
ak oq: 11000 -1
ak ostr: 11000 -1
ak cl: 11000 -1
ak en: 00000 1
ak2 null: 00110 1
ak2 false: 00110 1
ak2 true: 01011 0
ak2 zero: 00110 1
ak2 one: 00110 1
ak2 neg: 00110 1
ak2 f0: 00110 1
ak2 f1: 00110 1
ak2 nan: 00110 1
ak2 inf: 00110 1
ak2 es: 00110 1
ak2 s0: 00110 1
ak2 s1: 00110 1
ak2 sabc: 00110 1
ak2 sabd: 00110 1
ak2 sn: 00110 1
ak2 sp: 00110 1
ak2 ea: 00110 1
ak2 a1: 00000 1
ak2 a2: 11000 -1
ak2 ak: 00000 1
ak2 ak2: 01011 0
ak2 op: 11000 -1
ak2 oq: 11000 -1
ak2 ostr: 11000 -1
ak2 cl: 11000 -1
ak2 en: 00000 1
op null: 00110 1
op false: 00110 1
op true: 01011 0
op zero: [E8 Object of class P could not be converted to int]0[E8 Object of class P could not be converted to int]0[E8 Object of class P could not be converted to int]1[E8 Object of class P could not be converted to int]1[E8 Object of class P could not be converted to int]0 [E8 Object of class P could not be converted to int]1
op one: [E8 Object of class P could not be converted to int]0[E8 Object of class P could not be converted to int]1[E8 Object of class P could not be converted to int]0[E8 Object of class P could not be converted to int]1[E8 Object of class P could not be converted to int]1 [E8 Object of class P could not be converted to int]0
op neg: [E8 Object of class P could not be converted to int]0[E8 Object of class P could not be converted to int]0[E8 Object of class P could not be converted to int]1[E8 Object of class P could not be converted to int]1[E8 Object of class P could not be converted to int]0 [E8 Object of class P could not be converted to int]1
op f0: [E8 Object of class P could not be converted to float]0[E8 Object of class P could not be converted to float]0[E8 Object of class P could not be converted to float]1[E8 Object of class P could not be converted to float]1[E8 Object of class P could not be converted to float]0 [E8 Object of class P could not be converted to float]1
op f1: [E8 Object of class P could not be converted to float]1[E8 Object of class P could not be converted to float]1[E8 Object of class P could not be converted to float]0[E8 Object of class P could not be converted to float]0[E8 Object of class P could not be converted to float]0 [E8 Object of class P could not be converted to float]-1
op nan: [E8 Object of class P could not be converted to float]0[E8 Object of class P could not be converted to float]0[E8 Object of class P could not be converted to float]0[E8 Object of class P could not be converted to float]0[E8 Object of class P could not be converted to float]0 [E8 Object of class P could not be converted to float]1
op inf: [E8 Object of class P could not be converted to float]1[E8 Object of class P could not be converted to float]1[E8 Object of class P could not be converted to float]0[E8 Object of class P could not be converted to float]0[E8 Object of class P could not be converted to float]0 [E8 Object of class P could not be converted to float]-1
op es: 00110 1
op s0: 00110 1
op s1: 00110 1
op sabc: 00110 1
op sabd: 00110 1
op sn: 00110 1
op sp: 00110 1
op ea: 00110 1
op a1: 00110 1
op a2: 00110 1
op ak: 00110 1
op ak2: 00110 1
op op: 01011 0
op oq: 00000 1
op ostr: 00000 1
op cl: 00000 1
op en: 00000 1
oq null: 00110 1
oq false: 00110 1
oq true: 01011 0
oq zero: [E8 Object of class Q could not be converted to int]0[E8 Object of class Q could not be converted to int]0[E8 Object of class Q could not be converted to int]1[E8 Object of class Q could not be converted to int]1[E8 Object of class Q could not be converted to int]0 [E8 Object of class Q could not be converted to int]1
oq one: [E8 Object of class Q could not be converted to int]0[E8 Object of class Q could not be converted to int]1[E8 Object of class Q could not be converted to int]0[E8 Object of class Q could not be converted to int]1[E8 Object of class Q could not be converted to int]1 [E8 Object of class Q could not be converted to int]0
oq neg: [E8 Object of class Q could not be converted to int]0[E8 Object of class Q could not be converted to int]0[E8 Object of class Q could not be converted to int]1[E8 Object of class Q could not be converted to int]1[E8 Object of class Q could not be converted to int]0 [E8 Object of class Q could not be converted to int]1
oq f0: [E8 Object of class Q could not be converted to float]0[E8 Object of class Q could not be converted to float]0[E8 Object of class Q could not be converted to float]1[E8 Object of class Q could not be converted to float]1[E8 Object of class Q could not be converted to float]0 [E8 Object of class Q could not be converted to float]1
oq f1: [E8 Object of class Q could not be converted to float]1[E8 Object of class Q could not be converted to float]1[E8 Object of class Q could not be converted to float]0[E8 Object of class Q could not be converted to float]0[E8 Object of class Q could not be converted to float]0 [E8 Object of class Q could not be converted to float]-1
oq nan: [E8 Object of class Q could not be converted to float]0[E8 Object of class Q could not be converted to float]0[E8 Object of class Q could not be converted to float]0[E8 Object of class Q could not be converted to float]0[E8 Object of class Q could not be converted to float]0 [E8 Object of class Q could not be converted to float]1
oq inf: [E8 Object of class Q could not be converted to float]1[E8 Object of class Q could not be converted to float]1[E8 Object of class Q could not be converted to float]0[E8 Object of class Q could not be converted to float]0[E8 Object of class Q could not be converted to float]0 [E8 Object of class Q could not be converted to float]-1
oq es: 00110 1
oq s0: 00110 1
oq s1: 00110 1
oq sabc: 00110 1
oq sabd: 00110 1
oq sn: 00110 1
oq sp: 00110 1
oq ea: 00110 1
oq a1: 00110 1
oq a2: 00110 1
oq ak: 00110 1
oq ak2: 00110 1
oq op: 00000 1
oq oq: 01011 0
oq ostr: 00000 1
oq cl: 00000 1
oq en: 00000 1
ostr null: 00110 1
ostr false: 00110 1
ostr true: 01011 0
ostr zero: [E8 Object of class Str could not be converted to int]0[E8 Object of class Str could not be converted to int]0[E8 Object of class Str could not be converted to int]1[E8 Object of class Str could not be converted to int]1[E8 Object of class Str could not be converted to int]0 [E8 Object of class Str could not be converted to int]1
ostr one: [E8 Object of class Str could not be converted to int]0[E8 Object of class Str could not be converted to int]1[E8 Object of class Str could not be converted to int]0[E8 Object of class Str could not be converted to int]1[E8 Object of class Str could not be converted to int]1 [E8 Object of class Str could not be converted to int]0
ostr neg: [E8 Object of class Str could not be converted to int]0[E8 Object of class Str could not be converted to int]0[E8 Object of class Str could not be converted to int]1[E8 Object of class Str could not be converted to int]1[E8 Object of class Str could not be converted to int]0 [E8 Object of class Str could not be converted to int]1
ostr f0: [E8 Object of class Str could not be converted to float]0[E8 Object of class Str could not be converted to float]0[E8 Object of class Str could not be converted to float]1[E8 Object of class Str could not be converted to float]1[E8 Object of class Str could not be converted to float]0 [E8 Object of class Str could not be converted to float]1
ostr f1: [E8 Object of class Str could not be converted to float]1[E8 Object of class Str could not be converted to float]1[E8 Object of class Str could not be converted to float]0[E8 Object of class Str could not be converted to float]0[E8 Object of class Str could not be converted to float]0 [E8 Object of class Str could not be converted to float]-1
ostr nan: [E8 Object of class Str could not be converted to float]0[E8 Object of class Str could not be converted to float]0[E8 Object of class Str could not be converted to float]0[E8 Object of class Str could not be converted to float]0[E8 Object of class Str could not be converted to float]0 [E8 Object of class Str could not be converted to float]1
ostr inf: [E8 Object of class Str could not be converted to float]1[E8 Object of class Str could not be converted to float]1[E8 Object of class Str could not be converted to float]0[E8 Object of class Str could not be converted to float]0[E8 Object of class Str could not be converted to float]0 [E8 Object of class Str could not be converted to float]-1
ostr es: 00110 1
ostr s0: 00110 1
ostr s1: 00110 1
ostr sabc: 01011 0
ostr sabd: 11000 -1
ostr sn: 00110 1
ostr sp: 00110 1
ostr ea: 00110 1
ostr a1: 00110 1
ostr a2: 00110 1
ostr ak: 00110 1
ostr ak2: 00110 1
ostr op: 00000 1
ostr oq: 00000 1
ostr ostr: 01011 0
ostr cl: 00000 1
ostr en: 00000 1
cl null: 00110 1
cl false: 00110 1
cl true: 01011 0
cl zero: [E8 Object of class Closure could not be converted to int]0[E8 Object of class Closure could not be converted to int]0[E8 Object of class Closure could not be converted to int]1[E8 Object of class Closure could not be converted to int]1[E8 Object of class Closure could not be converted to int]0 [E8 Object of class Closure could not be converted to int]1
cl one: [E8 Object of class Closure could not be converted to int]0[E8 Object of class Closure could not be converted to int]1[E8 Object of class Closure could not be converted to int]0[E8 Object of class Closure could not be converted to int]1[E8 Object of class Closure could not be converted to int]1 [E8 Object of class Closure could not be converted to int]0
cl neg: [E8 Object of class Closure could not be converted to int]0[E8 Object of class Closure could not be converted to int]0[E8 Object of class Closure could not be converted to int]1[E8 Object of class Closure could not be converted to int]1[E8 Object of class Closure could not be converted to int]0 [E8 Object of class Closure could not be converted to int]1
cl f0: [E8 Object of class Closure could not be converted to float]0[E8 Object of class Closure could not be converted to float]0[E8 Object of class Closure could not be converted to float]1[E8 Object of class Closure could not be converted to float]1[E8 Object of class Closure could not be converted to float]0 [E8 Object of class Closure could not be converted to float]1
cl f1: [E8 Object of class Closure could not be converted to float]1[E8 Object of class Closure could not be converted to float]1[E8 Object of class Closure could not be converted to float]0[E8 Object of class Closure could not be converted to float]0[E8 Object of class Closure could not be converted to float]0 [E8 Object of class Closure could not be converted to float]-1
cl nan: [E8 Object of class Closure could not be converted to float]0[E8 Object of class Closure could not be converted to float]0[E8 Object of class Closure could not be converted to float]0[E8 Object of class Closure could not be converted to float]0[E8 Object of class Closure could not be converted to float]0 [E8 Object of class Closure could not be converted to float]1
cl inf: [E8 Object of class Closure could not be converted to float]1[E8 Object of class Closure could not be converted to float]1[E8 Object of class Closure could not be converted to float]0[E8 Object of class Closure could not be converted to float]0[E8 Object of class Closure could not be converted to float]0 [E8 Object of class Closure could not be converted to float]-1
cl es: 00110 1
cl s0: 00110 1
cl s1: 00110 1
cl sabc: 00110 1
cl sabd: 00110 1
cl sn: 00110 1
cl sp: 00110 1
cl ea: 00110 1
cl a1: 00110 1
cl a2: 00110 1
cl ak: 00110 1
cl ak2: 00110 1
cl op: 00000 1
cl oq: 00000 1
cl ostr: 00000 1
cl cl: 01011 0
cl en: 00000 1
en null: 00110 1
en false: 00110 1
en true: 01011 0
en zero: 00000 1
en one: 00000 1
en neg: 00000 1
en f0: 00000 1
en f1: 00000 1
en nan: 00000 1
en inf: 00000 1
en es: 00000 1
en s0: 00000 1
en s1: 00000 1
en sabc: 00000 1
en sabd: 00000 1
en sn: 00000 1
en sp: 00000 1
en ea: 00000 1
en a1: 00000 1
en a2: 00000 1
en ak: 00000 1
en ak2: 00000 1
en op: 00000 1
en oq: 00000 1
en ostr: 00000 1
en cl: 00000 1
en en: 01011 0

