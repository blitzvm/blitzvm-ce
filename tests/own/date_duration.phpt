--TEST--
Date: Time\Duration
--FILE--
<?php
use Time\Duration;

$a = Duration::fromSeconds(90, 5);
$b = Duration::fromIso8601DurationString('PT1H2M3S');
var_dump($a->sub($b));
echo serialize($b->multiplyBy(2)->divideBy(3)), "\n";
var_dump($a < $b, $a == Duration::fromNanoseconds(90000000005), Duration::compare($b, $a));
foreach (['P1D', 'PT', 'nonsense'] as $text) {
    try {
        Duration::fromIso8601DurationString($text);
    } catch (Time\TimeException $e) {
        echo $e->getMessage(), "\n";
    }
}
?>
--EXPECT--
object(Time\Duration)#3 (3) {
  ["seconds"]=>
  int(3632)
  ["nanoseconds"]=>
  int(999999995)
  ["negative"]=>
  bool(true)
}
O:13:"Time\Duration":3:{s:7:"seconds";i:2482;s:11:"nanoseconds";i:0;s:8:"negative";b:0;}
bool(true)
bool(true)
int(1)
The ISO 8601 duration string may only contain the time (T) aspect
The ISO 8601 duration string could not be parsed
The ISO 8601 duration string could not be parsed
