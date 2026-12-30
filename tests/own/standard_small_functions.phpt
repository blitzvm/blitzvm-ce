--TEST--
header_register_callback, highlight_string, debug_zval_dump, get_resources and spl_autoload
--FILE--
<?php
header_register_callback(function () { echo "headers\n"; });
echo "body\n";
highlight_string('<?php echo "a"; // b');
echo "\n";
debug_zval_dump([1.5, str_repeat("a", 2)]);
var_dump(count(get_resources()), zend_version(), in_array('strlen', get_extension_funcs('core')));
mkdir($dir = sys_get_temp_dir() . '/autoload' . getmypid());
file_put_contents("$dir/loaded.php", '<?php class Loaded {}');
set_include_path($dir);
spl_autoload_register();
var_dump(new Loaded);
unlink("$dir/loaded.php");
rmdir($dir);
?>
--EXPECTF--
headers
body
<pre><code style="color: #000000"><span style="color: #0000BB">&lt;?php </span><span style="color: #007700">echo </span><span style="color: #DD0000">"a"</span><span style="color: #007700">; </span><span style="color: #FF8000">// b</span></code></pre>
array(2) packed refcount(%d){
  [0]=>
  float(1.5)
  [1]=>
  string(2) "aa" refcount(%d)
}
int(3)
string(5) "4.6.1"
bool(true)
object(Loaded)#%d (0) {
}
