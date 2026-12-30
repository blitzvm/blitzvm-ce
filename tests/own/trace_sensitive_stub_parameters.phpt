--TEST--
traces hide the arguments PHP's stubs mark #[\SensitiveParameter]
--EXTENSIONS--
openssl
uri
--INI--
zend.exception_ignore_args=0
--FILE--
<?php
function shown(string $function, array $trace): void {
    foreach ($trace as $frame) {
        if (($frame['function'] ?? '') === $function) {
            echo $function, ': ', implode(', ', array_map('get_debug_type', $frame['args'])), "\n";
        }
    }
}
set_error_handler(function () {
    $e = new Exception;
    shown('openssl_encrypt', $e->getTrace());
    return true;
});
openssl_encrypt('s3cret', 'no-such-cipher', 's3cret');
try {
    Uri\Rfc3986\Uri::parse('https://example.com')->withUserInfo('a b');
} catch (Exception $e) {
    shown('withUserInfo', $e->getTrace());
}
?>
--EXPECT--
openssl_encrypt: SensitiveParameterValue, string, SensitiveParameterValue
withUserInfo: SensitiveParameterValue
