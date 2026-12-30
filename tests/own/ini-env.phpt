--TEST--
INI and ENV sections
--INI--
precision=4
--ENV--
BLITZ_NAME=value
--FILE--
<?php
echo ini_get('precision'), " ", 1 / 3, " ", getenv('BLITZ_NAME'), "\n";
--EXPECT--
4 0.3333 value
