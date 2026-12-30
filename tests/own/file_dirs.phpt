--TEST--
Directories, glob and fnmatch
--FILE--
<?php
set_error_handler(function ($no, $message) { echo $message, "\n"; });
mkdir('file_dirs_tmp/a/b', 0777, true);
touch('file_dirs_tmp/a/x.txt');
touch('file_dirs_tmp/a/y.log');
var_dump(scandir('file_dirs_tmp/a'), glob('file_dirs_tmp/a/*.{txt,log}', GLOB_BRACE), glob('file_dirs_tmp/a/*', GLOB_ONLYDIR));
var_dump(fnmatch('*.[tl]??', 'x.txt'), fnmatch('a/*', 'a/b/c', FNM_PATHNAME));
$d = dir('file_dirs_tmp/a/b');
while (false !== $entry = $d->read()) { $all[] = $entry; }
$d->close();
sort($all);
var_dump($all);
var_dump(mkdir('file_dirs_tmp'), rmdir('file_dirs_tmp'));
unlink('file_dirs_tmp/a/x.txt');
unlink('file_dirs_tmp/a/y.log');
var_dump(rmdir('file_dirs_tmp/a/b'), rmdir('file_dirs_tmp/a'), rmdir('file_dirs_tmp'));
--EXPECT--
array(5) {
  [0]=>
  string(1) "."
  [1]=>
  string(2) ".."
  [2]=>
  string(1) "b"
  [3]=>
  string(5) "x.txt"
  [4]=>
  string(5) "y.log"
}
array(2) {
  [0]=>
  string(21) "file_dirs_tmp/a/x.txt"
  [1]=>
  string(21) "file_dirs_tmp/a/y.log"
}
array(1) {
  [0]=>
  string(17) "file_dirs_tmp/a/b"
}
bool(true)
bool(false)
array(2) {
  [0]=>
  string(1) "."
  [1]=>
  string(2) ".."
}
mkdir(): File exists
rmdir(): Directory not empty
bool(false)
bool(false)
bool(true)
bool(true)
bool(true)
