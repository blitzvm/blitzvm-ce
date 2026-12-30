--TEST--
rewind, foreach and getReturn of generators
--FILE--
<?php
function g() { echo "[start]"; yield 1; echo "[b]"; yield 2; echo "[c]"; return 'R'; }
function t($f) { try { $f(); } catch (Throwable $e) { echo get_class($e), ": ", $e->getMessage(), "\n"; } }
$g = g(); $g->rewind(); $g->rewind(); echo $g->current(), "\n";
$g->next(); t(fn() => $g->rewind());
echo "foreach twice\n";
$g = g(); foreach ($g as $v) echo $v; echo "\n";
t(function() use ($g) { foreach ($g as $v) echo $v; });
$g = g(); foreach ($g as $v) { echo $v; break; } foreach ($g as $v) echo $v; echo "\n";
$g = g(); $g->next(); echo $g->current(), "\n";
$g = g(); foreach ($g as $v) { echo $v; break; } $g->next(); t(function() use ($g) { foreach ($g as $v) echo $v; });
echo "getReturn\n";
$g = g(); t(fn() => print($g->getReturn()));
echo "\n"; t(fn() => print($g->getReturn()));
foreach ($g as $_); echo $g->getReturn(), "\n";
function th() { yield 1; throw new Exception("boom"); }
$g = th(); try { foreach ($g as $_); } catch (Exception $e) {}
t(fn() => $g->getReturn());
function nr() { return 3; yield; }
$g = nr(); echo $g->getReturn(), "\n";
$g = nr(); $g->rewind(); $g->rewind(); var_dump($g->valid());
t(function() use ($g) { foreach ($g as $v); });
echo "rewind after throw at start\n";
function h() { try { yield 1; } catch (Exception $e) { echo "caught\n"; yield 2; } }
$g = h(); $g->throw(new Exception("x")); t(fn() => $g->rewind());
$g = h(); $g->current(); t(fn() => $g->rewind());
function e() { yield 1; }
$g = e(); foreach ($g as $x); t(fn() => $g->rewind());
t(function() use ($g) { foreach ($g as $x); });
--EXPECT--
[start]1
[b]Exception: Cannot rewind a generator that was already run
foreach twice
[start]1[b]2[c]
Exception: Cannot traverse an already closed generator
[start]11[b]2[c]
[start][b]2
[start]1[b]Exception: Cannot rewind a generator that was already run
getReturn
[start]Exception: Cannot get return value of a generator that hasn't returned

Exception: Cannot get return value of a generator that hasn't returned
[b][c]R
Exception: Cannot get return value of a generator that hasn't returned
3
bool(false)
Exception: Cannot traverse an already closed generator
rewind after throw at start
caught
Exception: Cannot rewind a generator that was already run
Exception: Cannot rewind a generator that was already run
Exception: Cannot traverse an already closed generator

