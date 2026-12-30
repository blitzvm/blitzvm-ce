--TEST--
include and require cannot read a stream that is for writing to
--INI--
display_errors=1
--FILE--
<?php
foreach (['php://output', 'php://stdout', 'php://stderr', 'php://fd/1'] as $path) {
    var_dump(@include $path, @include_once $path);
}
require 'php://output';
?>
--EXPECTF--
bool(false)
bool(false)
bool(false)
bool(false)
bool(false)
bool(false)
bool(false)
bool(false)

%AFatal error: %AFailed opening required 'php://output'%A
