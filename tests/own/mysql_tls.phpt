--TEST--
MySQL over TLS: asked for it, a connection is encrypted and verified, or fails
--SKIPIF--
<?php if (!extension_loaded('mysqli') || !extension_loaded('pdo_mysql') || !extension_loaded('openssl')) die("skip extension missing"); ?>
--FILE--
<?php
// A server that only greets and lets anyone in. It reports what each client
// sent it, in the clear or over TLS.
$server = <<<'CODE'
<?php
$offers = $argv[1] !== '';
$listening = stream_socket_server('tcp://127.0.0.1:0');
fwrite(STDOUT, stream_socket_get_name($listening, false) . "\n");
function packet($c, string $body, int $number): void {
    fwrite($c, substr(pack('V', strlen($body)), 0, 3) . chr($number) . $body);
}
function exactly($c, int $length): string {
    for ($data = ''; strlen($data) < $length; $data .= $more) {
        $more = fread($c, $length - strlen($data));
        if ($more === false || $more === '') return '';
    }
    return $data;
}
function body($c): string {
    $header = exactly($c, 4);
    return $header === '' ? '' : exactly($c, unpack('V', substr($header, 0, 3) . "\0")[1]);
}
while ($c = @stream_socket_accept($listening, 30)) {
    stream_set_read_buffer($c, 0);
    $capabilities = 0x000fa20f | ($offers ? 0x800 : 0);
    packet($c, "\x0a8.0.0-own\0" . pack('V', 7) . "abcdefgh\0" . pack('v', $capabilities & 0xffff)
        . "\xff" . pack('v', 2) . pack('v', $capabilities >> 16) . "\x15" . str_repeat("\0", 10)
        . "ijklmnopqrst\0mysql_native_password\0", 0);
    $first = body($c);
    $how = 'in the clear';
    $number = 2;
    if (strlen($first) === 32 && (unpack('V', $first)[1] & 0x800)) {
        stream_context_set_option($c, 'ssl', 'local_cert', $argv[1]);
        if (@stream_socket_enable_crypto($c, true, STREAM_CRYPTO_METHOD_TLS_SERVER) !== true) {
            // Told apart from a client that leaves right after it by timing only.
            fwrite(STDOUT, "no login\n");
            fclose($c);
            continue;
        }
        $first = body($c);
        $how = 'over TLS';
        $number = 3;
    }
    if (strlen($first) < 33) {
        fwrite(STDOUT, "no login\n");
        fclose($c);
        continue;
    }
    fwrite(STDOUT, "login $how\n");
    packet($c, "\0\0\0" . pack('v', 2) . "\0\0", $number);
    while (($command = body($c)) !== '' && $command !== "\x01") {
        packet($c, "\0\0\0" . pack('v', 2) . "\0\0", 1);
    }
    fclose($c);
}
CODE;

$dir = __DIR__ . '/mysql_tls.dir';
exec('rm -rf ' . escapeshellarg($dir));
mkdir("$dir/in", 0777, true);
file_put_contents("$dir/server.php", $server);
// A certificate for `$name`, signed by `$by` or by itself.
function certificate(string $name, string $file, ?array $by = null): array {
    $key = openssl_pkey_new(['private_key_bits' => 2048]);
    $signed = openssl_csr_sign(openssl_csr_new(['commonName' => $name], $key), $by[0] ?? null, $by[1] ?? $key, 2,
        ['digest_alg' => 'sha256']);
    openssl_x509_export($signed, $certificate);
    openssl_pkey_export($key, $private);
    file_put_contents($file, $certificate . $private);
    return [$signed, $key];
}
$authority = certificate('the authority', "$dir/ca.pem");
certificate('another authority', "$dir/other.pem");
certificate('127.0.0.1', "$dir/right.pem", $authority);
certificate('elsewhere.test', "$dir/name.pem", $authority);
certificate('127.0.0.1', "$dir/self.pem");

$servers = [];
foreach (['plain' => '', 'right' => "$dir/right.pem", 'name' => "$dir/name.pem", 'self' => "$dir/self.pem"] as $kind => $file) {
    $process = proc_open([PHP_BINARY, "$dir/server.php", $file], [1 => ['pipe', 'w']], $pipes);
    stream_set_timeout($pipes[1], 30);
    [, $port] = explode(':', trim(fgets($pipes[1])));
    $servers[$kind] = [$process, $pipes[1], (int) $port];
}

mysqli_report(MYSQLI_REPORT_OFF);
function tried(string $what, string $kind, callable $connect): void {
    global $servers;
    echo "$what: ", $connect($servers[$kind][2]), "; server: ", fgets($servers[$kind][1]);
}
function by_mysqli(?array $ssl, int $flags): Closure {
    return function (int $port) use ($ssl, $flags): string {
        $link = mysqli_init();
        if ($ssl !== null) mysqli_ssl_set($link, ...$ssl);
        $connected = @$link->real_connect('127.0.0.1', 'someone', 'secret', null, $port, null, $flags);
        if (!$connected) return "failed, " . $link->connect_errno . " " . $link->connect_error;
        $link->close();
        return "connected";
    };
}
function by_pdo(array $options): Closure {
    return function (int $port) use ($options): string {
        try {
            @new PDO("mysql:host=127.0.0.1;port=$port", 'someone', 'secret', $options);
        } catch (PDOException $e) {
            return "failed, " . $e->getCode();
        }
        return "connected";
    };
}
$ssl = MYSQLI_CLIENT_SSL;
$verify = MYSQLI_CLIENT_SSL_VERIFY_SERVER_CERT;
$dont = MYSQLI_CLIENT_SSL_DONT_VERIFY_SERVER_CERT;
$ca = [null, null, "$dir/ca.pem", null, null];
$wrong = [null, null, "$dir/other.pem", null, null];
$pdo_ca = [Pdo\Mysql::ATTR_SSL_CA => "$dir/ca.pem"];
$pdo_wrong = [Pdo\Mysql::ATTR_SSL_CA => "$dir/other.pem"];
$checked = [Pdo\Mysql::ATTR_SSL_VERIFY_SERVER_CERT => true];
$unchecked = [Pdo\Mysql::ATTR_SSL_VERIFY_SERVER_CERT => false];

echo "-- a server without TLS\n";
tried('flag', 'plain', by_mysqli(null, $ssl));
tried('flag, verify', 'plain', by_mysqli(null, $ssl | $verify));
tried('flag, no verify', 'plain', by_mysqli(null, $ssl | $dont));
tried('ssl_set', 'plain', by_mysqli($ca, 0));
tried('cipher', 'plain', by_mysqli([null, null, null, null, 'DEFAULT'], 0));
tried('PDO CA', 'plain', by_pdo($pdo_ca));
tried('PDO CA, no verify', 'plain', by_pdo($pdo_ca + $unchecked));
tried('PDO empty key', 'plain', by_pdo([Pdo\Mysql::ATTR_SSL_KEY => '']));

foreach (['right' => 'the right certificate', 'name' => 'a certificate for another name',
    'self' => 'a self-signed certificate'] as $kind => $title) {
    echo "-- $title\n";
    tried('flag', $kind, by_mysqli(null, $ssl));
    tried('flag, verify', $kind, by_mysqli(null, $ssl | $verify));
    tried('flag, no verify', $kind, by_mysqli(null, $ssl | $dont));
    tried('CA', $kind, by_mysqli($ca, 0));
    tried('CA, flag, verify', $kind, by_mysqli($ca, $ssl | $verify));
    tried('CA, no verify', $kind, by_mysqli($ca, $dont));
    tried('another CA', $kind, by_mysqli($wrong, 0));
    tried('another CA, no verify', $kind, by_mysqli($wrong, $dont));
    tried('PDO CA', $kind, by_pdo($pdo_ca));
    tried('PDO CA, verify', $kind, by_pdo($pdo_ca + $checked));
    tried('PDO CA, no verify', $kind, by_pdo($pdo_ca + $unchecked));
    tried('PDO another CA', $kind, by_pdo($pdo_wrong));
    tried('PDO another CA, no verify', $kind, by_pdo($pdo_wrong + $unchecked));
}

echo "-- what asks for TLS and what does not\n";
tried('nothing', 'right', by_mysqli(null, 0));
// As in PHP, saying only whether to verify asks for no TLS.
tried('verify alone', 'right', by_mysqli(null, $verify));
tried('PDO verify alone', 'right', by_pdo($checked));

echo "-- options that cannot be used\n";
tried('a cipher alone verifies', 'self', by_mysqli([null, null, null, null, 'DEFAULT'], 0));
tried('no such cipher', 'right', by_mysqli([null, null, null, null, 'NONE-SUCH'], $dont));
tried('no such CA file', 'right', by_mysqli([null, null, "$dir/none.pem", null, null], 0));
tried('no such certificate', 'right', by_mysqli([null, "$dir/none.pem", null, null, null], $dont));

echo "-- open_basedir\n";
ini_set('open_basedir', "$dir/in");
tried('a certificate outside', 'right', by_mysqli([null, "$dir/self.pem", null, null, null], $dont));
tried('PDO a key outside', 'right', by_pdo([Pdo\Mysql::ATTR_SSL_KEY => "$dir/self.pem",
    Pdo\Mysql::ATTR_SSL_CERT => "$dir/self.pem"] + $unchecked));

foreach ($servers as [$process]) { proc_terminate($process); proc_close($process); }
?>
--CLEAN--
<?php exec('rm -rf ' . escapeshellarg(__DIR__ . '/mysql_tls.dir')); ?>
--EXPECT--
-- a server without TLS
flag: failed, 2006 MySQL server has gone away; server: no login
flag, verify: failed, 2006 MySQL server has gone away; server: no login
flag, no verify: failed, 2006 MySQL server has gone away; server: no login
ssl_set: failed, 2006 MySQL server has gone away; server: no login
cipher: failed, 2006 MySQL server has gone away; server: no login
PDO CA: failed, 2006; server: no login
PDO CA, no verify: failed, 2006; server: no login
PDO empty key: failed, 2006; server: no login
-- the right certificate
flag: connected; server: login over TLS
flag, verify: failed, 2002 Cannot connect to MySQL using SSL; server: no login
flag, no verify: connected; server: login over TLS
CA: connected; server: login over TLS
CA, flag, verify: connected; server: login over TLS
CA, no verify: connected; server: login over TLS
another CA: failed, 2002 Cannot connect to MySQL using SSL; server: no login
another CA, no verify: connected; server: login over TLS
PDO CA: connected; server: login over TLS
PDO CA, verify: connected; server: login over TLS
PDO CA, no verify: connected; server: login over TLS
PDO another CA: failed, 2002; server: no login
PDO another CA, no verify: connected; server: login over TLS
-- a certificate for another name
flag: connected; server: login over TLS
flag, verify: failed, 2002 Cannot connect to MySQL using SSL; server: no login
flag, no verify: connected; server: login over TLS
CA: failed, 2002 Cannot connect to MySQL using SSL; server: no login
CA, flag, verify: failed, 2002 Cannot connect to MySQL using SSL; server: no login
CA, no verify: connected; server: login over TLS
another CA: failed, 2002 Cannot connect to MySQL using SSL; server: no login
another CA, no verify: connected; server: login over TLS
PDO CA: failed, 2002; server: no login
PDO CA, verify: failed, 2002; server: no login
PDO CA, no verify: connected; server: login over TLS
PDO another CA: failed, 2002; server: no login
PDO another CA, no verify: connected; server: login over TLS
-- a self-signed certificate
flag: connected; server: login over TLS
flag, verify: failed, 2002 Cannot connect to MySQL using SSL; server: no login
flag, no verify: connected; server: login over TLS
CA: failed, 2002 Cannot connect to MySQL using SSL; server: no login
CA, flag, verify: failed, 2002 Cannot connect to MySQL using SSL; server: no login
CA, no verify: connected; server: login over TLS
another CA: failed, 2002 Cannot connect to MySQL using SSL; server: no login
another CA, no verify: connected; server: login over TLS
PDO CA: failed, 2002; server: no login
PDO CA, verify: failed, 2002; server: no login
PDO CA, no verify: connected; server: login over TLS
PDO another CA: failed, 2002; server: no login
PDO another CA, no verify: connected; server: login over TLS
-- what asks for TLS and what does not
nothing: connected; server: login in the clear
verify alone: connected; server: login in the clear
PDO verify alone: connected; server: login in the clear
-- options that cannot be used
a cipher alone verifies: failed, 2002 Cannot connect to MySQL using SSL; server: no login
no such cipher: failed, 2002 Cannot connect to MySQL using SSL; server: no login
no such CA file: failed, 2002 Cannot connect to MySQL using SSL; server: no login
no such certificate: failed, 2002 Cannot connect to MySQL using SSL; server: no login
-- open_basedir
a certificate outside: failed, 2002 Cannot connect to MySQL using SSL; server: no login
PDO a key outside: failed, 2002; server: no login