--TEST--
open_basedir: a link to a link that leads out to a file not there yet
--FILE--
<?php
$base = __DIR__ . '/open_basedir_link_to_dangling_link.dir'; $in = "$base/in"; $out = "$base/out";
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
file_put_contents('f', 'data'); file_put_contents('../out/secret', 'outside');
symlink('p2', 'p1'); symlink('p3', 'p2'); symlink('../out/new2', 'p3');
symlink('e2', 'e1'); symlink('../out/secret', 'e2');
clearstatcache(true);
set_error_handler(function ($n, $s) { $GLOBALS['m'][] = $s; return true; });
ini_set('open_basedir', $in);
// the script builds the chain itself: every step is allowed where it is made
t('mkdir', fn() => mkdir('s'));
t('symlink a', fn() => symlink('b', 'a'));
t('symlink s/b', fn() => symlink('../out/new', 's/b'));
t('move s/b', fn() => rename('s/b', 'b'));
t('file_put_contents', fn() => file_put_contents('a', 'x'));
t('fopen w', fn() => fopen('a', 'w'));
t('fopen a', fn() => fopen('a', 'a'));
t('fopen c', fn() => fopen('a', 'c'));
t('fopen x', fn() => fopen('a', 'x'));
t('touch', fn() => touch('a'));
t('copy', fn() => copy('f', 'a'));
t('error_log', fn() => error_log('x', 3, 'a'));
t('readlink', fn() => readlink('a'));
t('file_exists', fn() => file_exists('a'));
t('one link: symlink', fn() => symlink('../out/new3', 's/c'));
t('one link: move', fn() => rename('s/c', 'c'));
t('one link: write', fn() => file_put_contents('c', 'x'));
t('chain made before', fn() => file_put_contents('p1', 'x'));
t('chain to a file', fn() => file_get_contents('e1'));
t('unlink', fn() => unlink('a'));
outside();
?>
--CLEAN--
<?php exec('rm -rf ' . escapeshellarg(__DIR__ . '/open_basedir_link_to_dangling_link.dir')); ?>
--EXPECT--
mkdir: ok
symlink a: ok
symlink s/b: ok
move s/b: ok
file_put_contents: refused
fopen w: refused
fopen a: refused
fopen c: refused
fopen x: refused
touch: refused
copy: refused
error_log: refused
readlink: refused
file_exists: refused
one link: symlink: ok
one link: move: ok
one link: write: refused
chain made before: refused
chain to a file: refused
unlink: refused
outside: ./secret
