--TEST--
http streams: a refused connection, the last response headers, openssl_x509_parse
--FILE--
<?php
var_dump(file_get_contents('http://127.0.0.1:1/x'));
var_dump(http_get_last_response_headers(), openssl_x509_parse('not a certificate'));
?>
--EXPECTF--
Warning: file_get_contents(): Failed to open stream: Connection refused in %s on line %d
bool(false)
NULL
bool(false)
