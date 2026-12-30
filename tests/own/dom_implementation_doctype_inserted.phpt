--TEST--
replaceChild alone takes a doctype of the implementation, which has no document yet
--SKIPIF--
<?php if (!extension_loaded('dom')) die('skip dom needed'); ?>
--FILE--
<?php
function tried(string $how) {
    $x = Dom\XMLDocument::createFromString('<!DOCTYPE r><r/>');
    $type = $x->implementation->createDocumentType('z', '', '');
    try {
        match ($how) {
            'replace root' => $x->replaceChild($type, $x->documentElement),
            'replace doctype' => $x->replaceChild($type, $x->doctype),
            'append' => $x->appendChild($type),
            'before' => $x->insertBefore($type, $x->firstChild),
        };
        echo "$how: ", trim($x->saveXml()), "\n";
    } catch (DOMException $e) {
        echo "$how: ", $e->getMessage(), "\n";
    }
    echo $type->ownerDocument === null ? "no document" : "has a document", "\n";
}
foreach (['replace root', 'replace doctype', 'append', 'before'] as $how) tried($how);
?>
--EXPECT--
replace root: Document types must be the first child in a document
no document
replace doctype: <?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE z>
<r/>
has a document
append: Wrong Document Error
no document
before: Wrong Document Error
no document
