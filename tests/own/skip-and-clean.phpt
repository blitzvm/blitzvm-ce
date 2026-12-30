--TEST--
SKIPIF lets the test run, CLEAN removes its file
--SKIPIF--
<?php
if (PHP_INT_SIZE < 4) echo "skip needs a bigger machine";
--FILE--
<?php
file_put_contents(__DIR__ . '/skip-and-clean.tmp', 'kept');
echo file_get_contents(__DIR__ . '/skip-and-clean.tmp'), "\n";
--CLEAN--
<?php
unlink(__DIR__ . '/skip-and-clean.tmp');
--EXPECT--
kept
