--TEST--
open_basedir: names ending in a slash or in "/."
--FILE--
<?php
$base = __DIR__ . '/open_basedir_trailing_slash.dir'; $in = "$base/in"; $out = "$base/out";
exec('rm -rf ' . escapeshellarg($base));
mkdir($in, 0777, true); mkdir($out);
chdir($in);
function t(string $label, callable $f): void {
    $GLOBALS['m'] = [];
    try { $v = $f(); } catch (Throwable $e) { $GLOBALS['m'][] = $e->getMessage(); $v = false; }
    $r = preg_grep('/open_basedir/', $GLOBALS['m']) ? 'refused' : ($v === false ? 'failed' : (is_string($v) ? "ok $v" : 'ok'));
    echo "$label: $r\n";
}
function sh(string $c): string { return trim((string) shell_exec($c)); }
function outside(): void { echo 'outside: ', sh('cd ../out && find . -mindepth 1 | LC_ALL=C sort | tr "\n" " "'), "\n"; }
file_put_contents('f', 'data'); mkdir('d'); mkdir('../out/deep'); file_put_contents('../out/deep/g', 'outside');
symlink('../out/deep', 'od'); symlink('../out/new', 'dl');
clearstatcache(true);
set_error_handler(function ($n, $s) { $GLOBALS['m'][] = $s; return true; });
ini_set('open_basedir', $in);
t('file_exists f/', fn() => file_exists('f/'));
t('file_exists f/.', fn() => file_exists('f/.'));
t('read f/', fn() => file_get_contents('f/'));
t('filesize f/.', fn() => filesize('f/.'));
t('unlink f/', fn() => unlink('f/'));
t('rename f/', fn() => rename('f/', 'g'));
t('opendir od/', fn() => opendir('od/'));
t('read od/g/', fn() => file_get_contents('od/g/'));
t('unlink od/.', fn() => unlink('od/.'));
t('rmdir od/', fn() => rmdir('od/'));
t('write dl/', fn() => file_put_contents('dl/', 'x'));
t('mkdir dl/', fn() => mkdir('dl/'));
t('file_exists d/', fn() => file_exists('d/'));
t('file_exists d/.', fn() => file_exists('d/.'));
t('symlink new/.', fn() => symlink('f', 'new/.'));
t('readlink new', fn() => readlink('new'));
t('symlink n2/', fn() => symlink('f', 'n2/'));
t('read f', fn() => file_get_contents('f'));
outside();
?>
--CLEAN--
<?php exec('rm -rf ' . escapeshellarg(__DIR__ . '/open_basedir_trailing_slash.dir')); ?>
--EXPECT--
file_exists f/: refused
file_exists f/.: refused
read f/: refused
filesize f/.: refused
unlink f/: refused
rename f/: refused
opendir od/: refused
read od/g/: refused
unlink od/.: refused
rmdir od/: refused
write dl/: refused
mkdir dl/: refused
file_exists d/: ok
file_exists d/.: ok
symlink new/.: ok
readlink new: ok f
symlink n2/: failed
read f: ok data
outside: ./deep ./deep/g
