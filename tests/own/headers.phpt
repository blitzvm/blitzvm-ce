--TEST--
header() keeps the response code and warns once output has started
--FILE--
<?php
header('Location: /elsewhere');
var_dump(http_response_code(), headers_list(), headers_sent());
header('X: 1');
--EXPECTF--
int(302)
array(0) {
}
bool(false)

Warning: Cannot modify header information - headers already sent by (output started at %s:3) in %s on line 4
