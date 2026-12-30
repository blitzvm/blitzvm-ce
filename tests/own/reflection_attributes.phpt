--TEST--
Reflection: attributes, references, constants and generators
--FILE--
<?php
#[Attribute(Attribute::TARGET_CLASS | Attribute::IS_REPEATABLE)]
class Tag { public function __construct(public string $name, public int $level = 0) {} }
#[Tag('a'), Tag('b', level: 2)]
class Subject { #[Tag('c')] public $p; }
foreach ((new ReflectionClass('Subject'))->getAttributes() as $a) {
    echo $a->getName(), ' ', $a->getTarget(), ' ', (int) $a->isRepeated(), "\n";
    var_dump($a->getArguments(), $a->newInstance());
}
try { (new ReflectionProperty('Subject', 'p'))->getAttributes()[0]->newInstance(); } catch (Error $e) { echo $e->getMessage(), "\n"; }
$x = 1;
$array = [&$x, 2];
var_dump(ReflectionReference::fromArrayElement($array, 0) !== null, ReflectionReference::fromArrayElement($array, 1));
define('MINE', [1]);
$c = new ReflectionConstant('MINE');
echo $c, $c->getShortName(), "\n";
function gen() { yield 1; }
$g = gen();
$g->current();
$rg = new ReflectionGenerator($g);
echo $rg->getFunction()->getName(), ' ', $rg->getExecutingLine(), "\n";
--EXPECT--
Tag 1 1
array(1) {
  [0]=>
  string(1) "a"
}
object(Tag)#1 (2) {
  ["name"]=>
  string(1) "a"
  ["level"]=>
  int(0)
}
Tag 1 1
array(2) {
  [0]=>
  string(1) "b"
  ["level"]=>
  int(2)
}
object(Tag)#1 (2) {
  ["name"]=>
  string(1) "b"
  ["level"]=>
  int(2)
}
Attribute "Tag" cannot target property (allowed targets: class)
bool(true)
NULL
Constant [ array MINE ] { Array }
MINE
gen 17