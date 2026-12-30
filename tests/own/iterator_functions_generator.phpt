--TEST--
The iterator functions run a generator as a loop does
--FILE--
<?php
function numbers() {
    yield 1;
    throw new Exception('inside');
}
foreach (['iterator_count', 'iterator_to_array'] as $function) {
    try {
        $function(numbers());
    } catch (Exception $e) {
        echo preg_replace('/\S+\.php/', 'F', $e->getTraceAsString()), "\n";
    }
}
function one() { yield 1; }
$g = one();
var_dump(iterator_count($g));
foreach (['iterator_count', 'iterator_to_array'] as $function) {
    try {
        $function($g);
    } catch (Exception $e) {
        echo $e->getMessage(), "\n";
    }
}
?>
--EXPECT--
#0 [internal function]: numbers()
#1 F(8): iterator_count(Object(Generator))
#2 {main}
#0 [internal function]: numbers()
#1 F(8): iterator_to_array(Object(Generator))
#2 {main}
int(1)
Cannot traverse an already closed generator
Cannot traverse an already closed generator