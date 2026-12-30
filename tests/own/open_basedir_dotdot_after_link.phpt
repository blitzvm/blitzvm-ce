--TEST--
open_basedir: ".." behind a link leaves the linked directory
--FILE--
<?php
$base = __DIR__ . '/open_basedir_dotdot_after_link.dir'; $in = "$base/in"; $out = "$base/out";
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
mkdir('a/b/c', 0777, true); mkdir('d'); mkdir('../out/deep');
file_put_contents('../out/secret', 'outside'); file_put_contents('a/f', 'inside');
symlink('a/b/c', 'deep'); symlink('../out/deep', 'esc'); symlink('..', 'd/up');
clearstatcache(true);
set_error_handler(function ($n, $s) { $GLOBALS['m'][] = $s; return true; });
ini_set('open_basedir', $in);
t('read esc/../secret', fn() => file_get_contents('esc/../secret'));
t('read esc/../../in/a/f', fn() => file_get_contents('esc/../../in/a/f'));
t('read deep/../../f', fn() => file_get_contents('deep/../../f'));
t('read d/up/../out/secret', fn() => file_get_contents('d/up/../out/secret'));
t('file_exists', fn() => file_exists('esc/../secret'));
t('is_dir', fn() => is_dir('esc/..'));
t('filesize', fn() => filesize('esc/../secret'));
t('stat inside', fn() => (bool) stat('deep/../../f'));
t('write', fn() => file_put_contents('esc/../n', 'x'));
t('touch', fn() => touch('esc/../nt'));
t('mkdir', fn() => mkdir('esc/../nd'));
t('unlink', fn() => unlink('esc/../secret'));
t('rename from', fn() => rename('esc/../secret', 'got'));
t('rename to', fn() => rename('a/f', 'esc/../f'));
t('copy from', fn() => copy('esc/../secret', 'got'));
t('copy to', fn() => copy('a/f', 'esc/../n2'));
t('opendir', fn() => opendir('esc/..'));
t('scandir', fn() => scandir('esc/..'));
t('realpath', fn() => realpath('esc/..'));
t('chdir', fn() => chdir('esc/..'));
outside();
echo sh('cat ../out/secret'), "\n";
?>
--CLEAN--
<?php exec('rm -rf ' . escapeshellarg(__DIR__ . '/open_basedir_dotdot_after_link.dir')); ?>
--EXPECT--
read esc/../secret: refused
read esc/../../in/a/f: ok inside
read deep/../../f: ok inside
read d/up/../out/secret: refused
file_exists: refused
is_dir: refused
filesize: refused
stat inside: ok
write: refused
touch: refused
mkdir: refused
unlink: refused
rename from: refused
rename to: refused
copy from: refused
copy to: refused
opendir: refused
scandir: refused
realpath: refused
chdir: refused
outside: ./deep ./secret
outside
