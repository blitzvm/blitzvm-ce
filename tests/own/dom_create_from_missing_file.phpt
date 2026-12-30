--TEST--
Dom\XMLDocument::createFromFile() warns as DOMDocument::load() does when the file cannot be read
--EXTENSIONS--
dom
--FILE--
<?php
$missing = __DIR__ . '/no-such-file.xml';
try {
    Dom\XMLDocument::createFromFile($missing);
} catch (Exception $e) {
    echo get_class($e), ': ', str_replace(__DIR__, '.', $e->getMessage()), "\n";
}
libxml_use_internal_errors(true);
try {
    Dom\XMLDocument::createFromFile($missing);
} catch (Exception $e) {
    echo count(libxml_get_errors()), "\n";
}

$broken = 'data://text/plain,<a><b></a>';
try {
    Dom\XMLDocument::createFromFile($broken);
} catch (DOMException $e) {
    echo get_class($e), ': ', $e->getMessage(), "\n";
}
?>
--EXPECTF--
Warning: Dom\XMLDocument::createFromFile(): I/O warning : failed to load "%sno-such-file.xml": No such file or directory in %s on line %d
Exception: Cannot open file './no-such-file.xml'
1
DOMException: XML fragment is not well-formed
