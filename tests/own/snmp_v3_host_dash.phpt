--TEST--
SNMP version 3: a host starting with a dash is a host, not an option of net-snmp
--EXTENSIONS--
snmp
--FILE--
<?php
$log = __DIR__ . '/snmp_v3_host_dash.log';
var_dump(@snmp3_get("-Lf$log", 'user', 'noAuthNoPriv', '', '', '', '', '.1.3.6.1.2.1.1.1.0', 1000, 0));
var_dump(file_exists($log));
?>
--CLEAN--
<?php
@unlink(__DIR__ . '/snmp_v3_host_dash.log');
?>
--EXPECT--
bool(false)
bool(false)
