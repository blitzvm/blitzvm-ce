--TEST--
Methods of an enum using traits
--FILE--
<?php
trait Base { function hello() { return "hello"; } function bye() { return "bye"; } }
trait Mid { use Base { hello as hi; bye as protected cya; } function callCya() { return $this->cya(); } }
class K { use Mid; }
$k = new K; echo $k->hello(), $k->hi(), $k->callCya(), "\n";
echo implode(",", get_class_methods('K')), "\n";
try { $k->cya(); } catch (Error $e) { echo $e->getMessage(), "\n"; }
class K2 { use Mid { hi as hi2; } }
echo (new K2)->hi2(), "\n";
trait En { function label() { return $this->name; } static function make() { return self::Red; } }
trait En2 { function label() { return "x"; } }
enum Color: string { use En, En2 { En::label insteadof En2; En2::label as other; En::label as lbl; } case Red = 'r'; case Blue = 'b'; }
echo Color::Red->label(), Color::Blue->other(), Color::Red->lbl(), Color::make()->name, "\n";
echo implode(",", get_class_methods('Color')), "\n";
$o = new class { use Base { hello as protected hh; bye as pub; } function t() { return $this->hh(); } };
echo $o->t(), $o->pub(), $o->hello(), "\n";
echo implode(",", get_class_methods($o)), "\n";
--EXPECT--
hellohellobye
callCya,hi,hello,bye
Call to protected method K::cya() from global scope
hello
RedxRedRed
cases,from,tryFrom,lbl,label,make,other
hellobyehello
t,hello,pub,bye

