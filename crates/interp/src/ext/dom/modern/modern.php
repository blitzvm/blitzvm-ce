<?php
// The classes of the Dom namespace, after php-src ext/dom/php_dom.stub.php
// (BSD-3-Clause). Properties are virtual: their hooks and the methods with
// empty bodies are implemented in Rust.

namespace Dom
{
        const INDEX_SIZE_ERR = 1;
        const STRING_SIZE_ERR = 2;
        const HIERARCHY_REQUEST_ERR = 3;
        const WRONG_DOCUMENT_ERR = 4;
        const INVALID_CHARACTER_ERR = 5;
        const NO_DATA_ALLOWED_ERR = 6;
        const NO_MODIFICATION_ALLOWED_ERR = 7;
        const NOT_FOUND_ERR = 8;
        const NOT_SUPPORTED_ERR = 9;
        const INUSE_ATTRIBUTE_ERR = 10;
        const INVALID_STATE_ERR = 11;
        const SYNTAX_ERR = 12;
        const INVALID_MODIFICATION_ERR = 13;
        const NAMESPACE_ERR = 14;
        const VALIDATION_ERR = 16;
        const HTML_NO_DEFAULT_NS = 2147483648;
    interface ParentNode
    {
        public function append(Node|string ...$nodes): void;
        public function prepend(Node|string ...$nodes): void;
        public function replaceChildren(Node|string ...$nodes): void;
        public function querySelector(string $selectors): ?Element;
        public function querySelectorAll(string $selectors): NodeList;
    }
    interface ChildNode
    {
        public function remove(): void;
        public function before(Node|string ...$nodes): void;
        public function after(Node|string ...$nodes): void;
        public function replaceWith(Node|string ...$nodes): void;
    }
        class Implementation
    {
        public function createDocumentType(string $qualifiedName, string $publicId, string $systemId): DocumentType {}
        public function createDocument(?string $namespace, string $qualifiedName, ?DocumentType $doctype = null): XMLDocument {}
        public function createHTMLDocument(?string $title = null): HTMLDocument {}
    }
        class Node
    {
        protected final function __read(string $name): mixed {}
        protected final function __write(string $name, mixed $value): void {}
        // Reachable through reflection only.
        private final function __construct()
        {
            throw new \Error('Cannot directly construct ' . static::class . ', use document methods instead');
        }
        public function __clone() {}
        public private(set) int $nodeType {
            get => $this->__read('nodeType');
        }
        public private(set) string $nodeName {
            get => $this->__read('nodeName');
        }
        public private(set) string $baseURI {
            get => $this->__read('baseURI');
        }
        public private(set) bool $isConnected {
            get => $this->__read('isConnected');
        }
        public private(set) ?Document $ownerDocument {
            get => $this->__read('ownerDocument');
        }
                public function getRootNode(array $options = []): Node {}
        public private(set) ?Node $parentNode {
            get => $this->__read('parentNode');
        }
        public private(set) ?Element $parentElement {
            get => $this->__read('parentElement');
        }
                public function hasChildNodes(): bool {}
        public private(set) NodeList $childNodes {
            get => $this->__read('childNodes');
        }
        public private(set) ?Node $firstChild {
            get => $this->__read('firstChild');
        }
        public private(set) ?Node $lastChild {
            get => $this->__read('lastChild');
        }
        public private(set) ?Node $previousSibling {
            get => $this->__read('previousSibling');
        }
        public private(set) ?Node $nextSibling {
            get => $this->__read('nextSibling');
        }
        public ?string $nodeValue {
            get => $this->__read('nodeValue');
            set {
                $this->__write('nodeValue', $value);
            }
        }
        public ?string $textContent {
            get => $this->__read('textContent');
            set {
                $this->__write('textContent', $value);
            }
        }
                public function normalize(): void {}
                public function cloneNode(bool $deep = false): Node {}
        public function isEqualNode(?Node $otherNode): bool {}
        public function isSameNode(?Node $otherNode): bool {}
        public const int DOCUMENT_POSITION_DISCONNECTED = 0x01;
        public const int DOCUMENT_POSITION_PRECEDING = 0x02;
        public const int DOCUMENT_POSITION_FOLLOWING = 0x04;
        public const int DOCUMENT_POSITION_CONTAINS = 0x08;
        public const int DOCUMENT_POSITION_CONTAINED_BY = 0x10;
        public const int DOCUMENT_POSITION_IMPLEMENTATION_SPECIFIC = 0x20;
        public function compareDocumentPosition(Node $other): int {}
        public function contains(?Node $other): bool {}
        public function lookupPrefix(?string $namespace): ?string {}
                public function lookupNamespaceURI(?string $prefix): ?string {}
        public function isDefaultNamespace(?string $namespace): bool {}
        public function insertBefore(Node $node, ?Node $child): Node {}
        public function appendChild(Node $node): Node {}
        public function replaceChild(Node $node, Node $child): Node {}
        public function removeChild(Node $child): Node {}
                public function getLineNo(): int {}
        public function getNodePath(): string {}
                public function C14N(bool $exclusive = false, bool $withComments = false, ?array $xpath = null, ?array $nsPrefixes = null): string|false {}
                public function C14NFile(string $uri, bool $exclusive = false, bool $withComments = false, ?array $xpath = null, ?array $nsPrefixes = null): int|false {}
                public function __sleep(): array { throw new \Exception("Serialization of '" . get_class($this) . "' is not allowed, unless serialization methods are implemented in a subclass"); }
                public function __wakeup(): void { throw new \Exception("Unserialization of '" . get_class($this) . "' is not allowed, unless unserialization methods are implemented in a subclass"); }
    }
    class NodeList implements \IteratorAggregate, \Countable
    {
        private function __read(string $name): mixed {}
        private function __write(string $name, mixed $value): void {}
        public private(set) int $length {
            get => $this->__read('length');
        }
                public function count(): int {}
                public function getIterator(): \Iterator
        {
            for ($i = 0; ($node = $this->item($i)) !== null; ++$i) {
                yield $i => $node;
            }
        }
                public function item(int $index): ?Node {}
    }
    class NamedNodeMap implements \IteratorAggregate, \Countable
    {
        private function __read(string $name): mixed {}
        private function __write(string $name, mixed $value): void {}
        public private(set) int $length {
            get => $this->__read('length');
        }
                public function item(int $index): ?Attr {}
                public function getNamedItem(string $qualifiedName): ?Attr {}
                public function getNamedItemNS(?string $namespace, string $localName): ?Attr {}
                public function count(): int {}
                public function getIterator(): \Iterator
        {
            for ($i = 0; ($node = $this->item($i)) !== null; ++$i) {
                yield $node->nodeName => $node;
            }
        }
    }
    class DtdNamedNodeMap implements \IteratorAggregate, \Countable
    {
        private function __read(string $name): mixed {}
        private function __write(string $name, mixed $value): void {}
        public private(set) int $length {
            get => $this->__read('length');
        }
                public function item(int $index): Entity|Notation|null {}
                public function getNamedItem(string $qualifiedName): Entity|Notation|null {}
                public function getNamedItemNS(?string $namespace, string $localName): Entity|Notation|null {}
                public function count(): int {}
                public function getIterator(): \Iterator
        {
            for ($i = 0; ($node = $this->item($i)) !== null; ++$i) {
                yield $node->nodeName => $node;
            }
        }
    }
    class HTMLCollection implements \IteratorAggregate, \Countable
    {
        private function __read(string $name): mixed {}
        private function __write(string $name, mixed $value): void {}
        public private(set) int $length {
            get => $this->__read('length');
        }
                public function item(int $index): ?Element {}
        public function namedItem(string $key): ?Element {}
                public function count(): int {}
                public function getIterator(): \Iterator
        {
            for ($i = 0; ($node = $this->item($i)) !== null; ++$i) {
                yield $i => $node;
            }
        }
    }
    enum AdjacentPosition : string
    {
        case BeforeBegin = "beforebegin";
        case AfterBegin = "afterbegin";
        case BeforeEnd = "beforeend";
        case AfterEnd = "afterend";
    }
    class Element extends Node implements ParentNode, ChildNode
    {
        public private(set) ?string $namespaceURI {
            get => $this->__read('namespaceURI');
        }
        public private(set) ?string $prefix {
            get => $this->__read('prefix');
        }
        public private(set) string $localName {
            get => $this->__read('localName');
        }
        public private(set) string $tagName {
            get => $this->__read('tagName');
        }
        public string $id {
            get => $this->__read('id');
            set {
                $this->__write('id', $value);
            }
        }
        public string $className {
            get => $this->__read('className');
            set {
                $this->__write('className', $value);
            }
        }
        public private(set) TokenList $classList {
            get => $this->__read('classList');
        }
                public function hasAttributes(): bool {}
        public private(set) NamedNodeMap $attributes {
            get => $this->__read('attributes');
        }
        public private(set) HTMLCollection $children {
            get => $this->__read('children');
        }
        public private(set) ?Element $firstElementChild {
            get => $this->__read('firstElementChild');
        }
        public private(set) ?Element $lastElementChild {
            get => $this->__read('lastElementChild');
        }
        public private(set) int $childElementCount {
            get => $this->__read('childElementCount');
        }
        public private(set) ?Element $previousElementSibling {
            get => $this->__read('previousElementSibling');
        }
        public private(set) ?Element $nextElementSibling {
            get => $this->__read('nextElementSibling');
        }
                public function getAttributeNames(): array {}
                public function getAttribute(string $qualifiedName): ?string {}
                public function getAttributeNS(?string $namespace, string $localName): ?string {}
                public function setAttribute(string $qualifiedName, string $value): void {}
                public function setAttributeNS(?string $namespace, string $qualifiedName, string $value): void {}
        public function removeAttribute(string $qualifiedName): void {}
                public function removeAttributeNS(?string $namespace, string $localName): void {}
                public function toggleAttribute(string $qualifiedName, ?bool $force = null): bool {}
                public function hasAttribute(string $qualifiedName): bool {}
                public function hasAttributeNS(?string $namespace, string $localName): bool {}
                public function getAttributeNode(string $qualifiedName): ?Attr {}
                public function getAttributeNodeNS(?string $namespace, string $localName): ?Attr {}
                public function setAttributeNode(Attr $attr) : ?Attr {}
        public function setAttributeNodeNS(Attr $attr) : ?Attr {}
        public function removeAttributeNode(Attr $attr) : Attr {}
        public function getElementsByTagName(string $qualifiedName): HTMLCollection {}
        public function getElementsByTagNameNS(?string $namespace, string $localName): HTMLCollection {}
        public function getElementsByClassName(string $classNames): HTMLCollection {}
        public function insertAdjacentElement(AdjacentPosition $where, Element $element): ?Element {}
        public function insertAdjacentText(AdjacentPosition $where, string $data): void {}
        public function insertAdjacentHTML(AdjacentPosition $where, string $string): void {}
                public function setIdAttribute(string $qualifiedName, bool $isId): void {}
        public function setIdAttributeNS(?string $namespace, string $qualifiedName, bool $isId): void {}
        public function setIdAttributeNode(Attr $attr, bool $isId): void {}
                public function remove(): void {}
                public function before(Node|string ...$nodes): void {}
                public function after(Node|string ...$nodes): void {}
                public function replaceWith(Node|string ...$nodes): void {}
                public function append(Node|string ...$nodes): void {}
                public function prepend(Node|string ...$nodes): void {}
                public function replaceChildren(Node|string ...$nodes): void {}
        public function querySelector(string $selectors): ?Element {}
        public function querySelectorAll(string $selectors): NodeList {}
        public function closest(string $selectors): ?Element {}
        public function matches(string $selectors): bool {}
        public string $innerHTML {
            get => $this->__read('innerHTML');
            set {
                $this->__write('innerHTML', $value);
            }
        }
        public string $outerHTML {
            get => $this->__read('outerHTML');
            set {
                $this->__write('outerHTML', $value);
            }
        }
        public string $substitutedNodeValue {
            get => $this->__read('substitutedNodeValue');
            set {
                $this->__write('substitutedNodeValue', $value);
            }
        }
                public function getInScopeNamespaces(): array {}
                public function getDescendantNamespaces(): array {}
        public function rename(?string $namespaceURI, string $qualifiedName): void {}
    }
    class HTMLElement extends Element
    {
    }
    class Attr extends Node
    {
        public private(set) ?string $namespaceURI {
            get => $this->__read('namespaceURI');
        }
        public private(set) ?string $prefix {
            get => $this->__read('prefix');
        }
        public private(set) string $localName {
            get => $this->__read('localName');
        }
        public private(set) string $name {
            get => $this->__read('name');
        }
        public string $value {
            get => $this->__read('value');
            set {
                $this->__write('value', $value);
            }
        }
        public private(set) ?Element $ownerElement {
            get => $this->__read('ownerElement');
        }
        public private(set) bool $specified {
            get => $this->__read('specified');
        }
                public function isId(): bool {}
                public function rename(?string $namespaceURI, string $qualifiedName): void {}
    }
    class CharacterData extends Node implements ChildNode
    {
        public private(set) ?Element $previousElementSibling {
            get => $this->__read('previousElementSibling');
        }
        public private(set) ?Element $nextElementSibling {
            get => $this->__read('nextElementSibling');
        }
        public string $data {
            get => $this->__read('data');
            set {
                $this->__write('data', $value);
            }
        }
        public private(set) int $length {
            get => $this->__read('length');
        }
                public function substringData(int $offset, int $count): string {}
        public function appendData(string $data): void {}
        public function insertData(int $offset, string $data): void {}
        public function deleteData(int $offset, int $count): void {}
        public function replaceData(int $offset, int $count, string $data): void {}
                public function remove(): void {}
                public function before(Node|string ...$nodes): void {}
                public function after(Node|string ...$nodes): void {}
                public function replaceWith(Node|string ...$nodes): void {}
    }
    class Text extends CharacterData
    {
                public function splitText(int $offset): Text {}
        public private(set) string $wholeText {
            get => $this->__read('wholeText');
        }
    }
    class CDATASection extends Text {}
    class ProcessingInstruction extends CharacterData
    {
        public private(set) string $target {
            get => $this->__read('target');
        }
    }
    class Comment extends CharacterData
    {
            }
    class DocumentType extends Node implements ChildNode
    {
        public private(set) string $name {
            get => $this->__read('name');
        }
        public private(set) DtdNamedNodeMap $entities {
            get => $this->__read('entities');
        }
        public private(set) DtdNamedNodeMap $notations {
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
                public function remove(): void {}
                public function before(Node|string ...$nodes): void {}
                public function after(Node|string ...$nodes): void {}
                public function replaceWith(Node|string ...$nodes): void {}
    }
    class DocumentFragment extends Node implements ParentNode
    {
        public private(set) HTMLCollection $children {
            get => $this->__read('children');
        }
        public private(set) ?Element $firstElementChild {
            get => $this->__read('firstElementChild');
        }
        public private(set) ?Element $lastElementChild {
            get => $this->__read('lastElementChild');
        }
        public private(set) int $childElementCount {
            get => $this->__read('childElementCount');
        }
                public function appendXml(string $data): bool {}
                public function append(Node|string ...$nodes): void {}
                public function prepend(Node|string ...$nodes): void {}
                public function replaceChildren(Node|string ...$nodes): void {}
                public function querySelector(string $selectors): ?Element {}
                public function querySelectorAll(string $selectors): NodeList {}
    }
    class Entity extends Node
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
    }
    class EntityReference extends Node {}
    class Notation extends Node
    {
        public private(set) string $publicId {
            get => $this->__read('publicId');
        }
        public private(set) string $systemId {
            get => $this->__read('systemId');
        }
    }
    abstract class Document extends Node implements ParentNode
    {
        public private(set) Implementation $implementation {
            get => $this->__read('implementation');
        }
        public string $URL {
            get => $this->__read('URL');
            set {
                $this->__write('URL', $value);
            }
        }
        public string $documentURI {
            get => $this->__read('documentURI');
            set {
                $this->__write('documentURI', $value);
            }
        }
        public string $characterSet {
            get => $this->__read('characterSet');
            set {
                $this->__write('characterSet', $value);
            }
        }
        public string $charset {
            get => $this->__read('charset');
            set {
                $this->__write('charset', $value);
            }
        }
        public string $inputEncoding {
            get => $this->__read('inputEncoding');
            set {
                $this->__write('inputEncoding', $value);
            }
        }
        public private(set) ?DocumentType $doctype {
            get => $this->__read('doctype');
        }
        public private(set) ?Element $documentElement {
            get => $this->__read('documentElement');
        }
        public private(set) HTMLCollection $children {
            get => $this->__read('children');
        }
        public private(set) ?Element $firstElementChild {
            get => $this->__read('firstElementChild');
        }
        public private(set) ?Element $lastElementChild {
            get => $this->__read('lastElementChild');
        }
        public private(set) int $childElementCount {
            get => $this->__read('childElementCount');
        }
                public function getElementsByTagName(string $qualifiedName): HTMLCollection {}
                public function getElementsByTagNameNS(?string $namespace, string $localName): HTMLCollection {}
                public function getElementsByClassName(string $classNames): HTMLCollection {}
        public function createElement(string $localName): Element {}
        public function createElementNS(?string $namespace, string $qualifiedName): Element {}
                public function createDocumentFragment(): DocumentFragment {}
                public function createTextNode(string $data): Text {}
                public function createCDATASection(string $data): CDATASection {}
                public function createComment(string $data): Comment {}
        public function createProcessingInstruction(string $target, string $data): ProcessingInstruction {}
        public function importNode(?Node $node, bool $deep = false): Node {}
        public function adoptNode(Node $node): Node {}
                public function createAttribute(string $localName): Attr {}
                public function createAttributeNS(?string $namespace, string $qualifiedName): Attr {}
                public function getElementById(string $elementId): ?Element {}
        public function registerNodeClass(string $baseClass, ?string $extendedClass): void {}
                public function schemaValidate(string $filename, int $flags = 0): bool {}
                public function schemaValidateSource(string $source, int $flags = 0): bool {}
                public function relaxNgValidate(string $filename): bool {}
                public function relaxNgValidateSource(string $source): bool {}
                public function append(Node|string ...$nodes): void {}
                public function prepend(Node|string ...$nodes): void {}
                public function replaceChildren(Node|string ...$nodes): void {}
        public function importLegacyNode(\DOMNode $node, bool $deep = false): Node {}
                public function querySelector(string $selectors): ?Element {}
                public function querySelectorAll(string $selectors): NodeList {}
        public ?HTMLElement $body {
            get => $this->__read('body');
            set {
                $this->__write('body', $value);
            }
        }
        public private(set) ?HTMLElement $head {
            get => $this->__read('head');
        }
        public string $title {
            get => $this->__read('title');
            set {
                $this->__write('title', $value);
            }
        }
    }
    final class HTMLDocument extends Document
    {
        public static function createEmpty(string $encoding = "UTF-8"): HTMLDocument {}
        public static function createFromFile(string $path, int $options = 0, ?string $overrideEncoding = null): HTMLDocument {}
        public static function createFromString(string $source, int $options = 0, ?string $overrideEncoding = null): HTMLDocument {}
                public function saveXml(?Node $node = null, int $options = 0): string|false {}
                public function saveXmlFile(string $filename, int $options = 0): int|false {}
        public function saveHtml(?Node $node = null): string {}
        public function saveHtmlFile(string $filename): int|false {}
        public function debugGetTemplateCount(): int {}
    }
    final class XMLDocument extends Document
    {
        public static function createEmpty(string $version = "1.0", string $encoding = "UTF-8"): XMLDocument {}
        public static function createFromFile(string $path, int $options = 0, ?string $overrideEncoding = null): XMLDocument {}
        public static function createFromString(string $source, int $options = 0, ?string $overrideEncoding = null): XMLDocument {}
        public private(set) string $xmlEncoding {
            get => $this->__read('xmlEncoding');
        }
        public bool $xmlStandalone {
            get => $this->__read('xmlStandalone');
            set {
                $this->__write('xmlStandalone', $value);
            }
        }
        public string $xmlVersion {
            get => $this->__read('xmlVersion');
            set {
                $this->__write('xmlVersion', $value);
            }
        }
        public bool $formatOutput {
            get => $this->__read('formatOutput');
            set {
                $this->__write('formatOutput', $value);
            }
        }
                public function createEntityReference(string $name): EntityReference {}
                public function validate(): bool {}
        public function xinclude(int $options = 0): int {}
        public function saveXml(?Node $node = null, int $options = 0): string|false {}
                public function saveXmlFile(string $filename, int $options = 0): int|false {}
    }
        final class TokenList implements \IteratorAggregate, \Countable
    {
        private function __read(string $name): mixed {}
        private function __write(string $name, mixed $value): void {}
                private function __construct() {}
        public private(set) int $length {
            get => $this->__read('length');
        }
        public function item(int $index): ?string {}
        public function contains(string $token): bool {}
        public function add(...$tokens): void {}
        public function remove(...$tokens): void {}
        public function toggle(string $token, ?bool $force = null): bool {}
        public function replace(string $token, string $newToken): bool {}
        public function supports(string $token): bool {}
        public string $value {
            get => $this->__read('value');
            set {
                $this->__write('value', $value);
            }
        }
        public function count(): int {}
        public function getIterator(): \Iterator
        {
            // As PHP's iterator over its set of tokens: after a token is
            // taken out it goes on with the first one still there of those
            // that followed, and after all are replaced with the next place.
            $seen = [];
            $current = null;
            $given = -1;
            return new \InternalIterator(function (int &$at) use (&$seen, &$current, &$given) {
                $all = [];
                for ($i = 0; ($token = $this->item($i)) !== null; ++$i) {
                    $all[] = $token;
                }
                // Reading a step again moves nothing.
                if ($at === $given) {
                    return $all[$at] ?? null;
                }
                if ($at > 0 && \array_intersect($seen, $all) !== []) {
                    $found = \array_search($current, $all, true);
                    $at = \count($all);
                    if ($found !== false) {
                        $at = $found + 1;
                    } else {
                        foreach (\array_slice($seen, \array_search($current, $seen, true) + 1) as $next) {
                            if (($found = \array_search($next, $all, true)) !== false) {
                                $at = $found;
                                break;
                            }
                        }
                    }
                }
                $seen = $all;
                $given = $at;
                return $current = $all[$at] ?? null;
            }, true);
        }
    }
        readonly final class NamespaceInfo
    {
        public ?string $prefix;
        public ?string $namespaceURI;
        public Element $element;
                private function __construct() {}
    }
        final class XPath
    {
        public function __clone() { throw new \Error('Trying to clone an uncloneable object of class ' . static::class); }
        public function __sleep(): array { throw new \Exception("Serialization of '" . static::class . "' is not allowed"); }
        public function __wakeup(): void { throw new \Exception("Unserialization of '" . static::class . "' is not allowed"); }
        private function __read(string $name): mixed {}
        private function __write(string $name, mixed $value): void {}
        public private(set) Document $document {
            get => $this->__read('document');
        }
        public bool $registerNodeNamespaces {
            get => $this->__read('registerNodeNamespaces');
            set {
                $this->__write('registerNodeNamespaces', $value);
            }
        }
        public function __construct(Document $document, bool $registerNodeNS = true) {}
        public function evaluate(string $expression, ?Node $contextNode = null, bool $registerNodeNS = true): null|bool|float|string|NodeList {}
        public function query(string $expression, ?Node $contextNode = null, bool $registerNodeNS = true): NodeList {}
                public function registerNamespace(string $prefix, string $namespace): bool {}
                public function registerPhpFunctions(string|array|null $restrict = null): void {}
                public function registerPhpFunctionNS(string $namespaceURI, string $name, callable $callable): void {}
                public static function quote(string $str): string {}
    }
}

