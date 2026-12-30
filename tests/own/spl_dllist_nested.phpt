--TEST--
foreach over one SplDoublyLinkedList can nest
--FILE--
<?php
$stack = new SplStack;
$stack[] = 1;
$stack[] = 2;
foreach ($stack as $a) {
    foreach ($stack as $b) {
        echo "$a$b ";
    }
}
echo "\n";
$queue = new class extends SplQueue {
    public function current(): mixed { return 'not asked'; }
};
$queue[] = 'a';
$queue[] = 'b';
$queue->setIteratorMode(SplDoublyLinkedList::IT_MODE_DELETE);
foreach ($queue as $key => $value) {
    echo "$key $value ", count($queue), "\n";
}
var_dump(count($queue), iterator_count(new SplStack));
?>
--EXPECT--
22 21 12 11 
0 not asked 2
0 not asked 1
int(0)
int(0)
