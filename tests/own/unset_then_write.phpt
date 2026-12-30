--TEST--
A declared property written again after unset keeps its place
--FILE--
<?php
//
class A { public $v = 1; public $l = [1]; public ?array $t = [1]; function __get($n) { echo "[get $n]"; return $n == 'v' ? 'g' : ['g']; } function __set($n, $x) { echo "[set $n ", json_encode($x), "]"; } function __isset($n) { echo "[isset $n]"; return true; } }
class S { public $v = 1; public $l = [1]; function __set($n, $x) { echo "[set $n ", json_encode($x), "]"; } }
class P { public $v = 1; public $l = [1]; public ?string $t = 'a'; public int $i = 1; }
class O { public $l = [1]; private $p = [1]; protected $q = 'q'; public $n = 1; function all() { unset($this->l, $this->p, $this->q, $this->n); $this->l[] = 2; $this->p['k']['j'] = 2; $this->q .= 'x'; $this->n = 5; $this->n++; echo json_encode([$this->l, $this->p, $this->q, $this->n]); unset($this->l); $this->l['a'][] = 1; unset($this->l['a']); unset($this->l); unset($this->l['z']); echo json_encode((array)$this); } }
class OS extends O { public $l = [2]; }
class R { public $l = [1]; private $d = ['l' => [5]]; function &__get($n) { echo "[ref $n]"; return $this->d[$n]; } }
function run($n, $f) { echo $n, ': '; try { $f(); } catch (Throwable $e) { echo get_class($e), ' ', $e->getMessage(); } echo "\n"; }
set_error_handler(function ($n, $m) { echo "<$m>"; return true; });
for ($k = 0; $k < 2; $k++) {
    run('get .=', function () { $a = new A; unset($a->v); $a->v .= 'x'; $a->v .= 'y'; echo json_encode((array)$a); });
    run('get []', function () { $a = new A; unset($a->l); $a->l[] = 2; $a->l['k'] = 3; echo json_encode((array)$a); });
    run('get [][]', function () { $a = new A; unset($a->l); $a->l['x']['y'] = 2; unset($a->l['x']); });
    run('set', function () { $a = new S; unset($a->l); $a->l[] = 2; $a->l['k']['j'] = 3; echo json_encode((array)$a); });
    run('plain', function () { $a = new P; unset($a->v, $a->l, $a->t); $a->v .= 'x'; $a->l[] = 2; $a->t .= 'b'; echo json_encode((array)$a); });
    run('typed', function () { $a = new P; unset($a->i); $a->i += 1; });
    run('typed t', function () { $a = new A; unset($a->t); $a->t[] = 1; });
    run('ref', function () { $a = new R; unset($a->l); $a->l[] = 6; $a->l['k'] = 7; echo json_encode($a->l); });
    run('this', function () { (new O)->all(); }); run('this child', function () { (new OS)->all(); });
    run('put back', function () { $a = new P; unset($a->v); $a->v = 'n'; $a->v .= 'x'; echo $a->v; });
}
--EXPECT--
get .=: [get v][set v "gx"][get v][set v "gy"]{"l":[1],"t":[1]}
get []: [get l]<Indirect modification of overloaded property A::$l has no effect>[get l]<Indirect modification of overloaded property A::$l has no effect>{"v":1,"t":[1]}
get [][]: [get l]<Indirect modification of overloaded property A::$l has no effect>[get l]<Indirect modification of overloaded property A::$l has no effect>
set: {"v":1,"l":{"0":2,"k":{"j":3}}}
plain: <Undefined property: P::$v>Error Typed property P::$t must not be accessed before initialization
typed: Error Typed property P::$i must not be accessed before initialization
typed t: [get t]<Indirect modification of overloaded property A::$t has no effect>
ref: [ref l][ref l][ref l]{"0":5,"1":6,"k":7}
this: <Undefined property: O::$q>[[2],{"k":{"j":2}},"x",6]{"l":null,"\u0000O\u0000p":{"k":{"j":2}},"\u0000*\u0000q":"x","n":6}
this child: <Undefined property: OS::$q>[[2],{"k":{"j":2}},"x",6]{"l":null,"\u0000O\u0000p":{"k":{"j":2}},"\u0000*\u0000q":"x","n":6}
put back: nx
get .=: [get v][set v "gx"][get v][set v "gy"]{"l":[1],"t":[1]}
get []: [get l]<Indirect modification of overloaded property A::$l has no effect>[get l]<Indirect modification of overloaded property A::$l has no effect>{"v":1,"t":[1]}
get [][]: [get l]<Indirect modification of overloaded property A::$l has no effect>[get l]<Indirect modification of overloaded property A::$l has no effect>
set: {"v":1,"l":{"0":2,"k":{"j":3}}}
plain: <Undefined property: P::$v>Error Typed property P::$t must not be accessed before initialization
typed: Error Typed property P::$i must not be accessed before initialization
typed t: [get t]<Indirect modification of overloaded property A::$t has no effect>
ref: [ref l][ref l][ref l]{"0":5,"1":6,"k":7}
this: <Undefined property: O::$q>[[2],{"k":{"j":2}},"x",6]{"l":null,"\u0000O\u0000p":{"k":{"j":2}},"\u0000*\u0000q":"x","n":6}
this child: <Undefined property: OS::$q>[[2],{"k":{"j":2}},"x",6]{"l":null,"\u0000O\u0000p":{"k":{"j":2}},"\u0000*\u0000q":"x","n":6}
put back: nx

