--TEST--
fileinfo: a database of a program that says too much, or counts too far
--EXTENSIONS--
fileinfo
--FILE--
<?php
$file = __DIR__ . '/ext_fileinfo_magic_limits.magic';

// Offsets are kept in 32 bits.
file_put_contents($file, "0 byte x start\n>&0x7fffffffffffffff byte x far\n");
var_dump((new finfo(FILEINFO_NONE, $file))->buffer("abc"));

// A string that is shown is cut to 511 bytes.
file_put_contents($file, "0 search/2/b a %s\n");
var_dump(strlen((new finfo(FILEINFO_NONE, $file))->buffer("\x01" . str_repeat("a", 100000))));

// An entry that uses itself twice at every byte would be tried 2^40 times;
// the answer may not pass a megabyte.
file_put_contents($file, "0 byte x\n>0 use twice\n0 name twice\n>0 byte !0 %1000d\n>>1 use twice\n>>1 use twice\n");
var_dump((new finfo(FILEINFO_NONE, $file))->buffer(str_repeat("a", 40)));
?>
--CLEAN--
<?php
@unlink(__DIR__ . '/ext_fileinfo_magic_limits.magic');
?>
--EXPECTF--
string(9) "start far"
int(511)

Warning: finfo::buffer(): Failed identify data 0:Output buffer space exceeded %d+%d in %s on line %d
bool(false)
