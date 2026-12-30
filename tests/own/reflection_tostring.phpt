--TEST--
Reflection: __toString formats and parameters
--FILE--
<?php
namespace N;
const LIMIT = 5;
enum Color: string { case Red = 'r'; case Green = 'g'; }
class A { const K = 1;
    function f(int|string|Foo|null $a, ?self $b, iterable $c, $d = [1, 'k' => null], $e = LIMIT, $f = A::K + 1, Color $g = Color::Red, $h = new \stdClass, ...$rest): static {}
}
echo new \ReflectionMethod(A::class, 'f');
$n = 1;
$closure = function (int &$x = 3) use ($n) { static $calls = 0; };
$r = new \ReflectionFunction($closure);
var_dump($r->getStaticVariables(), $r->getNumberOfParameters(), $r->getNumberOfRequiredParameters());
echo new \ReflectionEnum(Color::class);
foreach ((new \ReflectionEnum(Color::class))->getCases() as $case) echo $case->getName(), '=', $case->getBackingValue(), "\n";
$p = new \ReflectionParameter([A::class, 'f'], 'e');
echo $p, "\n", $p->getDefaultValueConstantName(), "\n", $p->getDefaultValue(), "\n";
--EXPECTF--
Method [ <user> public method f ] {
  @@ %s 6 - 6

  - Parameters [9] {
    Parameter #0 [ <required> N\Foo|string|int|null $a ]
    Parameter #1 [ <required> ?N\A $b ]
    Parameter #2 [ <required> Traversable|array $c ]
    Parameter #3 [ <optional> $d = [0 => 1, 'k' => NULL] ]
    Parameter #4 [ <optional> $e = N\LIMIT ]
    Parameter #5 [ <optional> $f = \N\A::K + 1 ]
    Parameter #6 [ <optional> N\Color $g = \N\Color::Red ]
    Parameter #7 [ <optional> $h = new \stdClass() ]
    Parameter #8 [ <optional> ...$rest ]
  }
  - Return [ static ]
}
array(2) {
  ["n"]=>
  int(1)
  ["calls"]=>
  int(0)
}
int(1)
int(0)
Enum [ <user> enum N\Color: string implements UnitEnum, BackedEnum ] {
  @@ %s 4-4

  - Enum cases [2] {
    Case Red = r
    Case Green = g
  }

  - Constants [0] {
  }

  - Static properties [0] {
  }

  - Static methods [3] {
    Method [ <internal, prototype UnitEnum> static public method cases ] {

      - Parameters [0] {
      }
      - Return [ array ]
    }

    Method [ <internal, prototype BackedEnum> static public method from ] {

      - Parameters [1] {
        Parameter #0 [ <required> string|int $value ]
      }
      - Return [ static ]
    }

    Method [ <internal, prototype BackedEnum> static public method tryFrom ] {

      - Parameters [1] {
        Parameter #0 [ <required> string|int $value ]
      }
      - Return [ ?static ]
    }
  }

  - Properties [2] {
    Property [ public protected(set) readonly string $name ]
    Property [ public protected(set) readonly string $value ]
  }

  - Methods [0] {
  }
}
Red=r
Green=g
Parameter #4 [ <optional> $e = N\LIMIT ]
N\LIMIT
5