--TEST--
A SimpleXMLElement whose constructor did not run
--EXTENSIONS--
simplexml
--FILE--
<?php
class S extends SimpleXMLElement {}
$o = (new ReflectionClass('S'))->newInstanceWithoutConstructor();
$uses = [
    'isset' => fn() => isset($o->a),
    'empty' => fn() => empty($o->a),
    'isset []' => fn() => isset($o['a']),
    'bool' => fn() => (bool) $o,
    'if' => fn() => $o ? 1 : 2,
    'json' => fn() => json_encode($o),
    'array' => fn() => (array) $o,
    'vars' => fn() => get_object_vars($o),
    'export' => fn() => var_export($o, true),
    'string' => fn() => (string) $o,
    'int' => fn() => (int) $o,
];
foreach ($uses as $name => $use) {
    echo "$name: ";
    try {
        var_dump($use());
    } catch (Error $e) {
        echo $e->getMessage(), "\n";
    }
}
?>
--EXPECT--
isset: SimpleXMLElement is not properly initialized
empty: SimpleXMLElement is not properly initialized
isset []: SimpleXMLElement is not properly initialized
bool: SimpleXMLElement is not properly initialized
if: SimpleXMLElement is not properly initialized
json: SimpleXMLElement is not properly initialized
array: SimpleXMLElement is not properly initialized
vars: SimpleXMLElement is not properly initialized
export: SimpleXMLElement is not properly initialized
string: string(0) ""
int: int(0)
