--TEST--
The functions PHP compiles to instructions have no frame in a trace
--FILE--
<?php
namespace {
    function t($label, $call) {
        try {
            $call();
            echo "$label: none\n";
        } catch (\Throwable $e) {
            preg_match_all('/^#\d+ .*?: (?!\{closure)([\w\\>-]+)\(/m', $e->getTraceAsString(), $names);
            echo "$label: ", implode(' ', $names[1]), "\n";
        }
    }
    class C implements Countable {
        function count(): int { throw new Exception('in count'); }
        function __toString(): string { throw new Exception('in toString'); }
    }
    t('strlen', fn() => strlen([]));
    t('strlen()', fn() => strlen());
    t('count', fn() => count(null));
    t('sizeof', fn() => sizeof(null));
    t('count two', fn() => count([], 5));
    t('strval', fn() => strval(new stdClass));
    t('intval two', fn() => intval('1', []));
    t('get_class', fn() => get_class(1));
    t('get_class()', fn() => get_class());
    t('get_called_class', fn() => get_called_class());
    t('array_key_exists', fn() => array_key_exists([], []));
    t('sprintf', fn() => sprintf('%s %%', new stdClass));
    t('printf', fn() => printf('%d %s', 1, new stdClass));
    t('sprintf padded', fn() => sprintf('%5s', new stdClass));
    t('unpacked', fn() => count(...[null]));
    t('named', fn() => count(value: null));
    t('dynamic', function () { $f = 'count'; $f(null); });
    t('call_user_func', fn() => call_user_func('count', null));
    t('in_array', fn() => in_array(1, null));
    t('Countable', fn() => count(new C));
    t('__toString', fn() => strval(new C));
}
namespace N {
    use function strlen as length;
    \t('unqualified', fn() => count(null));
    \t('qualified', fn() => \count(null));
    \t('imported', fn() => length([]));
}
?>
--EXPECT--
strlen: t
strlen(): strlen t
count: t
sizeof: t
count two: count t
strval: t
intval two: intval t
get_class: t
get_class(): t
get_called_class: t
array_key_exists: t
sprintf: t
printf: t
sprintf padded: sprintf t
unpacked: count t
named: count t
dynamic: count t
call_user_func: count t
in_array: in_array t
Countable: C->count t
__toString: C->__toString t
unqualified: count t
qualified: t
imported: t