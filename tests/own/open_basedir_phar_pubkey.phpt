--TEST--
open_basedir: the .pubkey file of a signed phar
--SKIPIF--
<?php if (!extension_loaded('phar') || !extension_loaded('openssl')) die("skip extension missing"); ?>
--INI--
phar.readonly=0
--FILE--
<?php
$base = __DIR__ . '/open_basedir_phar_pubkey.dir'; $in = "$base/in"; $out = "$base/out";
exec('rm -rf ' . escapeshellarg($base));
mkdir($in, 0777, true); mkdir($out);
chdir($in);
$key = openssl_pkey_new(['private_key_bits' => 2048]);
openssl_pkey_export($key, $private);
$public = openssl_pkey_get_details($key)['key'];
$p = new Phar("$in/made.phar"); $p->setSignatureAlgorithm(Phar::OPENSSL, $private); $p['x'] = 'x'; unset($p);
// copies, so that none of them is open already
foreach (['a', 'b', 'c'] as $n) copy('made.phar', "$n.phar");
file_put_contents("$out/key", $public); symlink("$out/key", "$in/a.phar.pubkey");
file_put_contents("$in/b.phar.pubkey", $public);
symlink("$out/none", "$in/c.phar.pubkey");
clearstatcache(true);
set_error_handler(function ($n, $s) { $GLOBALS['m'][] = $s; return true; });
ini_set('open_basedir', $in);
foreach (['a', 'b', 'c'] as $n) {
    // PHP also warns about the folders above, whether it opens the file or not
    $r = file_get_contents("phar://$in/$n.phar/x");
    echo "$n: ", $r === false ? 'not opened' : $r, "\n";
}
?>
--CLEAN--
<?php exec('rm -rf ' . escapeshellarg(__DIR__ . '/open_basedir_phar_pubkey.dir')); ?>
--EXPECT--
a: not opened
b: x
c: not opened
