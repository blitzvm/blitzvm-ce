--TEST--
memory_get_usage falls when values are freed; literal arrays are not counted by the cycle collector
--FILE--
<?php
$map = new WeakMap;
$before = memory_get_usage();
$keep = [];
for ($i = 0; $i < 5000; $i++) {
    $o = new stdClass;
    $keep[] = $o;
    $map[$o] = $i;
}
var_dump(memory_get_usage() - $before > 256 * 1024);
var_dump(memory_get_peak_usage() >= memory_get_usage());
$keep = [];
var_dump(count($map), memory_get_usage() - $before < 1024 * 1024);

class Node { public $self; public $data; }
function make() { $n = new Node; $n->self = $n; $n->data = [1, 2, [3]]; }
gc_collect_cycles();
make();
var_dump(gc_collect_cycles());
?>
--EXPECT--
bool(true)
bool(true)
int(1)
bool(true)
int(1)
