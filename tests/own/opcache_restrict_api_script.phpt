--TEST--
opcache.restrict_api looks at the script asked for, not at what is prepended to it
--SKIPIF--
<?php if (!function_exists('opcache_get_configuration')) die('skip no opcache'); ?>
--FILE--
<?php
$inside = __DIR__ . '/opcache_restrict_api_script.inside';
$outside = __DIR__ . '/opcache_restrict_api_script.outside';
$code = '<?php var_dump(is_array(@opcache_get_configuration()));';
foreach ([$inside, $outside] as $folder) {
    @mkdir($folder);
    file_put_contents("$folder/script.php", $code);
    file_put_contents("$folder/prepend.php", '<?php ');
}

$php = getenv('TEST_PHP_EXECUTABLE_ESCAPED');
function run(string $arguments): void {
    global $php;
    echo shell_exec("$php -n $arguments");
}
$allowed = escapeshellarg("opcache.restrict_api=$inside/");
run("-d $allowed -d " . escapeshellarg("auto_prepend_file=$inside/prepend.php") . ' ' . escapeshellarg("$outside/script.php"));
run("-d $allowed -d " . escapeshellarg("auto_prepend_file=$outside/prepend.php") . ' ' . escapeshellarg("$inside/script.php"));
// Code given to -r has the name of standard input for a file.
run("-d opcache.restrict_api=Standard -r " . escapeshellarg('var_dump(is_array(@opcache_get_configuration()));'));
?>
--CLEAN--
<?php
foreach (['inside', 'outside'] as $name) {
    $folder = __DIR__ . "/opcache_restrict_api_script.$name";
    @unlink("$folder/script.php");
    @unlink("$folder/prepend.php");
    @rmdir($folder);
}
?>
--EXPECT--
bool(false)
bool(true)
bool(true)
