--TEST--
phpinfo() words the settings of odbc as ext/odbc does
--EXTENSIONS--
odbc
--INI--
odbc.defaultlrl=100
odbc.defaultbinmode=0
--FILE--
<?php
ini_set('odbc.defaultlrl', '0');
(new ReflectionExtension('odbc'))->info();
?>
--EXPECTF--
%Aodbc.default_cursortype => Static cursor => Static cursor
odbc.defaultbinmode => passthru => passthru
odbc.defaultlrl => Passthru => return up to 100 bytes
odbc.max_links => Unlimited => Unlimited
odbc.max_persistent => Unlimited => Unlimited%A
