--TEST--
mbstring refuses the East Asian encodings it lacks as it refuses any unknown name
--EXTENSIONS--
mbstring
--FILE--
<?php
$names = [
    'eucJP-win', 'eucJP-open', 'eucJP-ms', 'EUC-JP-2004', 'EUC_JP-2004',
    'SJIS-Mobile#DOCOMO', 'SJIS-DOCOMO', 'shift_jis-imode', 'x-sjis-emoji-docomo', 'SJIS-Mobile#KDDI',
    'SJIS-KDDI', 'shift_jis-kddi', 'x-sjis-emoji-kddi', 'SJIS-Mobile#SOFTBANK', 'SJIS-SOFTBANK',
    'shift_jis-softbank', 'x-sjis-emoji-softbank', 'SJIS-mac', 'MacJapanese', 'x-Mac-Japanese',
    'SJIS-2004', 'SJIS2004', 'Shift_JIS-2004', 'UTF-8-Mobile#DOCOMO', 'UTF-8-DOCOMO',
    'UTF8-DOCOMO', 'UTF-8-Mobile#KDDI-A', 'UTF-8-Mobile#KDDI-B', 'UTF-8-Mobile#KDDI', 'UTF-8-KDDI',
    'UTF8-KDDI', 'UTF-8-Mobile#SOFTBANK', 'UTF-8-SOFTBANK', 'UTF8-SOFTBANK', 'SJIS-win',
    'SJIS-ms', 'SJIS-open', 'CP51932', 'cp51932', 'JIS',
    'ISO-2022-JP-MS', 'ISO2022JPMS', 'EUC-TW', 'EUC_TW', 'eucTW',
    'x-euc-tw', 'ISO-2022-JP-2004', 'ISO-2022-JP-MOBILE#KDDI', 'ISO-2022-JP-KDDI', 'CP50220',
    'cp50220raw', 'cp50220-raw', 'JIS-ms', 'CP50221', 'CP50222',
];
$calls = [
    'mb_convert_encoding(): Argument #2 ($to_encoding) must be a valid encoding, "%s" given'
        => fn($n) => mb_convert_encoding("a", $n, "UTF-8"),
    'mb_convert_encoding(): Argument #3 ($from_encoding) contains invalid encoding "%s"'
        => fn($n) => mb_convert_encoding("a", "UTF-8", $n),
    'mb_check_encoding(): Argument #2 ($encoding) must be a valid encoding, "%s" given'
        => fn($n) => mb_check_encoding("a", $n),
    'mb_detect_encoding(): Argument #2 ($encodings) contains invalid encoding "%s"'
        => fn($n) => mb_detect_encoding("a", "UTF-8,$n"),
    'mb_strlen(): Argument #2 ($encoding) must be a valid encoding, "%s" given'
        => fn($n) => mb_strlen("a", $n),
    'mb_http_output(): Argument #1 ($encoding) must be a valid encoding, "%s" given'
        => fn($n) => mb_http_output($n),
    'mb_encoding_aliases(): Argument #1 ($encoding) must be a valid encoding, "%s" given'
        => fn($n) => mb_encoding_aliases($n),
];
foreach ($names as $name) {
    foreach ($calls as $message => $call) {
        try {
            var_dump($name, $call($name));
        } catch (ValueError $e) {
            if ($e->getMessage() !== sprintf($message, $name)) {
                echo $e->getMessage(), "\n";
            }
        }
    }
}
$listed = mb_list_encodings();
foreach (mb_list_encodings() as $encoding) {
    // Some of those listed are deprecated, which is beside the point here.
    $listed = [...$listed, ...@mb_encoding_aliases($encoding)];
}
var_dump(array_values(array_intersect($names, $listed)));
echo mb_http_output(), "\n";
?>
--EXPECT--
array(0) {
}
UTF-8
