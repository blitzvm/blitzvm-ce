--TEST--
odbc_execute(): the file a quoted value names is not held as a whole
--EXTENSIONS--
odbc
--SKIPIF--
<?php
if (!@odbc_connect('Driver=SQLite3;Database=:memory:', '', '')) die('skip no SQLite ODBC driver');
if (!@file_exists('/proc/self/status')) die('skip needs /proc to tell the memory used');
?>
--FILE--
<?php
function peak(): int {
    preg_match('/VmHWM:\s+(\d+)/', file_get_contents('/proc/self/status'), $m);
    return (int) $m[1];
}
$file = __DIR__ . '/odbc_execute_file.data';
$handle = fopen($file, 'w');
ftruncate($handle, 200 << 20);
fclose($handle);
$c = odbc_connect('Driver=SQLite3;Database=:memory:', '', '');
odbc_exec($c, 'CREATE TABLE t(v TEXT)');
$s = odbc_prepare($c, 'INSERT INTO t VALUES(?)');
$before = peak();
// The SQLite driver takes only the first piece of a value whose length it was
// not told, and says so of the next.
@odbc_execute($s, ["'$file'"]);
var_dump(peak() - $before < 100 * 1024);
ini_set('open_basedir', __DIR__);
var_dump(odbc_execute($s, ["'/etc/hostname'"]));
var_dump(odbc_execute($s, ["'/etc/hostname\0'"]));
?>
--CLEAN--
<?php @unlink(__DIR__ . '/odbc_execute_file.data'); ?>
--EXPECTF--
bool(true)

Warning: odbc_execute(): open_basedir restriction in effect. File(/etc/hostname) is not within the allowed path(s): (%s) in %s on line %d
bool(false)
bool(false)
