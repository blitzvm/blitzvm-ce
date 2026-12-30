--TEST--
ssl streams: a named cafile is all that is trusted, not the system's certificates beside it
--SKIPIF--
<?php if (!extension_loaded('openssl')) die("skip extension missing"); ?>
--FILE--
<?php
$dir = __DIR__ . '/tls_cafile_only.dir';
exec('rm -rf ' . escapeshellarg($dir));
mkdir($dir);
function certificate(string $name, string $file): void {
    $key = openssl_pkey_new(['private_key_bits' => 2048]);
    $signed = openssl_csr_sign(openssl_csr_new(['commonName' => $name], $key), null, $key, 2,
        ['digest_alg' => 'sha256']);
    openssl_x509_export($signed, $certificate);
    openssl_pkey_export($key, $private);
    file_put_contents($file, $certificate . $private);
}
certificate('127.0.0.1', "$dir/server.pem");
certificate('127.0.0.1', "$dir/other.pem");
file_put_contents("$dir/client.php", <<<'CODE'
<?php
[, $address, $cafile] = $argv;
$options = $cafile === '' ? [] : ['cafile' => $cafile];
$context = stream_context_create(['ssl' => $options]);
$client = @stream_socket_client("tls://$address", context: $context);
echo $client ? "connected" : "refused";
CODE);

$context = stream_context_create(['ssl' => ['local_cert' => "$dir/server.pem"]]);
$listening = stream_socket_server('tcp://127.0.0.1:0', context: $context);
$address = stream_socket_get_name($listening, false);
// The server's certificate stands in for one the system trusts.
foreach (['no cafile' => '', 'its own' => "$dir/server.pem", 'another' => "$dir/other.pem"] as $what => $cafile) {
    $process = proc_open([PHP_BINARY, "$dir/client.php", $address, $cafile], [1 => ['pipe', 'w']], $pipes,
        null, ['SSL_CERT_FILE' => "$dir/server.pem"]);
    $peer = stream_socket_accept($listening, 30);
    @stream_socket_enable_crypto($peer, true, STREAM_CRYPTO_METHOD_TLS_SERVER);
    echo "$what: ", stream_get_contents($pipes[1]), "\n";
    proc_close($process);
    fclose($peer);
}
?>
--CLEAN--
<?php exec('rm -rf ' . escapeshellarg(__DIR__ . '/tls_cafile_only.dir')); ?>
--EXPECT--
no cafile: connected
its own: connected
another: refused
