--TEST--
SPL data structures and iterators
--FILE--
<?php
$a = new ArrayObject([3, 1, 2]);
$a[] = 4;
echo count($a), isset($a[0]) ? "y" : "n", " ", implode(",", $a->getArrayCopy()), "\n";
$s = new SplStack; $s->push(1); $s->push(2); foreach ($s as $v) echo $v; echo "\n";
$h = new SplMinHeap; foreach ([5, 3, 8, 1] as $v) $h->insert($v); while ($h->valid()) echo $h->extract(); echo "\n";
$p = new SplPriorityQueue; $p->insert('a', 1); $p->insert('b', 1); $p->insert('c', 2); while (!$p->isEmpty()) echo $p->extract(); echo "\n";
$o = new SplObjectStorage; $k = new stdClass; $o[$k] = 5; echo $o[$k], count($o), "\n";
foreach (new RecursiveIteratorIterator(new RecursiveArrayIterator([1, [2, [3, 4]], 5])) as $v) echo $v; echo "\n";
foreach (new RecursiveTreeIterator(new RecursiveArrayIterator([1, [2, 3]])) as $line) echo $line, "\n";
function g() { yield 'a' => 1; yield 'a' => 2; }
var_dump(iterator_to_array(g()), iterator_count(g()));
--EXPECT--
4y 3,1,2,4
21
1358
cab
51
12345
|-1
\-Array
  |-2
  \-3
array(1) {
  ["a"]=>
  int(2)
}
int(2)