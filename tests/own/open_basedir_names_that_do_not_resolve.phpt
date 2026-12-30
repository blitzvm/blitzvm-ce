--TEST--
open_basedir: dangling links in the middle, ".." after a file, loops and long chains
--FILE--
<?php
$base = __DIR__ . '/open_basedir_names_that_do_not_resolve.dir'; $in = "$base/in"; $out = "$base/out";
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
file_put_contents('f', 'data');
symlink('../out/nodir', 'dm'); symlink('missing/../../out/x', 'm'); symlink('loop', 'loop');
exec('ln -s f l1; i=2; while [ $i -le 35 ]; do ln -s l$((i-1)) l$i; i=$((i+1)); done');
clearstatcache(true);
set_error_handler(function ($n, $s) { $GLOBALS['m'][] = $s; return true; });
ini_set('open_basedir', $in);
t('read dm/x', fn() => file_get_contents('dm/x'));
t('write dm/x', fn() => file_put_contents('dm/x', 'x'));
t('write dm/../y', fn() => file_put_contents('dm/../y', 'x'));
t('y made inside', fn() => file_exists('y'));
t('read m', fn() => file_get_contents('m'));
t('write m', fn() => file_put_contents('m', 'x'));
t('write f/../z', fn() => file_put_contents('f/../z', 'x'));
t('read f/../f', fn() => file_get_contents('f/../f'));
t('read loop', fn() => file_get_contents('loop'));
t('write loop', fn() => file_put_contents('loop', 'x'));
// more than 32 links are too many; the long one comes first, before any is cached
t('35 links', fn() => file_get_contents('l35'));
t('10 links', fn() => file_get_contents('l10'));
outside();
?>
--CLEAN--
<?php exec('rm -rf ' . escapeshellarg(__DIR__ . '/open_basedir_names_that_do_not_resolve.dir')); ?>
--EXPECT--
read dm/x: refused
write dm/x: refused
write dm/../y: refused
y made inside: failed
read m: refused
write m: refused
write f/../z: refused
read f/../f: refused
read loop: refused
write loop: refused
35 links: refused
10 links: ok data
outside:
