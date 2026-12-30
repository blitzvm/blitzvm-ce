<?php
// The classes of ext/tidy. Their methods are written in Rust. The
// __toString() methods stand in for PHP's string casts of these objects.

/** @not-serializable */
class tidy
{
    public ?string $errorBuffer = null;
    public ?string $value = null;

    public function __construct(?string $filename = null, array|string|null $config = null, ?string $encoding = null, bool $useIncludePath = false) {}
    public function getOpt(string $option): string|int|bool {}
    public function cleanRepair(): bool {}
    public function parseFile(string $filename, array|string|null $config = null, ?string $encoding = null, bool $useIncludePath = false): bool {}
    public function parseString(string $string, array|string|null $config = null, ?string $encoding = null): bool {}
    public static function repairString(string $string, array|string|null $config = null, ?string $encoding = null): string|false {}
    public static function repairFile(string $filename, array|string|null $config = null, ?string $encoding = null, bool $useIncludePath = false): string|false {}
    public function diagnose(): bool {}
    public function getRelease(): string {}
    public function getConfig(): array {}
    public function getStatus(): int {}
    public function getHtmlVer(): int {}
    public function getOptDoc(string $option): string|false {}
    public function isXhtml(): bool {}
    public function isXml(): bool {}
    public function root(): ?tidyNode {}
    public function head(): ?tidyNode {}
    public function html(): ?tidyNode {}
    public function body(): ?tidyNode {}
    public function __toString(): string {}
    public function __serialize(): array { throw new Exception("Serialization of 'tidy' is not allowed"); }
    public function __unserialize(array $data): void { throw new Exception("Unserialization of 'tidy' is not allowed"); }
}

/** @not-serializable */
final class tidyNode
{
    public readonly string $value;
    public readonly string $name;
    public readonly int $type;
    public readonly int $line;
    public readonly int $column;
    public readonly bool $proprietary;
    public readonly ?int $id;
    public readonly ?array $attribute;
    public readonly ?array $child;

    private function __construct() {}
    public function hasChildren(): bool {}
    public function hasSiblings(): bool {}
    public function isComment(): bool {}
    public function isHtml(): bool {}
    public function isText(): bool {}
    public function isJste(): bool {}
    public function isAsp(): bool {}
    public function isPhp(): bool {}
    public function getParent(): ?tidyNode {}
    public function getPreviousSibling(): ?tidyNode {}
    public function getNextSibling(): ?tidyNode {}
    public function __toString(): string {}
    public function __serialize(): array { throw new Exception("Serialization of 'tidyNode' is not allowed"); }
    public function __unserialize(array $data): void { throw new Exception("Unserialization of 'tidyNode' is not allowed"); }
}
