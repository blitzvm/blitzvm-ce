--TEST--
DOM node lists and getElementById follow every change of the tree
--EXTENSIONS--
dom
--FILE--
<?php
function show($label, ...$lists) {
    echo $label, ':';
    foreach ($lists as $list) {
        $names = [];
        for ($i = 0; $i < $list->length; $i++) {
            $node = $list->item($i);
            $names[] = $node->nodeName;
        }
        echo ' [', implode(' ', $names), ']';
    }
    echo "\n";
}
$d = new DOMDocument;
$d->loadXML('<r><a/><b/></r>');
$r = $d->documentElement;
$children = $r->childNodes;
$as = $d->getElementsByTagName('a');
show('start', $children, $as);
$r->appendChild($d->createElement('a'));
show('append', $children, $as);
$r->removeChild($r->firstChild);
show('remove', $children, $as);
$r->insertBefore($d->createElement('c'), $r->firstChild);
show('insert', $children, $as);
$r->textContent = 'x';
show('text', $children, $as);
$d->loadXML('<a><a/></a>');
show('reload', $as);
$other = new DOMDocument;
$other->loadXML('<r><a/></r>');
$list = $other->documentElement->getElementsByTagName('a');
show('before', $list);
$moved = $d->adoptNode($other->documentElement);
$d->documentElement->appendChild($moved);
$moved->appendChild($d->createElement('a'));
show('adopted', $list, $as);
$s = simplexml_import_dom($d);
$s->addChild('a');
show('simplexml', $as);

$d->loadXML('<r><a xml:id="one"/><b/></r>');
$r = $d->documentElement;
function found($d, $id) { $e = $d->getElementById($id); echo $id, '=', $e?->nodeName ?? 'none', ' '; }
found($d, 'one');
found($d, 'two');
$b = $r->lastChild;
$b->setAttribute('name', 'two');
$b->setIdAttribute('name', true);
found($d, 'two');
$b->setAttribute('name', 'three');
found($d, 'two');
found($d, 'three');
$r->removeChild($b);
found($d, 'three');
$r->insertBefore($b, $r->firstChild);
$b->setAttribute('name', 'one');
found($d, 'one');
$b->removeAttribute('name');
found($d, 'one');
echo "\n";

$h = Dom\HTMLDocument::createFromString('<!doctype html><body><p class="x">1</p><div></div>', LIBXML_NOERROR);
$body = $h->body;
$x = $h->getElementsByClassName('x');
$children = $body->children;
show('html', $x, $children, $body->childNodes);
$body->lastElementChild->className = 'y x';
show('class', $x);
$body->firstElementChild->classList->remove('x');
show('classList', $x);
$body->innerHTML = '<span class="x" id="s"></span>';
show('innerHTML', $x, $children);
echo $x['s']->nodeName, ' ', $h->getElementById('s')->nodeName, "\n";
$body->firstElementChild->id = 't';
var_dump($h->getElementById('s'), $h->getElementById('t')->nodeName, $x->namedItem('s'), count($x));
?>
--EXPECT--
start: [a b] [a]
append: [a b a] [a a]
remove: [b a] [a]
insert: [c b a] [a]
text: [#text] []
reload: [a a]
before: [a]
adopted: [a a] [a a a a]
simplexml: [a a a a a]
one=a two=none two=b two=none three=b three=none one=b one=a 
html: [P] [P DIV] [P DIV]
class: [P DIV]
classList: [DIV]
innerHTML: [SPAN] [SPAN]
SPAN SPAN
NULL
string(4) "SPAN"
NULL
int(1)
