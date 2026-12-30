<?php
// The classes of ext/dom. Properties are virtual: their hooks and the methods
// with empty bodies are implemented in Rust.

final class DOMException extends Exception
{
    public $code = 0;
}

interface DOMParentNode
{
    public function append(...$nodes): void;
    public function prepend(...$nodes): void;
    public function replaceChildren(...$nodes): void;
}

interface DOMChildNode
{
    public function remove(): void;
    public function before(...$nodes): void;
    public function after(...$nodes): void;
    public function replaceWith(...$nodes): void;
}

class DOMNode
{
    public const int DOCUMENT_POSITION_DISCONNECTED = 0x01;
    public const int DOCUMENT_POSITION_PRECEDING = 0x02;
    public const int DOCUMENT_POSITION_FOLLOWING = 0x04;
    public const int DOCUMENT_POSITION_CONTAINS = 0x08;
    public const int DOCUMENT_POSITION_CONTAINED_BY = 0x10;
    public const int DOCUMENT_POSITION_IMPLEMENTATION_SPECIFIC = 0x20;

    public private(set) string $nodeName {
        get => $this->__read('nodeName');
    }
    public ?string $nodeValue {
        get => $this->__read('nodeValue');
        set {
            $this->__write('nodeValue', $value);
        }
    }
    public private(set) int $nodeType {
        get => $this->__read('nodeType');
    }
    public private(set) ?DOMNode $parentNode {
        get => $this->__read('parentNode');
    }
    public private(set) ?DOMElement $parentElement {
        get => $this->__read('parentElement');
    }
    public private(set) DOMNodeList $childNodes {
        get => $this->__read('childNodes');
    }
    public private(set) ?DOMNode $firstChild {
        get => $this->__read('firstChild');
    }
    public private(set) ?DOMNode $lastChild {
        get => $this->__read('lastChild');
    }
    public private(set) ?DOMNode $previousSibling {
        get => $this->__read('previousSibling');
    }
    public private(set) ?DOMNode $nextSibling {
        get => $this->__read('nextSibling');
    }
    public private(set) ?DOMNamedNodeMap $attributes {
        get => $this->__read('attributes');
    }
    public private(set) bool $isConnected {
        get => $this->__read('isConnected');
    }
    public private(set) ?DOMDocument $ownerDocument {
        get => $this->__read('ownerDocument');
    }
    public private(set) ?string $namespaceURI {
        get => $this->__read('namespaceURI');
    }
    public string $prefix {
        get => $this->__read('prefix');
        set {
            $this->__write('prefix', $value);
        }
    }
    public private(set) ?string $localName {
        get => $this->__read('localName');
    }
    public private(set) ?string $baseURI {
        get => $this->__read('baseURI');
    }
    public string $textContent {
        get => $this->__read('textContent');
        set {
            $this->__write('textContent', $value);
        }
    }

    protected final function __read(string $name): mixed {}
    protected final function __write(string $name, mixed $value): void {}

    public function __clone() {}
    public function __sleep(): array { throw new Exception("Serialization of '" . get_class($this) . "' is not allowed, unless serialization methods are implemented in a subclass"); }
    public function __wakeup(): void { throw new Exception("Unserialization of '" . get_class($this) . "' is not allowed, unless unserialization methods are implemented in a subclass"); }
    public function appendChild(DOMNode $node) {}
    public function C14N(bool $exclusive = false, bool $withComments = false, ?array $xpath = null, ?array $nsPrefixes = null): string|false {}
    public function C14NFile(string $uri, bool $exclusive = false, bool $withComments = false, ?array $xpath = null, ?array $nsPrefixes = null): int|false {}
    public function cloneNode(bool $deep = false) {}
    public function getLineNo(): int {}
    public function getNodePath(): ?string {}
    public function hasAttributes(): bool {}
    public function hasChildNodes(): bool {}
    public function insertBefore(DOMNode $node, ?DOMNode $child = null) {}
    public function isDefaultNamespace(string $namespace): bool {}
    public function isSameNode(DOMNode $otherNode): bool {}
    public function isEqualNode(?DOMNode $otherNode): bool {}
    public function isSupported(string $feature, string $version): bool {}
    public function lookupNamespaceURI(?string $prefix): ?string {}
    public function lookupPrefix(string $namespace): ?string {}
    public function normalize(): void {}
    public function removeChild(DOMNode $child) {}
    public function replaceChild(DOMNode $node, DOMNode $child) {}
    public function contains(DOMNode|DOMNameSpaceNode|null $other): bool {}
    public function getRootNode(?array $options = null): DOMNode {}
    public function compareDocumentPosition(DOMNode $other): int {}
}

class DOMNameSpaceNode
{
    public function __sleep(): array { throw new Exception("Serialization of 'DOMNameSpaceNode' is not allowed, unless serialization methods are implemented in a subclass"); }
    public function __wakeup(): void { throw new Exception("Unserialization of 'DOMNameSpaceNode' is not allowed, unless unserialization methods are implemented in a subclass"); }

    public private(set) string $nodeName {
        get => $this->__read('nodeName');
    }
    public private(set) ?string $nodeValue {
        get => $this->__read('nodeValue');
    }
    public private(set) int $nodeType {
        get => $this->__read('nodeType');
    }
    public private(set) string $prefix {
        get => $this->__read('prefix');
    }
    public private(set) ?string $localName {
        get => $this->__read('localName');
    }
    public private(set) ?string $namespaceURI {
        get => $this->__read('namespaceURI');
    }
    public private(set) bool $isConnected {
        get => $this->__read('isConnected');
    }
    public private(set) ?DOMDocument $ownerDocument {
        get => $this->__read('ownerDocument');
    }
    public private(set) ?DOMNode $parentNode {
        get => $this->__read('parentNode');
    }
    public private(set) ?DOMElement $parentElement {
        get => $this->__read('parentElement');
    }

    private function __read(string $name): mixed {}
}

class DOMImplementation
{
    public function hasFeature(string $feature, string $version): bool {}
    public function createDocumentType(string $qualifiedName, string $publicId = "", string $systemId = "") {}
    public function createDocument(?string $namespace = null, string $qualifiedName = "", ?DOMDocumentType $doctype = null): DOMDocument {}
}

class DOMCharacterData extends DOMNode implements DOMChildNode
{
    public string $data {
        get => $this->__read('data');
        set {
            $this->__write('data', $value);
        }
    }
    public private(set) int $length {
        get => $this->__read('length');
    }
    public private(set) ?DOMElement $previousElementSibling {
        get => $this->__read('previousElementSibling');
    }
    public private(set) ?DOMElement $nextElementSibling {
        get => $this->__read('nextElementSibling');
    }

    public function appendData(string $data): true {}
    public function substringData(int $offset, int $count) {}
    public function insertData(int $offset, string $data): bool {}
    public function deleteData(int $offset, int $count): bool {}
    public function replaceData(int $offset, int $count, string $data): bool {}
    public function replaceWith(...$nodes): void {}
    public function remove(): void {}
    public function before(...$nodes): void {}
    public function after(...$nodes): void {}
}

class DOMText extends DOMCharacterData
{
    public private(set) string $wholeText {
        get => $this->__read('wholeText');
    }

    public function __construct(string $data = "") {}
    public function isWhitespaceInElementContent(): bool {}
    public function isElementContentWhitespace(): bool {}
    public function splitText(int $offset) {}
}

class DOMCdataSection extends DOMText
{
    public function __construct(string $data) {}
}

class DOMComment extends DOMCharacterData
{
    public function __construct(string $data = "") {}
}

class DOMAttr extends DOMNode
{
    public private(set) string $name {
        get => $this->__read('name');
    }
    public private(set) bool $specified {
        get => $this->__read('specified');
    }
    public string $value {
        get => $this->__read('value');
        set {
            $this->__write('value', $value);
        }
    }
    public private(set) ?DOMElement $ownerElement {
        get => $this->__read('ownerElement');
    }
    public private(set) mixed $schemaTypeInfo {
        get => $this->__read('schemaTypeInfo');
    }

    public function __construct(string $name, string $value = "") {}
    public function isId(): bool {}
}

class DOMElement extends DOMNode implements DOMParentNode, DOMChildNode
{
    public private(set) string $tagName {
        get => $this->__read('tagName');
    }
    public string $className {
        get => $this->__read('className');
        set {
            $this->__write('className', $value);
        }
    }
    public string $id {
        get => $this->__read('id');
        set {
            $this->__write('id', $value);
        }
    }
    public private(set) mixed $schemaTypeInfo {
        get => $this->__read('schemaTypeInfo');
    }
    public private(set) ?DOMElement $firstElementChild {
        get => $this->__read('firstElementChild');
    }
    public private(set) ?DOMElement $lastElementChild {
        get => $this->__read('lastElementChild');
    }
    public private(set) int $childElementCount {
        get => $this->__read('childElementCount');
    }
    public private(set) ?DOMElement $previousElementSibling {
        get => $this->__read('previousElementSibling');
    }
    public private(set) ?DOMElement $nextElementSibling {
        get => $this->__read('nextElementSibling');
    }

    public function __construct(string $qualifiedName, ?string $value = null, string $namespace = "") {}
    public function getAttribute(string $qualifiedName): string {}
    public function getAttributeNames(): array {}
    public function getAttributeNS(?string $namespace, string $localName): string {}
    public function getAttributeNode(string $qualifiedName) {}
    public function getAttributeNodeNS(?string $namespace, string $localName) {}
    public function getElementsByTagName(string $qualifiedName): DOMNodeList {}
    public function getElementsByTagNameNS(?string $namespace, string $localName): DOMNodeList {}
    public function hasAttribute(string $qualifiedName): bool {}
    public function hasAttributeNS(?string $namespace, string $localName): bool {}
    public function removeAttribute(string $qualifiedName): bool {}
    public function removeAttributeNS(?string $namespace, string $localName): void {}
    public function removeAttributeNode(DOMAttr $attr) {}
    public function setAttribute(string $qualifiedName, string $value) {}
    public function setAttributeNS(?string $namespace, string $qualifiedName, string $value): void {}
    public function setAttributeNode(DOMAttr $attr) {}
    public function setAttributeNodeNS(DOMAttr $attr) {}
    public function setIdAttribute(string $qualifiedName, bool $isId): void {}
    public function setIdAttributeNS(string $namespace, string $qualifiedName, bool $isId): void {}
    public function setIdAttributeNode(DOMAttr $attr, bool $isId): void {}
    public function toggleAttribute(string $qualifiedName, ?bool $force = null): bool {}
    public function remove(): void {}
    public function before(...$nodes): void {}
    public function after(...$nodes): void {}
    public function replaceWith(...$nodes): void {}
    public function append(...$nodes): void {}
    public function prepend(...$nodes): void {}
    public function replaceChildren(...$nodes): void {}
    public function insertAdjacentElement(string $where, DOMElement $element): ?DOMElement {}
    public function insertAdjacentText(string $where, string $data): void {}
}

class DOMDocumentFragment extends DOMNode implements DOMParentNode
{
    public private(set) ?DOMElement $firstElementChild {
        get => $this->__read('firstElementChild');
    }
    public private(set) ?DOMElement $lastElementChild {
        get => $this->__read('lastElementChild');
    }
    public private(set) int $childElementCount {
        get => $this->__read('childElementCount');
    }

    public function __construct() {}
    public function appendXML(string $data): bool {}
    public function append(...$nodes): void {}
    public function prepend(...$nodes): void {}
    public function replaceChildren(...$nodes): void {}
}

class DOMDocument extends DOMNode implements DOMParentNode
{
    public private(set) ?DOMDocumentType $doctype {
        get => $this->__read('doctype');
    }
    public private(set) DOMImplementation $implementation {
        get => $this->__read('implementation');
    }
    public private(set) ?DOMElement $documentElement {
        get => $this->__read('documentElement');
    }
    public private(set) ?string $actualEncoding {
        get => $this->__read('actualEncoding');
    }
    public ?string $encoding {
        get => $this->__read('encoding');
        set {
            $this->__write('encoding', $value);
        }
    }
    public private(set) ?string $xmlEncoding {
        get => $this->__read('xmlEncoding');
    }
    public bool $standalone {
        get => $this->__read('standalone');
        set {
            $this->__write('standalone', $value);
        }
    }
    public bool $xmlStandalone {
        get => $this->__read('xmlStandalone');
        set {
            $this->__write('xmlStandalone', $value);
        }
    }
    public ?string $version {
        get => $this->__read('version');
        set {
            $this->__write('version', $value);
        }
    }
    public ?string $xmlVersion {
        get => $this->__read('xmlVersion');
        set {
            $this->__write('xmlVersion', $value);
        }
    }
    public bool $strictErrorChecking {
        get => $this->__read('strictErrorChecking');
        set {
            $this->__write('strictErrorChecking', $value);
        }
    }
    public ?string $documentURI {
        get => $this->__read('documentURI');
        set {
            $this->__write('documentURI', $value);
        }
    }
    public private(set) mixed $config {
        get => $this->__read('config');
    }
    public bool $formatOutput {
        get => $this->__read('formatOutput');
        set {
            $this->__write('formatOutput', $value);
        }
    }
    public bool $validateOnParse {
        get => $this->__read('validateOnParse');
        set {
            $this->__write('validateOnParse', $value);
        }
    }
    public bool $resolveExternals {
        get => $this->__read('resolveExternals');
        set {
            $this->__write('resolveExternals', $value);
        }
    }
    public bool $preserveWhiteSpace {
        get => $this->__read('preserveWhiteSpace');
        set {
            $this->__write('preserveWhiteSpace', $value);
        }
    }
    public bool $recover {
        get => $this->__read('recover');
        set {
            $this->__write('recover', $value);
        }
    }
    public bool $substituteEntities {
        get => $this->__read('substituteEntities');
        set {
            $this->__write('substituteEntities', $value);
        }
    }
    public private(set) ?DOMElement $firstElementChild {
        get => $this->__read('firstElementChild');
    }
    public private(set) ?DOMElement $lastElementChild {
        get => $this->__read('lastElementChild');
    }
    public private(set) int $childElementCount {
        get => $this->__read('childElementCount');
    }

    public function __construct(string $version = "1.0", string $encoding = "") {}
    public function createAttribute(string $localName) {}
    public function createAttributeNS(?string $namespace, string $qualifiedName) {}
    public function createCDATASection(string $data) {}
    public function createComment(string $data): DOMComment {}
    public function createDocumentFragment(): DOMDocumentFragment {}
    public function createElement(string $localName, string $value = "") {}
    public function createElementNS(?string $namespace, string $qualifiedName, string $value = "") {}
    public function createEntityReference(string $name) {}
    public function createProcessingInstruction(string $target, string $data = "") {}
    public function createTextNode(string $data): DOMText {}
    public function getElementById(string $elementId): ?DOMElement {}
    public function getElementsByTagName(string $qualifiedName): DOMNodeList {}
    public function getElementsByTagNameNS(?string $namespace, string $localName): DOMNodeList {}
    public function importNode(DOMNode $node, bool $deep = false) {}
    public function load(string $filename, int $options = 0): bool {}
    public function loadXML(string $source, int $options = 0): bool {}
    public function normalizeDocument(): void {}
    public function registerNodeClass(string $baseClass, ?string $extendedClass): true {}
    public function save(string $filename, int $options = 0): int|false {}
    public function loadHTML(string $source, int $options = 0): bool {}
    public function loadHTMLFile(string $filename, int $options = 0): bool {}
    public function saveHTML(?DOMNode $node = null): string|false {}
    public function saveHTMLFile(string $filename): int|false {}
    public function saveXML(?DOMNode $node = null, int $options = 0): string|false {}
    public function schemaValidate(string $filename, int $flags = 0): bool {}
    public function schemaValidateSource(string $source, int $flags = 0): bool {}
    public function relaxNGValidate(string $filename): bool {}
    public function relaxNGValidateSource(string $source): bool {}
    public function validate(): bool {}
    public function xinclude(int $options = 0): int|false {}
    public function adoptNode(DOMNode $node): DOMNode|false {}
    public function append(...$nodes): void {}
    public function prepend(...$nodes): void {}
    public function replaceChildren(...$nodes): void {}
}

class DOMDocumentType extends DOMNode
{
    public private(set) string $name {
        get => $this->__read('name');
    }
    public private(set) DOMNamedNodeMap $entities {
        get => $this->__read('entities');
    }
    public private(set) DOMNamedNodeMap $notations {
        get => $this->__read('notations');
    }
    public private(set) string $publicId {
        get => $this->__read('publicId');
    }
    public private(set) string $systemId {
        get => $this->__read('systemId');
    }
    public private(set) ?string $internalSubset {
        get => $this->__read('internalSubset');
    }
}

class DOMEntity extends DOMNode
{
    public private(set) ?string $publicId {
        get => $this->__read('publicId');
    }
    public private(set) ?string $systemId {
        get => $this->__read('systemId');
    }
    public private(set) ?string $notationName {
        get => $this->__read('notationName');
    }
    public private(set) ?string $actualEncoding {
        get => $this->__read('actualEncoding');
    }
    public private(set) ?string $encoding {
        get => $this->__read('encoding');
    }
    public private(set) ?string $version {
        get => $this->__read('version');
    }
}

class DOMEntityReference extends DOMNode
{
    public function __construct(string $name) {}
}

class DOMNotation extends DOMNode
{
    public private(set) string $publicId {
        get => $this->__read('publicId');
    }
    public private(set) string $systemId {
        get => $this->__read('systemId');
    }
}

class DOMProcessingInstruction extends DOMNode
{
    public private(set) string $target {
        get => $this->__read('target');
    }
    public string $data {
        get => $this->__read('data');
        set {
            $this->__write('data', $value);
        }
    }

    public function __construct(string $name, string $value = "") {}
}

class DOMNodeList implements IteratorAggregate, Countable
{
    public private(set) int $length {
        get => $this->__read('length');
    }

    private function __read(string $name): mixed {}
    public function count(): int {}
    public function item(int $index) {}

    public function getIterator(): Iterator
    {
        for ($i = 0, $node = $this->item(0); $node !== null; $node = $this->__next($node, ++$i)) {
            yield $i => $node;
        }
    }

    private function __next(object $node, int $index): ?object {}
}

class DOMNamedNodeMap implements IteratorAggregate, Countable
{
    public private(set) int $length {
        get => $this->__read('length');
    }

    private function __read(string $name): mixed {}
    public function getNamedItem(string $qualifiedName): ?DOMNode {}
    public function getNamedItemNS(?string $namespace, string $localName): ?DOMNode {}
    public function item(int $index): ?DOMNode {}
    public function count(): int {}

    public function getIterator(): Iterator
    {
        for ($i = 0, $node = $this->item(0); $node !== null; $node = $this->__next($node, ++$i)) {
            yield $node->nodeName => $node;
        }
    }

    private function __next(object $node, int $index): ?object {}
}

class DOMXPath
{
    public function __clone() { throw new Error('Trying to clone an uncloneable object of class ' . static::class); }
    public function __sleep(): array { throw new Exception("Serialization of '" . static::class . "' is not allowed"); }
    public function __wakeup(): void { throw new Exception("Unserialization of '" . static::class . "' is not allowed"); }

    public private(set) DOMDocument $document {
        get => $this->__read('document');
    }
    public bool $registerNodeNamespaces {
        get => $this->__read('registerNodeNamespaces');
        set {
            $this->__write('registerNodeNamespaces', $value);
        }
    }

    private function __read(string $name): mixed {}
    private function __write(string $name, mixed $value): void {}

    public function __construct(DOMDocument $document, bool $registerNodeNS = true) {}
    public function evaluate(string $expression, ?DOMNode $contextNode = null, bool $registerNodeNS = true): mixed {}
    public function query(string $expression, ?DOMNode $contextNode = null, bool $registerNodeNS = true): mixed {}
    public function registerNamespace(string $prefix, string $namespace): bool {}
    public function registerPhpFunctionNS(string $namespaceURI, string $name, callable $callable): void {}

    public function registerPhpFunctions(string|array|null $restrict = null): void {}
    public static function quote(string $str): string {}
}
