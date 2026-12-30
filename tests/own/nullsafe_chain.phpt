--TEST--
Parentheses do not end a nullsafe chain
--FILE--
<?php
class S { public $p = null; public $arr = ['k' => 5]; function a() { return $this; } function n() { return null; } function c($x = 0) { return $x + 1; } function __get($n) { return null; } }
function side($m) { echo "side $m\n"; return 1; }
$n = null; $s = new S;
var_dump($n?->a()->c(side('a')));            // args skipped
var_dump($n?->p->arr['k']);
var_dump($n?->arr['k']['z']);
var_dump($s?->a()->n()?->c()->c());
var_dump($s->n()?->a()->c(side('b')));
var_dump($s?->a()?->c(side('c')));
try { var_dump(($n?->a())->c()); } catch (Error $e) { echo $e->getMessage(), "\n"; }
try { var_dump(($s->n()?->a())->c()); } catch (Error $e) { echo $e->getMessage(), "\n"; }
if ($n?->a()->c()) echo "yes\n"; else echo "no\n";
echo $n?->a()->c() ?? 'dflt', "\n";
echo isset($n?->a()->c) ? 'set' : 'unset', "\n";
$x = $n?->a()->c() ?: 'elvis'; echo $x, "\n";
$y = [$n?->a()->c(), $s?->a()->c(2)]; var_dump($y);
echo strlen($n?->a()->p ?? 'zz'), "\n";
$r = $s->a()?->a()->a()?->arr['k']; var_dump($r);
function g(?S $q) { return $q?->a()->a()->c(side('g')); }
var_dump(g(null), g($s));
var_dump($n?->p->q->r);
--EXPECT--
NULL
NULL
NULL
NULL
NULL
side c
int(2)
NULL
NULL
no
dflt
unset
elvis
array(2) {
  [0]=>
  NULL
  [1]=>
  int(3)
}
2
int(5)
side g
NULL
int(2)
NULL

