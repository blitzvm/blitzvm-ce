--TEST--
ldap_get_entries(): an answer larger than memory_limit ends the script
--SKIPIF--
<?php
if (!extension_loaded('ldap')) die('skip ldap extension not available');
if (!extension_loaded('pcntl')) die('skip pcntl extension not available');
?>
--INI--
memory_limit=16M
--FILE--
<?php
// A stand-in for a directory server: it answers one search with 100 entries of
// 512 KiB each, in BER (RFC 4511).
function ber(int $tag, string $body): string {
    $length = strlen($body);
    $head = $length < 128 ? chr($length) : "\x84" . pack('N', $length);
    return chr($tag) . $head . $body;
}

$server = stream_socket_server('tcp://127.0.0.1:0');
$address = stream_socket_get_name($server, false);
$child = pcntl_fork();
if ($child === 0) {
    $client = stream_socket_accept($server, 10);
    fread($client, 4096);
    $id = ber(0x02, "\x01");
    $values = ber(0x31, ber(0x04, str_repeat('x', 512 * 1024)));
    $attributes = ber(0x30, ber(0x30, ber(0x04, 'blob') . $values));
    $entry = ber(0x30, $id . ber(0x64, ber(0x04, 'cn=a') . $attributes));
    for ($i = 0; $i < 100; $i++) {
        for ($sent = 0; $sent < strlen($entry); $sent += $wrote) {
            $wrote = fwrite($client, substr($entry, $sent, 65536));
            if (!$wrote) {
                exit;
            }
        }
    }
    fwrite($client, ber(0x30, $id . ber(0x65, ber(0x0a, "\x00") . ber(0x04, '') . ber(0x04, ''))));
    fread($client, 4096);
    exit;
}

$ldap = ldap_connect("ldap://$address");
ldap_set_option($ldap, LDAP_OPT_PROTOCOL_VERSION, 3);
$result = ldap_search($ldap, 'dc=x', '(cn=a)');
echo ldap_count_entries($ldap, $result), "\n";
ldap_get_entries($ldap, $result);
echo "not reached\n";
?>
--EXPECTF--
100

Fatal error: Allowed memory size of 16777216 bytes exhausted%s(tried to allocate %d bytes) in %s on line %d
