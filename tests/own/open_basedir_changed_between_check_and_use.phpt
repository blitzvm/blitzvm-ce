--TEST--
open_basedir: a link exchanged by an error handler while ZipArchive::open() runs
--SKIPIF--
<?php if (!(extension_loaded('zip'))) die("skip extension missing"); ?>
--FILE--
<?php
$base = __DIR__ . '/open_basedir_changed_between_check_and_use.dir'; $in = "$base/in"; $out = "$base/out";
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
mkdir('real'); touch('real/e.zip'); touch('../out/e.zip'); exec('ln -s real dl');
clearstatcache(true);
set_error_handler(function ($n, $s) {
    $GLOBALS['m'][] = $s;
    if ($n === E_DEPRECATED && str_contains($s, 'empty file')) exec('ln -sfn ../out dl');
    return true;
});
ini_set('open_basedir', $in);
t('open, add, close', function () {
    $z = new ZipArchive;
    if ($z->open('dl/e.zip') !== true) return false;
    $z->addFromString('m', 'x');
    return $z->close();
});
echo 'outside still empty: ', sh('test -s ../out/e.zip && echo no || echo yes'), "\n";
echo 'inside written: ', sh('test -s real/e.zip && echo yes || echo no'), "\n";
?>
--CLEAN--
<?php exec('rm -rf ' . escapeshellarg(__DIR__ . '/open_basedir_changed_between_check_and_use.dir')); ?>
--EXPECT--
open, add, close: ok
outside still empty: yes
inside written: yes
