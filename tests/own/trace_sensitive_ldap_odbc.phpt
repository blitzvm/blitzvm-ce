--TEST--
traces hide the passwords of ldap_bind() and odbc_connect()
--EXTENSIONS--
ldap
odbc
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
    shown('ldap_bind', $e->getTrace());
    shown('odbc_connect', $e->getTrace());
    return true;
});
ldap_bind(ldap_connect('ldap://127.0.0.1:1'), 'cn=admin', 's3cret');
odbc_connect('Driver=no-such-driver', 'admin', 's3cret');
?>
--EXPECT--
ldap_bind: LDAP\Connection, string, SensitiveParameterValue
odbc_connect: string, string, SensitiveParameterValue
