--TEST--
A field of a DateInterval holds a number, whatever is written
--FILE--
<?php
$interval = new DateInterval('PT1S');
$interval->f = 0;
$interval->h = "3";
$interval->d = 1.7;
$interval->invert = true;
var_dump($interval->f, $interval->h, $interval->d, $interval->invert);
?>
--EXPECT--
float(0)
int(3)
int(1)
int(1)
