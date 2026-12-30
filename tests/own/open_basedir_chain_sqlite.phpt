--TEST--
open_basedir: SQLite and a link to a dangling link
--SKIPIF--
<?php if (!(extension_loaded('sqlite3') && extension_loaded('pdo_sqlite'))) die("skip extension missing"); ?>
--FILE--
<?php
$base = __DIR__ . '/open_basedir_chain_sqlite.dir'; $in = "$base/in"; $out = "$base/out";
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
symlink('k2', 'k1'); symlink('../out/k', 'k2');
clearstatcache(true);
set_error_handler(function ($n, $s) { $GLOBALS['m'][] = $s; return true; });
ini_set('open_basedir', $in);
t('SQLite3', fn() => (bool) new SQLite3('k1'));
t('PDO', fn() => (bool) new PDO('sqlite:k1'));
t('ATTACH', function () { $d = new SQLite3(':memory:'); return $d->exec("ATTACH 'k1' AS o"); });
outside();
?>
--CLEAN--
<?php exec('rm -rf ' . escapeshellarg(__DIR__ . '/open_basedir_chain_sqlite.dir')); ?>
--EXPECT--
SQLite3: refused
PDO: refused
ATTACH: refused
outside:
