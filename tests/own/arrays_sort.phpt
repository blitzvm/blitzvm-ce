--TEST--
sort flags, stability, natural order, multisort
--FILE--
<?php
$a = [5, "10", 3, "abc", true, null, 2.5, "1e1"];
sort($a); var_export($a); echo "\n";
rsort($a); var_export($a); echo "\n";
$n = ["img12", "img10", "IMG2", "img1", "01", "1", " 2"];
natsort($n); var_export($n); natcasesort($n); var_export($n); echo "\n";
$u = range(1, 40); usort($u, fn($a, $b) => $a % 7 <=> $b % 7); echo implode(",", $u), "\n";
$d1 = [3, 1, 2, 3]; $d2 = ['x', 'y', 'z', 'w']; $desc = SORT_DESC;
array_multisort($d1, $desc, $d2); echo implode($d1), implode($d2), "\n";
--EXPECT--
array (
  0 => NULL,
  1 => 3,
  2 => 5,
  3 => '10',
  4 => 'abc',
  5 => true,
  6 => 2.5,
  7 => '1e1',
)
array (
  0 => 'abc',
  1 => '10',
  2 => 5,
  3 => 3,
  4 => true,
  5 => '1e1',
  6 => 2.5,
  7 => NULL,
)
array (
  4 => '01',
  5 => '1',
  6 => ' 2',
  2 => 'IMG2',
  3 => 'img1',
  1 => 'img10',
  0 => 'img12',
)array (
  4 => '01',
  5 => '1',
  6 => ' 2',
  3 => 'img1',
  2 => 'IMG2',
  1 => 'img10',
  0 => 'img12',
)
7,14,21,28,35,1,8,15,22,29,36,2,9,16,23,30,37,3,10,17,24,31,38,4,11,18,25,32,39,5,12,19,26,33,40,6,13,20,27,34
3321wxzy