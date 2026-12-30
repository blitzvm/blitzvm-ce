--TEST--
php://filter with "/resource=" first takes the rest of the URL for filter names, as PHP does
--FILE--
<?php
var_dump(file_get_contents('php://filter/resource=data:,a'));
?>
--EXPECTF--
Warning: file_get_contents(): Unable to locate filter "resource=data:,a" in %s on line %d

Warning: file_get_contents(): Unable to create filter (resource=data:,a) in %s on line %d
string(1) "a"
