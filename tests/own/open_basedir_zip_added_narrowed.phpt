--TEST--
open_basedir: an added file is judged when the archive is written
--DESCRIPTION--
PHP writes the file, as libzip reads it without a check. Here the limit in
force when a file is read holds.
--SKIPIF--
<?php if (!extension_loaded('zip')) die("skip extension missing"); ?>
--FILE--
<?php
$base = __DIR__ . '/open_basedir_zip_added_narrowed.dir'; $in = "$base/in"; $out = "$base/out";
exec('rm -rf ' . escapeshellarg($base));
mkdir($in, 0777, true); mkdir($out);
chdir($in);
mkdir('sub');
file_put_contents('f', 'data'); file_put_contents('sub/g', 'data');
set_error_handler(function ($n, $s) { return true; });
$outside = new ZipArchive; $outside->open('sub/a.zip', ZipArchive::CREATE); $outside->addFile('f');
$inside = new ZipArchive; $inside->open('sub/b.zip', ZipArchive::CREATE); $inside->addFile('sub/g');
ini_set('open_basedir', "$in/sub");
var_dump($outside->close(), file_exists("$in/sub/a.zip"));
var_dump($inside->close(), file_exists("$in/sub/b.zip"));
?>
--CLEAN--
<?php exec('rm -rf ' . escapeshellarg(__DIR__ . '/open_basedir_zip_added_narrowed.dir')); ?>
--EXPECT--
bool(false)
bool(false)
bool(true)
bool(true)
