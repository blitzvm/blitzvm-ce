--TEST--
Reflection: classes, members and invocation
--FILE--
<?php
interface Shape { const SIDES = 0; function area(): float; }
abstract class Base implements Shape {
    protected static int $count = 2;
    public function __construct(public readonly string $label = "x") {}
    public static function make(int ...$n): static { return new static; }
}
/** A square. */
final class Square extends Base {
    const SIDES = 4;
    private array $cache = [];
    public function area(): float { return 1.5; }
    private function secret(?string &$out = null): ?int { return 7; }
}
$r = new ReflectionClass('Square');
echo $r->getName(), ' ', $r->getParentClass()->getName(), "\n";
var_dump($r->isFinal(), $r->getDocComment(), $r->implementsInterface('Shape'));
var_dump($r->getInterfaceNames(), $r->getConstants(), $r->getStaticPropertyValue('count'));
foreach ($r->getMethods() as $m) echo implode(' ', Reflection::getModifierNames($m->getModifiers())), " {$m->class}::{$m->name}\n";
foreach ($r->getProperties() as $p) echo $p->class, ' ', $p->name, ' ', $p->getType(), "\n";
var_dump($r->getMethod('secret')->invoke(new Square), $r->newInstance('hello')->label);
echo $r->getMethod('area')->getPrototype()->class, "\n";
try { new ReflectionClass('Missing'); } catch (ReflectionException $e) { echo $e->getMessage(), "\n"; }
try { $r->name = 'x'; } catch (ReflectionException $e) { echo $e->getMessage(), "\n"; }
--EXPECT--
Square Base
bool(true)
string(16) "/** A square. */"
bool(true)
array(1) {
  [0]=>
  string(5) "Shape"
}
array(1) {
  ["SIDES"]=>
  int(4)
}
int(2)
public Square::area
private Square::secret
public Base::__construct
public static Base::make
Square cache array
Base count int
Base label string
int(7)
string(5) "hello"
Shape
Class "Missing" does not exist
Cannot set read-only property ReflectionClass::$name