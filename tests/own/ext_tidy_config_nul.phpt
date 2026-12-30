--TEST--
tidy: a configuration file name is judged and opened up to its first NUL
--EXTENSIONS--
tidy
--FILE--
<?php
$dir = __DIR__ . '/ext_tidy_config_nul_dir';
@mkdir($dir);
ini_set('open_basedir', $dir);
var_dump(tidy_repair_string('<p>x', "/etc/passwd\0/../../$dir/x"));
try {
    new tidy(__FILE__ . "\0.html");
} catch (ValueError $e) {
    echo $e->getMessage(), "\n";
}
?>
--CLEAN--
<?php @rmdir(__DIR__ . '/ext_tidy_config_nul_dir'); ?>
--EXPECTF--
Warning: tidy_repair_string(): open_basedir restriction in effect. File(/etc/passwd) is not within the allowed path(s): (%s) in %s on line %d
bool(false)
tidy::__construct(): Argument #1 ($filename) must not contain any null bytes
