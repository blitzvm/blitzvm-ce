--TEST--
slicing, pointers, stacks, set operations, walking
--FILE--
<?php
$x = ['a' => 1, 'b' => [2, 3], 5 => 4, 6 => 7];
var_export([array_slice($x, 1, 2), array_splice($x, 1, 1, 'new'), $x, array_merge_recursive(['b' => [1]], ['b' => 3]),
    array_chunk(['p' => 1, 'q' => 2, 'r' => 3], 2), array_unique([3, "3", 1, 3]), array_column([['id' => 1, 'n' => 'x']], 'n', 'id')]);
$p = [1, 2, 3];
echo "\n", next($p), key($p), end($p), prev($p), reset($p), current($p), array_shift($p), array_unshift($p, 9), array_pop($p), "\n";
$neg = [-3 => 1]; array_pop($neg); array_push($neg, 2); var_export($neg); echo "\n";
var_export([array_diff_uassoc(['a' => 1, 'b' => 2, 'c' => 3], ['A' => 1, 'b' => 3], 'strcasecmp'), array_uintersect(["a", "B", "c"], ["b", "A"], 'strcasecmp')]);
$w = ['a' => 1, 'b' => [2, 3]]; array_walk_recursive($w, function (&$v, $k, $m) { $v *= $m; }, 10); var_export($w);
foreach ([fn() => range(1, 2, 0), fn() => range(1, 2, -1), fn() => array_combine([1], []), fn() => array_udiff([1])] as $f) {
    try { $f(); } catch (Throwable $e) { echo "\n", get_class($e), ": ", $e->getMessage(); }
}
echo "\n"; var_export([range("a", "e", 2), range("5", "1"), range(0, 1, 0.25)]);
--EXPECT--
array (
  0 => 
  array (
    'b' => 
    array (
      0 => 2,
      1 => 3,
    ),
    0 => 4,
  ),
  1 => 
  array (
    'b' => 
    array (
      0 => 2,
      1 => 3,
    ),
  ),
  2 => 
  array (
    'a' => 1,
    0 => 'new',
    1 => 4,
    2 => 7,
  ),
  3 => 
  array (
    'b' => 
    array (
      0 => 1,
      1 => 3,
    ),
  ),
  4 => 
  array (
    0 => 
    array (
      0 => 1,
      1 => 2,
    ),
    1 => 
    array (
      0 => 3,
    ),
  ),
  5 => 
  array (
    0 => 3,
    2 => 1,
  ),
  6 => 
  array (
    1 => 'x',
  ),
)
213211133
array (
  -3 => 2,
)
array (
  0 => 
  array (
    'b' => 2,
    'c' => 3,
  ),
  1 => 
  array (
    0 => 'a',
    1 => 'B',
  ),
)array (
  'a' => 10,
  'b' => 
  array (
    0 => 20,
    1 => 30,
  ),
)
ValueError: range(): Argument #3 ($step) cannot be 0
ValueError: range(): Argument #3 ($step) must be greater than 0 for increasing ranges
ValueError: array_combine(): Argument #1 ($keys) and argument #2 ($values) must have the same number of elements
ArgumentCountError: array_udiff() expects at least 2 arguments, 1 given
array (
  0 => 
  array (
    0 => 'a',
    1 => 'c',
    2 => 'e',
  ),
  1 => 
  array (
    0 => '5',
    1 => '4',
    2 => '3',
    3 => '2',
    4 => '1',
  ),
  2 => 
  array (
    0 => 0.0,
    1 => 0.25,
    2 => 0.5,
    3 => 0.75,
    4 => 1.0,
  ),
)