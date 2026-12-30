--TEST--
The functions built-in classes call for themselves are not found
--FILE--
<?php
$listed = get_defined_functions()['internal'];
var_dump(count(preg_grep('/^__|\\\\internal\\\\/i', $listed)));
foreach (['Reflection\\Internal\\class_info', '\\reflection\\internal\\METHODS', '__spl_offset_get', '__construct'] as $name) {
    var_dump(function_exists($name), is_callable($name));
    try {
        new ReflectionFunction($name);
    } catch (ReflectionException $e) {
        echo $e->getMessage(), "\n";
    }
}
// The classes still call them.
var_dump((new ReflectionClass('ArrayObject'))->getName());
function __mine() {}
var_dump(function_exists('__mine'), is_callable('__mine'));
?>
--EXPECT--
int(0)
bool(false)
bool(false)
Function Reflection\Internal\class_info() does not exist
bool(false)
bool(false)
Function \reflection\internal\METHODS() does not exist
bool(false)
bool(false)
Function __spl_offset_get() does not exist
bool(false)
bool(false)
Function __construct() does not exist
string(11) "ArrayObject"
bool(true)
bool(true)
