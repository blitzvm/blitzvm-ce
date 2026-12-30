--TEST--
A class or function reflected a second time is described as the first time
--FILE--
<?php
function f(int $x = PHP_INT_SIZE) {}
class A { public function m(?self $a = null) {} }
class B extends A {}
for ($i = 0; $i < 2; $i++) {
    foreach (['A', 'B', 'a'] as $class) {
        $method = new ReflectionMethod($class, 'M');
        echo (new ReflectionClass($class))->getName(), ' ', $method->class, '::', $method->name,
            '(', $method->getParameters()[0]->getType(), ") \n";
    }
    $function = new ReflectionFunction('F');
    echo $function->name, ' ', $function->getParameters()[0], "\n";
}
?>
--EXPECT--
A A::m(?A) 
B A::m(?A) 
A A::m(?A) 
f Parameter #0 [ <optional> int $x = PHP_INT_SIZE ]
A A::m(?A) 
B A::m(?A) 
A A::m(?A) 
f Parameter #0 [ <optional> int $x = PHP_INT_SIZE ]
