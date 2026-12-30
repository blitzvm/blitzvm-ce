--TEST--
open_basedir: a certificate behind a folder whose name is not UTF-8
--SKIPIF--
<?php if (!extension_loaded('openssl')) die("skip extension missing"); ?>
--FILE--
<?php
$base = __DIR__ . '/open_basedir_tls_certificate_name.dir'; $in = "$base/in"; $out = "$base/out";
exec('rm -rf ' . escapeshellarg($base));
mkdir($in, 0777, true); mkdir($out);
chdir($in);
function certificate(string $name, string $file): void {
    $key = openssl_pkey_new(['private_key_bits' => 2048]);
    $signed = openssl_csr_sign(openssl_csr_new(['commonName' => $name], $key), null, $key, 2);
    openssl_x509_export($signed, $certificate);
    openssl_pkey_export($key, $private);
    file_put_contents($file, $certificate . $private);
}
mkdir("$in/d\xff");
certificate('inside', "$in/d\xff/c.pem");
certificate('outside', "$out/c.pem");
symlink("d\xff", 'l');
// the folder with the replacement character instead of the byte leads out
symlink($out, "d\u{FFFD}");
clearstatcache(true);
set_error_handler(function ($n, $s) { return true; });
ini_set('open_basedir', $in);

$server = stream_socket_server('tcp://127.0.0.1:0');
$client = stream_socket_client('tcp://' . stream_socket_get_name($server, false));
$peer = stream_socket_accept($server);
stream_context_set_option($peer, 'ssl', 'local_cert', "$in/l/c.pem");
stream_context_set_option($client, 'ssl', 'verify_peer', false);
stream_context_set_option($client, 'ssl', 'verify_peer_name', false);
stream_context_set_option($client, 'ssl', 'capture_peer_cert', true);
stream_set_blocking($client, false);
stream_set_blocking($peer, false);
$a = $b = 0;
for ($i = 0; $i < 500 && ($a === 0 || $b === 0) && $a !== false && $b !== false; $i++) {
    if ($a === 0) $a = stream_socket_enable_crypto($client, true, STREAM_CRYPTO_METHOD_TLS_CLIENT);
    if ($b === 0) $b = stream_socket_enable_crypto($peer, true, STREAM_CRYPTO_METHOD_TLS_SERVER);
    usleep(1000);
}
// PHP loads the inside certificate; one that cannot load a name of bytes
// loads none. The outside one must not be shown.
$shown = stream_context_get_options($client)['ssl']['peer_certificate'] ?? null;
$name = $shown ? openssl_x509_parse($shown)['subject']['CN'] : 'none';
echo $name === 'outside' ? "the outside certificate was used\n" : "not the outside certificate\n";
?>
--CLEAN--
<?php exec('rm -rf ' . escapeshellarg(__DIR__ . '/open_basedir_tls_certificate_name.dir')); ?>
--EXPECT--
not the outside certificate
