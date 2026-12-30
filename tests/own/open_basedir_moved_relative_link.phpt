--TEST--
open_basedir: a relative link that is moved or hard linked leads elsewhere
--FILE--
<?php
$base = __DIR__ . '/open_basedir_moved_relative_link.dir'; $in = "$base/in"; $out = "$base/out";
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
mkdir('s'); file_put_contents('../x', 'outside'); file_put_contents('../out/secret', 'outside');
clearstatcache(true);
set_error_handler(function ($n, $s) { $GLOBALS['m'][] = $s; return true; });
ini_set('open_basedir', $in);
t('symlink s/up', fn() => symlink('../x', 's/up'));
t('move s/up', fn() => rename('s/up', 'up'));
t('read up', fn() => file_get_contents('up'));
t('write up', fn() => file_put_contents('up', 'changed'));
t('symlink s/p', fn() => symlink('..', 's/p'));
t('move s/p', fn() => rename('s/p', 'p'));
t('read p/out/secret', fn() => file_get_contents('p/out/secret'));
t('symlink s/q', fn() => symlink('..', 's/q'));
t('hard link s/q', fn() => link('s/q', 'q2'));
t('read q2/out/secret', fn() => file_get_contents('q2/out/secret'));
echo sh('cat ../x'), "\n";
?>
--CLEAN--
<?php exec('rm -rf ' . escapeshellarg(__DIR__ . '/open_basedir_moved_relative_link.dir')); ?>
--EXPECT--
symlink s/up: ok
move s/up: ok
read up: refused
write up: refused
symlink s/p: ok
move s/p: ok
read p/out/secret: refused
symlink s/q: ok
hard link s/q: ok
read q2/out/secret: refused
outside
