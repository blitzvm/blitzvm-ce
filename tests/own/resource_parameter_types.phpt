--TEST--
A parameter that takes a resource refuses other types by name
--FILE--
<?php
error_reporting(E_ALL & ~E_DEPRECATED);
foreach (['fwrite'=>[false,'x'], 'fclose'=>[false], 'fread'=>[false, 1], 'fgets'=>[null], 'feof'=>[1], 'stream_get_contents'=>["a"], 'closedir'=>[1], 'readdir'=>[false], 'fputcsv'=>[false,[1]], 'fseek'=>[false,0], 'proc_close'=>[1], 'stream_context_set_option'=>[1,[]]] as $f=>$a) { try { $f(...$a); echo "$f ok\n"; } catch (TypeError $e) { echo $e->getMessage(), "\n"; } }
?>
--EXPECT--
fwrite(): Argument #1 ($stream) must be of type resource, false given
fclose(): Argument #1 ($stream) must be of type resource, false given
fread(): Argument #1 ($stream) must be of type resource, false given
fgets(): Argument #1 ($stream) must be of type resource, null given
feof(): Argument #1 ($stream) must be of type resource, int given
stream_get_contents(): Argument #1 ($stream) must be of type resource, string given
closedir(): Argument #1 ($dir_handle) must be of type resource or null, int given
readdir(): Argument #1 ($dir_handle) must be of type resource or null, false given
fputcsv(): Argument #1 ($stream) must be of type resource, false given
fseek(): Argument #1 ($stream) must be of type resource, false given
proc_close(): Argument #1 ($process) must be of type resource, int given
stream_context_set_option(): Argument #1 ($context) must be of type resource, int given