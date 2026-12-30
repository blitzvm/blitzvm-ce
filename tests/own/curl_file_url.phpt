--TEST--
curl: a file:// transfer to the output, a string and callbacks, and through a multi handle
--EXTENSIONS--
curl
--FILE--
<?php
$url = 'file://' . __FILE__;
$ch = curl_init($url);
curl_setopt($ch, CURLOPT_RETURNTRANSFER, true);
curl_setopt($ch, CURLOPT_RANGE, '0-7');
var_dump(curl_exec($ch), curl_errno($ch), curl_getinfo($ch, CURLINFO_SIZE_DOWNLOAD));
$copy = clone $ch;
curl_setopt($copy, CURLOPT_RETURNTRANSFER, false);
curl_setopt($copy, CURLOPT_WRITEFUNCTION, function ($handle, $data) {
    echo "got ", strlen($data), ": $data\n";
    return strlen($data);
});
var_dump(curl_exec($copy));

$multi = curl_multi_init();
curl_multi_add_handle($multi, $ch);
do {
    curl_multi_exec($multi, $running);
    curl_multi_select($multi);
} while ($running);
$done = curl_multi_info_read($multi, $left);
var_dump($done['handle'] === $ch, $done['result'], $left, curl_multi_getcontent($ch));

$missing = curl_init('file:///no/such/file');
var_dump(curl_exec($missing), curl_errno($missing), curl_error($missing) !== '', curl_strerror(37));
try {
    curl_setopt($missing, -5, 1);
} catch (ValueError $e) {
    echo $e->getMessage(), "\n";
}
var_dump(curl_escape($missing, 'a b&c'), curl_unescape($missing, 'a%20b'));
?>
--EXPECTF--
string(8) "<?php
$u"
int(0)
float(8)
got 8: <?php
$u
bool(true)
bool(true)
int(0)
int(0)
string(8) "<?php
$u"
bool(false)
int(37)
bool(true)
string(%d) "%rCould not|Couldn't%r read a file:// file"
curl_setopt(): Argument #2 ($option) is not a valid cURL option
string(9) "a%20b%26c"
string(3) "a b"
