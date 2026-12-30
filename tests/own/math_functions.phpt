--TEST--
rounding, bases, sums and the Mt19937 sequences
--FILE--
<?php
var_dump(round(0.285, 2), round(-1.5), round(1234567.891, -3), intdiv(7, -2), fmod(10, 3), abs(PHP_INT_MIN));
var_dump(base_convert("ff", 16, 2), hexdec("ffffffffffffffffff"), array_sum([1, "2x", "a", 1.5]), array_product(["2", 3]), max('10', '9a'), min(null, -1));
mt_srand(3); echo mt_rand(), " ", mt_rand(1, 100), " ", rand(5, 1), " ", array_rand([1, 2, 3, 4, 5]), " ", implode(",", array_rand(range(1, 10), 7)), "\n";
$s = range(1, 10); shuffle($s); echo implode(",", $s), "\n";
mt_srand(1); echo mt_rand(PHP_INT_MIN, PHP_INT_MAX), "\n";
--EXPECTF--
float(0.29)
float(-2)
float(1235000)
int(-3)
float(1)
float(9.223372036854776E+18)

Notice: Input number is larger than PHP_INT_MAX, precision has been lost in conversion in %s on line 3

Warning: A non-numeric value encountered in %s on line 3

Warning: array_sum(): Addition is not supported on type string in %s on line 3
string(8) "11111111"
float(4.722366482869645E+21)
float(4.5)
int(6)
string(2) "9a"
NULL
1182829493 49 3 2 2,3,4,6,7,8,9
9,3,7,5,2,6,1,4,8,10
9171440914760070181