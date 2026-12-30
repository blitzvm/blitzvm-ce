--TEST--
Integer and float arithmetic
--FILE--
<?php
var_dump(7 / 2, 7 % -3, intdiv(-7, 2), 0.1 + 0.2, PHP_INT_MAX + 1);
--EXPECT--
float(3.5)
int(1)
int(-3)
float(0.30000000000000004)
float(9.223372036854776E+18)
