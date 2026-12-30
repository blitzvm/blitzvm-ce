--TEST--
Date: comparison
--FILE--
<?php
set_error_handler(function($n, $m) { echo "E$n: $m\n"; return true; });
$d = new DateTimeImmutable("2024-01-01"); $e = new DateTimeImmutable("2024-06-01");
var_dump($d < $e, $e > $d, $d <=> $e, $e <=> $d, $d == $e, $d <= $d, max($d, $e) == $e, min($d, $e) == $d);
$u = [$e, $d]; usort($u, fn($x, $y) => $x <=> $y); echo $u[0]->format("m"), "\n";
$s = [$e, $d]; sort($s); echo $s[0]->format("m"), "\n";
$a = new DateTime("2024-01-01 12:00", new DateTimeZone("UTC"));
$b = new DateTime("2024-01-01 13:00", new DateTimeZone("+01:00"));
var_dump($a == $b, $a < $b, $a <=> $b);
$c = new DateTime("2024-01-01 12:00:00.5", new DateTimeZone("UTC"));
var_dump($a < $c, $c > $a, $a == $c);
var_dump(new DateTime("2024-01-01") == new DateTimeImmutable("2024-01-01"));
var_dump(new DateTimeZone("UTC") == new DateTimeZone("UTC"), new DateTimeZone("UTC") == new DateTimeZone("Europe/Paris"));
$i = new DateInterval("P1D"); $j = new DateInterval("P1D");
var_dump($i == $j);
var_dump($i < $j);
var_dump($d == new stdClass, $d <=> new stdClass, new stdClass == 1, new stdClass <=> 1.5);
--EXPECT--
bool(true)
bool(true)
int(-1)
int(1)
bool(false)
bool(true)
bool(true)
bool(true)
01
01
bool(true)
bool(false)
int(0)
bool(true)
bool(true)
bool(false)
bool(true)
bool(true)
bool(false)
E2: Cannot compare DateInterval objects
bool(false)
E2: Cannot compare DateInterval objects
bool(false)
E8: Object of class stdClass could not be converted to int
E8: Object of class stdClass could not be converted to float
bool(false)
int(1)
bool(true)
int(-1)
