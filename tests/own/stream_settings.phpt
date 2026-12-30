--TEST--
The settings of a stream and locks on wrapped paths
--FILE--
<?php
$file = tmpfile();
var_dump(stream_supports_lock($file), stream_set_chunk_size($file, 100), stream_set_chunk_size($file, 1), stream_set_write_buffer($file, 0), stream_set_read_buffer($file, 0), stream_set_timeout($file, 1));
var_dump(file_put_contents('php://memory', 'x', LOCK_EX));
--EXPECTF--
bool(true)
int(8192)
int(100)
int(-1)
int(0)
bool(false)

Warning: file_put_contents(): Exclusive locks may only be set for regular files in %s on line %d
bool(false)
