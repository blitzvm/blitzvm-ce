--TEST--
Files and streams: open, read, write, seek, close
--FILE--
<?php
set_error_handler(function ($no, $message) { echo $message, "\n"; });
$name = 'file_basic.tmp';
var_dump(file_put_contents($name, "one\ntwo\nthree"));
var_dump(file($name, FILE_IGNORE_NEW_LINES));
$f = fopen($name, 'r+');
var_dump(fgets($f), ftell($f), fread($f, 4), fgetc($f), feof($f));
var_dump(stream_get_contents($f), feof($f), fseek($f, -3, SEEK_END), fread($f, 100));
var_dump(ftruncate($f, 3), fstat($f)['size'], fclose($f));
try { fread($f, 1); } catch (TypeError $e) { echo $e->getMessage(), "\n"; }
var_dump(file_get_contents($name, false, null, 1), filesize($name), is_file($name), is_dir('.'));
$m = fopen('php://memory', 'w+');
fwrite($m, "12 apples\n");
rewind($m);
var_dump(fscanf($m, "%d %s"));
var_dump(file_get_contents('data:text/plain;base64,SGVsbG8='));
var_dump(pathinfo('/a/b/c.tar.gz'), basename('/a/b/c.txt', '.txt'), dirname('/a/b/c', 2));
var_dump(file_get_contents('file_basic.missing'));
var_dump(unlink($name), file_exists($name));
--EXPECT--
int(13)
array(3) {
  [0]=>
  string(3) "one"
  [1]=>
  string(3) "two"
  [2]=>
  string(5) "three"
}
string(4) "one
"
int(4)
string(4) "two
"
string(1) "t"
bool(false)
string(4) "hree"
bool(true)
int(0)
string(3) "ree"
bool(true)
int(3)
bool(true)
fread(): Argument #1 ($stream) must be an open stream resource
string(2) "ne"
int(3)
bool(true)
bool(true)
array(2) {
  [0]=>
  int(12)
  [1]=>
  string(6) "apples"
}
string(5) "Hello"
array(4) {
  ["dirname"]=>
  string(4) "/a/b"
  ["basename"]=>
  string(8) "c.tar.gz"
  ["extension"]=>
  string(2) "gz"
  ["filename"]=>
  string(5) "c.tar"
}
string(1) "c"
string(2) "/a"
file_get_contents(): Failed to open stream: No such file or directory
bool(false)
bool(true)
bool(false)
