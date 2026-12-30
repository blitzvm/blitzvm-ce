--TEST--
A generator suspended inside a fiber is running
--FILE--
<?php
// A generator that is suspended inside a fiber runs: resuming it from outside is an Error, whoever asks (Zend/tests/gh19326).
function in() { yield 1; echo "s "; Fiber::suspend(); echo "back "; yield 2; yield 3; }
function out() { $r = yield from in(); yield 9; }
foreach (['in', 'out'] as $w) foreach (['current', 'next', 'send', 'throw', 'valid', 'key', 'rewind', 'getReturn', 'foreach', 'self'] as $m) {
  $g = $w(); $g->current();
  $f = new Fiber(function () use ($g) { $g->next(); echo "fiber end "; }); $f->start();
  try { $r = match ($m) { 'send' => $g->send(5), 'throw' => $g->throw(new Exception('test')), 'foreach' => (function () use ($g) { foreach ($g as $v) return $v; })(), 'self' => 1, default => $g->$m() }; echo "$w $m: ", json_encode($r); }
  catch (Throwable $e) { echo "$w $m: ", $e::class, ' ', $e->getMessage(), ' < ', $e->getPrevious()?->getMessage(); }
  try { echo ' | '; $f->resume(); echo json_encode([$g->valid(), $g->valid() ? $g->current() : null]); $g->next(); } catch (Throwable $e) { echo $e->getMessage(); } echo "\n";
}
function selfrun() { global $h; yield 1; try { $h->throw(new Exception('me')); } catch (Throwable $e) { echo $e::class, ' ', $e->getMessage(), "\n"; } yield 2; }
$h = selfrun(); $h->current(); var_dump($h->send(1));

// a delegate, or the source of a loop, that is suspended in a fiber
$i = in(); $i->current(); $o = (function () use ($i) { try { $r = yield from $i; echo 'r '; } catch (Throwable $e) { echo 'in outer: ', $e->getMessage(), ' '; yield 'x'; } })(); echo $o->current(), "\n";
$f = new Fiber(function () use ($i) { $i->next(); echo 'fiber end '; }); $f->start();
foreach (['throw', 'send'] as $m) { try { $m === 'throw' ? $o->throw(new Exception('t')) : $o->send(1); echo json_encode($o->current()), "\n"; } catch (Throwable $e) { echo $m, ' ', $e->getMessage(), "\n"; } }
$f->resume(); echo "\n";
$i = in(); try { foreach ($i as $v) { echo $v, ' '; $f = new Fiber(function () use ($i) { $i->next(); echo 'fiber end '; }); $f->start(); } } catch (Throwable $e) { echo $e->getMessage(), "\n"; }
$i = in(); foreach ($i as $v) { echo $v, ' '; if ($v == 2) break; if ($v == 1) { $f = new Fiber(function () use ($i) { $i->next(); }); $f->start(); $f->resume(); } } echo "\n";
function me() { global $me; yield 1; try { foreach ($me as $x) echo $x; } catch (Throwable $e) { echo $e->getMessage(), "\n"; } yield 2; } $me = me(); foreach ($me as $v) echo $v, "\n";
--EXPECT--
s in current: 1 | back fiber end [true,2]
s in next: Error Cannot resume an already running generator <  | back fiber end [true,2]
s in send: Error Cannot resume an already running generator <  | back fiber end [true,2]
s in throw: Error Cannot resume an already running generator <  | back fiber end [true,2]
s in valid: true | back fiber end [true,2]
s in key: 0 | back fiber end [true,2]
s in rewind: Exception Cannot rewind a generator that was already run <  | back fiber end [true,2]
s in getReturn: Exception Cannot get return value of a generator that hasn't returned <  | back fiber end [true,2]
s in foreach: Exception Cannot rewind a generator that was already run <  | back fiber end [true,2]
s in self: 1 | back fiber end [true,2]
s out current: 1 | back fiber end [true,2]
s out next: Error Cannot resume an already running generator <  | back fiber end [true,2]
s out send: Error Cannot resume an already running generator <  | back fiber end [true,2]
s out throw: Error Cannot resume an already running generator <  | back fiber end [true,2]
s out valid: true | back fiber end [true,2]
s out key: 0 | back fiber end [true,2]
s out rewind: Exception Cannot rewind a generator that was already run <  | back fiber end [true,2]
s out getReturn: Exception Cannot get return value of a generator that hasn't returned <  | back fiber end [true,2]
s out foreach: Exception Cannot rewind a generator that was already run <  | back fiber end [true,2]
s out self: 1 | back fiber end [true,2]
Error Cannot resume an already running generator
int(2)
1
s throw Cannot resume an already running generator
send Cannot resume an already running generator
back fiber end 
1 s Cannot resume an already running generator
1 s back 3 
1
Cannot rewind a generator that was already run
2

