--TEST--
gc_collect_cycles() frees arrays that only refer to each other
--FILE--
<?php
function self_reference() {
    $x = [];
    $x[] = &$x;
}
function each_other() {
    $a = [];
    $b = [];
    $a['b'] = &$b;
    $b['a'] = &$a;
}
self_reference();
var_dump(gc_collect_cycles());
each_other();
var_dump(gc_collect_cycles());
$keep = [];
$keep[] = &$keep;
var_dump(gc_collect_cycles(), count($keep));
unset($keep);
var_dump(gc_collect_cycles());
?>
--EXPECT--
int(1)
int(2)
int(0)
int(1)
int(1)
