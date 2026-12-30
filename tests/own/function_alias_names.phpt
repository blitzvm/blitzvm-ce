--TEST--
A function known by two names reports the one it was called by
--FILE--
<?php
$closed = fopen('php://memory', 'r+');
fclose($closed);
$calls = [
    'socket_set_timeout' => [1, 2],
    'socket_get_status' => [$closed],
    'socket_set_blocking' => [$closed, true],
    'set_file_buffer' => [$closed, 1],
    'key_exists' => [[], []],
    'array_key_exists' => [new stdClass, []],
];
error_reporting(E_ALL & ~E_DEPRECATED);
foreach ($calls as $name => $arguments) {
    try {
        $name(...$arguments);
    } catch (TypeError $e) {
        echo $e->getMessage(), "\n";
    }
}
try {
    array_key_exists([], []);
} catch (TypeError $e) {
    echo $e->getMessage(), "\n";
}
?>
--EXPECT--
socket_set_timeout(): Argument #1 ($stream) must be of type resource, int given
socket_get_status(): Argument #1 ($stream) must be an open stream resource
socket_set_blocking(): Argument #1 ($stream) must be an open stream resource
set_file_buffer(): Argument #1 ($stream) must be an open stream resource
key_exists(): Argument #1 ($key) must be a valid array offset type
array_key_exists(): Argument #1 ($key) must be a valid array offset type
Cannot access offset of type array on array