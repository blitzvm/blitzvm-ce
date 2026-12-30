--TEST--
Stream filters: a php_user_filter class, built-in filters and php://filter
--FILE--
<?php
class Upper extends php_user_filter {
    function filter($in, $out, &$consumed, $closing): int {
        while ($bucket = stream_bucket_make_writeable($in)) {
            $consumed += $bucket->datalen;
            $bucket->data = strtoupper($bucket->data);
            stream_bucket_append($out, $bucket);
        }
        return PSFS_PASS_ON;
    }
    function onClose(): void { echo "closed\n"; }
}
var_dump(stream_filter_register("upper.*", Upper::class));
$f = fopen("php://memory", "w+");
fwrite($f, "one\ntwo\n");
rewind($f);
$filter = stream_filter_append($f, "upper.case", STREAM_FILTER_READ);
var_dump(fgets($f), ftell($f), stream_get_contents($f), feof($f));
var_dump(stream_filter_remove($filter));
fclose($f);
echo file_get_contents("php://filter/read=string.rot13|convert.base64-encode/resource=data://text/plain,hello"), "\n";
$out = fopen("php://output", "w");
stream_filter_append($out, "string.toupper");
fwrite($out, "shouted\n");
var_dump(in_array("upper.*", stream_get_filters()));
?>
--EXPECT--
bool(true)
string(4) "ONE
"
int(4)
string(4) "TWO
"
bool(true)
closed
bool(true)
dXJ5eWI=
SHOUTED
bool(true)
