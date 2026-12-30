--TEST--
pdo_odbc: an output parameter of a length no buffer can have ends at memory_limit
--EXTENSIONS--
pdo_odbc
--SKIPIF--
<?php
try { new PDO('odbc:Driver=SQLite3;Database=:memory:'); } catch (PDOException $e) { die('skip no SQLite ODBC driver'); }
?>
--INI--
memory_limit=64M
--FILE--
<?php
$db = new PDO('odbc:Driver=SQLite3;Database=:memory:');
$s = $db->prepare('SELECT ?');
$v = 'x';
$s->bindParam(1, $v, PDO::PARAM_STR | PDO::PARAM_INPUT_OUTPUT, PHP_INT_MAX);
$s->execute();
echo "not reached\n";
?>
--EXPECTF--
Fatal error: Allowed memory size of 67108864 bytes exhausted%s(tried to allocate %d bytes) in %s on line %d
