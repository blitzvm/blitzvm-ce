--TEST--
A function that changes the array of a typed property does not copy it
--FILE--
<?php
final class Holder { public array $list; public static array $all; public int $count = 3; public array $found = []; }
function time_of(Holder $h, int $n): array {
    $h->list = range(1, $n);
    Holder::$all = range(1, $n);
    $start = hrtime(true);
    for ($i = 0; $i < 300; $i++) {
        array_push($h->list, $i);
        array_pop($h->list);
        end($h->list);
        next($h->list);
        reset($h->list);
        array_splice($h->list, -1, 1, [1]);
        array_push(Holder::$all, $i);
        array_shift(Holder::$all);
    }
    return [hrtime(true) - $start, count($h->list) - $n, count(Holder::$all) - $n];
}
$h = new Holder;
[, $a, $b] = time_of($h, 1000);
var_dump($a, $b);
// A typed property still refuses what a function would put there
try {
    similar_text('a', 'a', $h->found);
} catch (TypeError $e) {
    echo $e->getMessage(), "\n";
}
var_dump($h->found);
preg_match('/b/', 'abc', $h->found);
var_dump($h->found);
try {
    preg_match('/b/', 'abc', $h->count);
} catch (TypeError $e) {
    echo $e->getMessage(), "\n";
}
var_dump($h->count);
?>
--EXPECT--
int(0)
int(0)
Cannot assign float to reference held by property Holder::$found of type array
array(0) {
}
array(1) {
  [0]=>
  string(1) "b"
}
Cannot assign array to reference held by property Holder::$count of type int
int(3)