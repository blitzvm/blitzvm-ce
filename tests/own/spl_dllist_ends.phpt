--TEST--
SplDoublyLinkedList: walks stand on elements, offsets follow the direction
--FILE--
<?php
function all($l) { return implode(',', $l->__serialize()[1]); }
function mk($class = 'SplDoublyLinkedList', $n = 5) { $l = new $class; for ($i = 1; $i <= $n; $i++) $l[] = $i; return $l; }
function at($l) { echo var_export($l->valid(), true), ' ', var_export($l->current(), true), ' ', $l->key(), ' [', all($l), "]\n"; }

foreach ([0, 1, 2, 3] as $mode) {
    $l = mk(); $l->setIteratorMode($mode);
    foreach ($l as $k => $v) echo "$k:$v ";
    echo '| ', all($l), "\n";
}
$l = mk(); at($l);
$l->rewind(); $l->next(); $l->next();
$l->unshift(0); at($l);
$l->next(); at($l);
$l->offsetUnset(4); at($l);
$l->next(); at($l);
$l = mk(); $l->rewind(); $l->shift(); at($l); $l->next(); at($l);
$l = mk(); $l->setIteratorMode(1); $l->rewind(); $l->prev(); at($l);
$l = mk(); foreach ($l as $k => $v) { echo "$k:$v "; unset($l[$k]); } echo '| ', all($l), "\n";
$l = mk(); foreach ($l as $v) { echo $v; if ($v < 4) $l[] = $v + 5; } echo "\n";
$s = mk('SplStack'); echo $s[0], $s->offsetGet(4), ' '; $s[0] = 'a'; unset($s[1]); $s->add(1, 'b'); $s->add(5, 'c'); echo all($s), "\n";
$c = clone mk(); at($c);
try { mk()->offsetExists('x'); } catch (TypeError $e) { echo $e->getMessage(), "\n"; }
try { mk()->offsetSet([], 1); } catch (TypeError $e) { echo $e->getMessage(), "\n"; }
echo mk()[null], "\n";

$q = new class extends SplQueue {
    public function push(mixed $value): void { echo 'push '; parent::push($value); }
    public function shift(): mixed { echo 'shift '; return parent::shift(); }
    public function count(): int { return 0; }
};
$q->enqueue(1); echo $q->dequeue(), ' ', var_export($q->isEmpty(), true), "\n";

$q = new SplQueue; $o = new stdClass; $q[] = $o; $q[] = $o;
echo $q->serialize(), "\n";
$n = new SplQueue; $n->unserialize($q->serialize()); var_dump($n[0] === $n[1]);

class D { public $l; function __construct(public $n) {} function __destruct() { echo "d{$this->n} "; } }
$l = new SplQueue; foreach ([1, 2, 3] as $i) $l[] = new D($i); echo 'unset '; unset($l); echo "\n";
$l = new SplQueue; foreach ([1, 2, 3, 4, 5] as $i) $l[] = new D($i);
echo 'shift '; $l->shift(); echo 'pop '; $l->pop(); echo 'set '; $l[0] = 0; echo 'unset '; unset($l[1]); echo "end\n";
unset($l); echo "\n";
gc_collect_cycles();
$l = new SplQueue; $o = new D('cycle'); $o->l = $l; $l[] = $o; unset($l, $o);
echo 'collect '; echo gc_collect_cycles(), "\n";
$l = new SplQueue; $o = new D('kept'); $o->l = $l; $l[] = $o; unset($o);
echo gc_collect_cycles(), ' ', count($l), ' ';
?>
--EXPECTF--
0:1 1:2 2:3 3:4 4:5 | 1,2,3,4,5
0:1 0:2 0:3 0:4 0:5 | 
4:5 3:4 2:3 1:2 0:1 | 1,2,3,4,5
4:5 3:4 2:3 1:2 0:1 | 
false NULL 0 [1,2,3,4,5]
true 3 2 [0,1,2,3,4,5]
true 4 3 [0,1,2,3,4,5]
false NULL 3 [0,1,2,3,5]
false NULL 3 [0,1,2,3,5]
true NULL 0 [2,3,4,5]
false NULL 1 [2,3,4,5]
false NULL -1 [1,2,3,4]
0:1 | 2,3,4,5
12345678
51 1,2,b,3,a,c
true 1 0 [1,2,3,4,5]
SplDoublyLinkedList::offsetExists(): Argument #1 ($index) must be of type int, string given
SplDoublyLinkedList::offsetSet(): Argument #1 ($index) must be of type ?int, array given

Deprecated: SplDoublyLinkedList::offsetGet(): Passing null to parameter #1 ($index) of type int is deprecated in %s on line 25
1
1 true
i:4;:O:8:"stdClass":0:{}:r:2;
bool(true)
unset d3 d2 d1 
shift d1 pop d5 set d2 unset d3 end
d4 
collect dcycle 2
0 1 dkept