--TEST--
Writes and reads of variables that $GLOBALS refers to
--FILE--
<?php error_reporting(E_ALL & ~E_DEPRECATED);
//
//
function g() { return $GLOBALS['k']; } function rd($x) { return $x; }
class D { public $n; function __construct($n) { $this->n = $n; } function __destruct() { echo "~$this->n "; } }
class O { public $p = 'p', $t; public int $i = 1; static $s; function m($a) { hold($a); $this->p = $a; $this->p .= 'x'; self::$s = $a; self::$s .= 's'; $a .= 'w'; $this->t = [$a, g()]; return [$this->p, self::$s, $this->t]; } }
function writes() { $a = 1; hold($a); $r = []; $a = 2; $r[] = g(); $a = rd(3); $r[] = g(); $a++; $r[] = g(); $a += 2; $r[] = g(); $a = $a . 'x'; $r[] = g(); $a .= 'y'; $r[] = g(); $a = [1]; $r[] = g(); $a[] = 2; $r[] = g(); $a['k']['j'] = 3; $r[] = g();
    unset($a[0]); $r[] = g(); [$a, $b] = [4, 5]; $r[] = g(); foreach ([6, 7] as $a) $r[] = g(); foreach (['q' => 1] as $a => $_) $r[] = g(); $a = $b ?: 9; $r[] = g(); $a = null; $a ??= 'n'; $r[] = g(); $a = strlen('four'); $r[] = g(); $a = (new O)->p; $r[] = g(); $a = fn() => 1; $r[] = is_object(g()); $a = match(true) { default => 'm' }; $r[] = g(); return $r; }
function reads() { $a = ['v']; hold($a); $GLOBALS['k'][] = 'g'; $r = [$a, count($a), $a[1], isset($a[1]), implode($a)]; foreach ($a as $x) $r[] = $x; $b = $a; $b[] = 'b'; $GLOBALS['k'] = 's'; $r[] = $a; $r[] = "$a!"; $r[] = $a === 's' ? 'y' : 'n'; return [$r, $b]; }
function leaves() { $a = 1; hold($a); unset($a); $a = 2; return [g(), $a]; }
function rebinds() { $a = 1; $c = 'c'; hold($a); $a = &$c; $a = 'd'; return [g(), $a, $c]; }
function binds($n) { $o = new L2; $b = 'b'; $h = [1, 2]; $c = 'c'; if ($n < 9) { $o->keepit($c); $c =& $b; } $d = $c; $c = 'n'; $r = [$b, $d, $o->t]; $o->keepit($d); $d =& $h[1]; $d .= 'h'; $r[] = $h; $o->keepit($c); $c =& $o->p; $c = 'P'; $r[] = $o->p; foreach ($h as &$c) $c .= 'f'; $r[] = $h; unset($c); $c = 'e'; $o->keepit($c); [$x, &$c] = $h; $c = 'l'; $r[] = $h; $r[] = $o->t; return [$b, $r]; }
function statics() { static $s = 1; $a = 5; hold($a); $a = $s; $s++; $a .= 'a'; $r = [$a, g(), $s]; hold($a); $a =& $s; $a .= 's'; return [$r, $s, g()]; }
function returns() { $a = 'v'; hold($a); return $a; }
function yields() { $a = 1; hold($a); yield $a; $GLOBALS['k'] = 5; yield $a; $a = 6; yield g(); $b = yield $a; $b .= 'b'; yield [$a, $b]; }
function recur($n) { $a = $n; if ($n) { $r = recur($n - 1); hold($a); $b = $a; $b .= 'b'; $a .= 'a'; return [...$r, [$a, $b, g()]]; } hold($a); $b = $a; $b .= 'z'; return [[$a, $b, g()]]; }
function many() { $a = 1; $b = 2; $c = 3; $d = 4; hold($a); $x = $a; $x .= 'x'; hold($b); $y = $b; $y .= 'y'; hold($c); $z = $c; $z .= 'z'; hold($d); $w = $d; $w .= 'w'; $v = [$a, $b, $c, $d]; $v[0] .= '0'; $v[3] .= '3'; return [$a, $b, $c, $d, $x, $y, $z, $w, $v]; }
function pairs() { $a = 'a'; $b = 'b'; hold2($a, $b); $m = [$a => $b]; $o = new stdClass; $o->$a = $b; $o->{$b} = $a; $m[$b][$a] = $b; $a .= '1'; $b .= '2'; return [$m, $o, $GLOBALS['k2']]; }
function catches() { try { $a = 1; holdthrow($a); } catch (Exception $e) { $b = $a; $b .= 'b'; $a = 2; } $c = [$a]; $c[0] .= 'c'; return [$a, $b, $c]; }
function objects() { $a = new D('a'); hold($a); $b = $a; $a = new D('b'); echo '| '; $b = null; echo '| '; $a = null; echo '| '; return g(); }
function captures() { $a = 1; hold($a); $f = function () use ($a) { return ++$a; }; $g = function () use (&$a) { return ++$a; }; $h = fn() => $a; return [$f(), $f(), $g(), $h(), $a, g()]; }
function steps($g) { $a = 1; hold($a); foreach ($g() as $a) { $r[] = g(); $a .= '!'; $r[] = g(); } foreach (['x' => 1, 'y' => 2] as $a => $b) { $c = $a; $c .= 'c'; $r[] = [g(), $b, $c]; if ($b) continue; } $r[] = g(); foreach ([[1, 2]] as [$a, $q]) $r[] = g(); return $r; }
function loops() { $a = 0; for ($i = 0; $i < 3; $i++) { hold($a); $b = $a; $b .= 'b'; $a = $i; $r[] = [$b, g()]; } return $r; }
function method($o) { $v = 1; $o->keep($v); $v = 2; $w = $v; $w .= 'w'; $o->k .= 'k'; return [$o->k, $v, $w]; }
function typed() { $a = 5; hold($a); $o = new O; $o->i = $a; $a = 'str'; return [$o->i, g()]; }
$all = ['writes', 'reads', 'leaves', 'rebinds', 'binds', 'statics', 'returns', 'yields', 'recur', 'many', 'pairs', 'catches', 'objects', 'captures', 'steps', 'loops', 'method', 'typed', 'm'];
if (1) { function hold(&$x) { unset($GLOBALS['k']); $GLOBALS['k'] = &$x; } function hold2(&$x, &$y) { $GLOBALS['k2'] = [&$x, &$y]; } function holdthrow(&$x) { hold($x); throw new Exception; } class L2 extends O { function keepit(&$x) { $this->t = &$x; } } class L { public $k; function keep(&$x) { $this->k = &$x; } } }
eval('function evald() { $a = 1; hold($a); $b = $a; $b .= "b"; $a = 2; return [$a, $b, g()]; }'); $all[] = 'evald';
foreach ($all as $f) for ($i = 0; $i < 3; $i++) {
    $r = match ($f) { 'recur' => recur(3), 'binds' => binds($i), 'yields' => iterator_to_array(yields(), false), 'method' => method(new L), 'steps' => @steps(function () { yield 1; yield 2; }), 'm' => (new O)->m('v'), default => $f() };
    if ($f == 'returns') { $q = $r; $r .= 'r'; $r = [$q, $r, g()]; }
    echo $f, ' ', $f == 'objects' ? var_export($r?->n, true) : json_encode($r), "\n"; unset($r);
}
$main = 1; hold($main); $copy = $main; $copy .= 'c'; $main = 2; echo json_encode([$main, $copy, $k]), "\n";
--EXPECTF--
writes [2,3,4,6,"6x","6xy",[1],[1,2],{"0":1,"1":2,"k":{"j":3}},{"1":2,"k":{"j":3}},4,6,7,"q",5,"n",4,"p",true,"m"]
writes [2,3,4,6,"6x","6xy",[1],[1,2],{"0":1,"1":2,"k":{"j":3}},{"1":2,"k":{"j":3}},4,6,7,"q",5,"n",4,"p",true,"m"]
writes [2,3,4,6,"6x","6xy",[1],[1,2],{"0":1,"1":2,"k":{"j":3}},{"1":2,"k":{"j":3}},4,6,7,"q",5,"n",4,"p",true,"m"]
reads [[["v","g"],2,"g",true,"vg","v","g","s","s!","y"],["v","g","b"]]
reads [[["v","g"],2,"g",true,"vg","v","g","s","s!","y"],["v","g","b"]]
reads [[["v","g"],2,"g",true,"vg","v","g","s","s!","y"],["v","g","b"]]
leaves [1,2]
leaves [1,2]
leaves [1,2]
rebinds [1,"d","d"]
rebinds [1,"d","d"]
rebinds [1,"d","d"]
binds ["n",["n","b","c",[1,"l"],"P",["1f","l"],["1f","l"],"e"]]
binds ["n",["n","b","c",[1,"l"],"P",["1f","l"],["1f","l"],"e"]]
binds ["n",["n","b","c",[1,"l"],"P",["1f","l"],["1f","l"],"e"]]
statics [["1a","1a",2],"2s","1a"]
statics [["2sa","2sa","2t"],"2ts","2sa"]
statics [["2tsa","2tsa","2tt"],"2tts","2tsa"]
returns ["v","vr","v"]
returns ["v","vr","v"]
returns ["v","vr","v"]
yields [1,5,6,6,[6,"b"]]
yields [1,5,6,6,[6,"b"]]
yields [1,5,6,6,[6,"b"]]
recur [[0,"0z",0],["1a","1b","1a"],["2a","2b","2a"],["3a","3b","3a"]]
recur [[0,"0z",0],["1a","1b","1a"],["2a","2b","2a"],["3a","3b","3a"]]
recur [[0,"0z",0],["1a","1b","1a"],["2a","2b","2a"],["3a","3b","3a"]]
many [1,2,3,4,"1x","2y","3z","4w",["10",2,3,"43"]]
many [1,2,3,4,"1x","2y","3z","4w",["10",2,3,"43"]]
many [1,2,3,4,"1x","2y","3z","4w",["10",2,3,"43"]]
pairs [{"a":"b","b":{"a":"b"}},{"a":"b","b":"a"},["a1","b2"]]
pairs [{"a":"b","b":{"a":"b"}},{"a":"b","b":"a"},["a1","b2"]]
pairs [{"a":"b","b":{"a":"b"}},{"a":"b","b":"a"},["a1","b2"]]
catches [2,"1b",["2c"]]
catches [2,"1b",["2c"]]
catches [2,"1b",["2c"]]
| ~a | ~b | objects NULL
| ~a | ~b | objects NULL
| ~a | ~b | objects NULL
captures [2,2,2,1,2,2]
captures [2,2,2,1,2,2]
captures [2,2,2,1,2,2]
steps [1,"1!",2,"2!",["x",1,"xc"],["y",2,"yc"],"y",1]
steps [1,"1!",2,"2!",["x",1,"xc"],["y",2,"yc"],"y",1]
steps [1,"1!",2,"2!",["x",1,"xc"],["y",2,"yc"],"y",1]
loops [["0b",0],["0b",1],["1b",2]]
loops [["0b",0],["0b",1],["1b",2]]
loops [["0b",0],["0b",1],["1b",2]]
method ["2k","2k","2w"]
method ["2k","2k","2w"]
method ["2k","2k","2w"]
typed [5,"str"]
typed [5,"str"]
typed [5,"str"]
m ["vx","vs",["vw","vw"]]
m ["vx","vs",["vw","vw"]]
m ["vx","vs",["vw","vw"]]
evald [2,"1b",2]
evald [2,"1b",2]
evald [2,"1b",2]
[2,"1c",2]

