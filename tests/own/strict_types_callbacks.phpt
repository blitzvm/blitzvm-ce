--TEST--
A built-in function that another built-in calls gets weakly typed arguments
--FILE--
<?php
declare(strict_types=1);
namespace N {
    function show($use) {
        try { echo json_encode($use()), "\n"; } catch (\TypeError $e) { echo $e->getMessage(), "\n"; }
    }
    show(fn() => array_map('strlen', [1, 22]));
    show(fn() => array_filter([1, 2], 'strlen'));
    show(fn() => call_user_func('strlen', 5));
    show(fn() => \call_user_func('strlen', 5));
    show(fn() => strlen(5));
    show(fn() => array_map(fn($x) => strlen($x), [1]));
}
?>
--EXPECT--
[1,2]
[1,2]
1
strlen(): Argument #1 ($string) must be of type string, int given
strlen(): Argument #1 ($string) must be of type string, int given
strlen(): Argument #1 ($string) must be of type string, int given
