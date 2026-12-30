--TEST--
The innermost include frame of a trace does not name the file
--FILE--
<?php
$file = __DIR__ . '/include_frame_args.inc';
file_put_contents($file, '<?php function in_file() { echo (new Exception)->getTraceAsString(), "\n"; } echo (new Exception)->getTraceAsString(), "\n"; in_file();');
include $file;
--CLEAN--
<?php @unlink(__DIR__ . '/include_frame_args.inc'); ?>
--EXPECTF--
#0 %s(%d): include()
#1 {main}
#0 %s(%d): in_file()
#1 %s(%d): include('%s')
#2 {main}
