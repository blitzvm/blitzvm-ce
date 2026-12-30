--TEST--
A foreach over an iterator takes an object number while it runs
--FILE--
<?php
function &values() { $x = 1; yield $x; }
function ids() {
    $made = [];
    for ($i = 0; $i < 3; $i++) {
        $made[] = new stdClass;
    }
    echo implode(",", array_map('spl_object_id', $made)), "\n";
}
foreach (values() as &$value) {
    ids();
}
ids();
?>
--EXPECT--
3,4,5
2,1,5
