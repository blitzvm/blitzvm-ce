--TEST--
odbc_setoption() refuses options that are addresses or enlarge a rowset
--EXTENSIONS--
odbc
--SKIPIF--
<?php
if (!@odbc_connect('Driver=SQLite3;Database=:memory:', '', '')) die('skip no SQLite ODBC driver');
?>
--FILE--
<?php
$c = odbc_connect('Driver=SQLite3;Database=:memory:', '', '');
$r = odbc_exec($c, 'SELECT 1 UNION SELECT 2');
foreach ([16, 17, 19, 20, 21, 22, 23, 24, 25, 26, 29, 10010, 0x10019] as $option) {
    if (@odbc_setoption($r, 2, $option, 4096)) echo "statement took $option\n";
}
foreach ([16, 25, 105, 106, 109, 111, 1207] as $option) {
    if (@odbc_setoption($c, 1, $option, 4096)) echo "connection took $option\n";
}
var_dump(odbc_setoption($r, 2, 27, 100));
var_dump(odbc_setoption($r, 2, 9, 0));
var_dump(odbc_setoption($c, 1, 27, 2));
var_dump(odbc_setoption($r, 2, 27, 1), odbc_setoption($r, 2, 0, 30));
while ($row = odbc_fetch_array($r)) echo implode(',', $row), "\n";
?>
--EXPECTF--
Warning: odbc_setoption(): SQL error: Failed to fetch error message, SQL state HY000 in SetStmtOption in %s on line %d
bool(false)

Warning: odbc_setoption(): SQL error: Failed to fetch error message, SQL state HY000 in SetStmtOption in %s on line %d
bool(false)

Warning: odbc_setoption(): SQL error: Failed to fetch error message, SQL state HY000 in SetConnectOption in %s on line %d
bool(false)
bool(true)
bool(true)
1
2
