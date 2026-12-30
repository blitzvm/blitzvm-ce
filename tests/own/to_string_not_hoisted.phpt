--TEST--
A class with __toString is not declared before the script reaches it
--FILE--
<?php
echo (int)class_exists('A', false), (int)class_exists('I', false), "\n";
class A { function __toString(): string { return ""; } }
interface I { function __toString(): string; }
echo (int)class_exists('A', false), "\n";
--EXPECT--
00
1
