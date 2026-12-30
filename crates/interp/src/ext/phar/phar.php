<?php
// The classes of ext/phar. The methods without a body are native; so are the
// private ones the others here are built on.

class PharException extends Exception {}

class Phar extends RecursiveDirectoryIterator implements Countable, ArrayAccess {
    public const int BZ2 = 8192;
    public const int GZ = 4096;
    public const int NONE = 0;
    public const int PHAR = 1;
    public const int TAR = 2;
    public const int ZIP = 3;
    public const int COMPRESSED = 61440;
    public const int PHP = 0;
    public const int PHPS = 1;
    public const int MD5 = 1;
    public const int OPENSSL = 16;
    public const int OPENSSL_SHA256 = 17;
    public const int OPENSSL_SHA512 = 18;
    public const int SHA1 = 2;
    public const int SHA256 = 3;
    public const int SHA512 = 4;

    public function __construct(string $filename, int $flags = FilesystemIterator::SKIP_DOTS | FilesystemIterator::UNIX_PATHS, ?string $alias = null) {
        parent::__construct($this->__open($filename, $alias), $flags);
        $this->setInfoClass(PharFileInfo::class);
    }

    private function __open(string $filename, ?string $alias = null, int $format = 0): string {}
    private function __exists(string $localName, bool $directories): bool {}
    private function __url(string $localName): string {}

    public function __destruct() {}

    public function count(int $mode = COUNT_NORMAL): int {}
    public function getAlias(): ?string {}
    public function getPath(): string {}
    public function getVersion(): string {}
    public function getStub(): string {}
    public function getModified(): bool {}
    public function getSignature(): array|false {}
    public function isFileFormat(int $format): bool {}
    public function isCompressed(): int|false {}
    public function isWritable(): bool {}
    public function isBuffering(): bool {}
    public function startBuffering(): void {}
    public function stopBuffering(): void {}
    public function setStub($stub, int $length = -1): true {}
    public function setDefaultStub(?string $index = null, ?string $webIndex = null): true {}
    public function setAlias(string $alias): true {}
    public function setSignatureAlgorithm(int $algo, #[\SensitiveParameter] ?string $privateKey = null): void {}
    public function hasMetadata(): bool {}
    public function getMetadata(array $unserializeOptions = []): mixed {}
    public function setMetadata(mixed $metadata): void {}
    public function delMetadata(): true {}
    public function addEmptyDir(string $directory): void {}
    public function addFile(string $filename, ?string $localName = null): void {}
    public function addFromString(string $localName, string $contents): void {}
    public function offsetSet($localName, $value): void {}
    public function offsetUnset($localName): void {}
    public function copy(string $from, string $to): true {}
    public function delete(string $localName): true {}
    public function compressFiles(int $compression): void {}
    public function decompressFiles(): true {}
    public function compress(int $compression, ?string $extension = null): ?Phar {}
    public function decompress(?string $extension = null): ?Phar {}
    public function convertToExecutable(?int $format = null, ?int $compression = null, ?string $extension = null): ?Phar {}
    public function convertToData(?int $format = null, ?int $compression = null, ?string $extension = null): ?PharData {}
    public function extractTo(string $directory, array|string|null $files = null, bool $overwrite = false): bool {}
    public function buildFromIterator(Traversable $iterator, ?string $baseDirectory = null): array {}

    public function buildFromDirectory(string $directory, string $pattern = ""): array {
        if (!$this instanceof PharData && !Phar::canWrite()) {
            throw new UnexpectedValueException('Cannot write to archive - write operations restricted by INI setting');
        }
        $files = new RecursiveIteratorIterator(new RecursiveDirectoryIterator($directory, FilesystemIterator::SKIP_DOTS | FilesystemIterator::UNIX_PATHS));
        if ($pattern !== '') {
            $files = new RegexIterator($files, $pattern);
        }
        return $this->buildFromIterator($files, $directory);
    }

    public function offsetExists($localName): bool {
        if (is_array($localName)) {
            throw new TypeError(__METHOD__ . '(): Argument #1 ($localName) must be of type string, array given');
        }
        return $this->__exists((string) $localName, is_a($this->getInfoClassName(), PharFileInfo::class, true));
    }

    public function offsetGet($localName): SplFileInfo {
        if (is_array($localName)) {
            throw new TypeError(__METHOD__ . '(): Argument #1 ($localName) must be of type string, array given');
        }
        $url = $this->__url((string) $localName);
        $class = $this->getInfoClassName();
        return new $class($url);
    }

    private function getInfoClassName(): string {
        return $this->__infoClass;
    }

    public static function mapPhar(?string $alias = null, int $offset = 0): bool {}
    public static function loadPhar(string $filename, ?string $alias = null): bool {}
    final public static function running(bool $returnPhar = true): string {}
    final public static function mount(string $pharPath, string $externalPath): void {}
    final public static function unlinkArchive(string $filename): true {}
    final public static function createDefaultStub(?string $index = null, ?string $webIndex = null): string {}
    final public static function apiVersion(): string {}
    final public static function canCompress(int $compression = 0): bool {}
    final public static function canWrite(): bool {}
    final public static function getSupportedSignatures(): array {}
    final public static function getSupportedCompression(): array {}
    final public static function interceptFileFuncs(): void {}
    final public static function isValidPharFilename(string $filename, bool $executable = true): bool {}
    final public static function mungServer(array $variables): void {}
    final public static function webPhar(?string $alias = null, ?string $index = null, ?string $fileNotFoundScript = null, array $mimeTypes = [], mixed $rewrite = null): void {
        $__file = self::__web($alias, $index, $fileNotFoundScript, $mimeTypes, $rewrite);
        if ($__file !== null) {
            include $__file;
            exit;
        }
    }
    private static function __web(?string $alias, ?string $index, ?string $fileNotFoundScript, array $mimeTypes, mixed $rewrite): ?string {}
}

class PharData extends RecursiveDirectoryIterator implements Countable, ArrayAccess {
    public function __construct(string $filename, int $flags = FilesystemIterator::SKIP_DOTS | FilesystemIterator::UNIX_PATHS, ?string $alias = null, int $format = 0) {
        parent::__construct($this->__open($filename, $alias, $format), $flags);
        $this->setInfoClass(PharFileInfo::class);
    }

    private function __open(string $filename, ?string $alias = null, int $format = 0): string {}
    private function __exists(string $localName, bool $directories): bool {}
    private function __url(string $localName): string {}

    public function __destruct() {}

    public function count(int $mode = COUNT_NORMAL): int {}
    public function getAlias(): ?string {}
    public function getPath(): string {}
    public function getVersion(): string {}
    public function getStub(): string {}
    public function getModified(): bool {}
    public function getSignature(): array|false {}
    public function isFileFormat(int $format): bool {}
    public function isCompressed(): int|false {}
    public function isWritable(): bool {}
    public function isBuffering(): bool {}
    public function startBuffering(): void {}
    public function stopBuffering(): void {}
    public function setStub($stub, int $length = -1): true {}
    public function setDefaultStub(?string $index = null, ?string $webIndex = null): bool {}
    public function setAlias(string $alias): bool {}
    public function setSignatureAlgorithm(int $algo, #[\SensitiveParameter] ?string $privateKey = null): void {}
    public function hasMetadata(): bool {}
    public function getMetadata(array $unserializeOptions = []): mixed {}
    public function setMetadata(mixed $metadata): void {}
    public function delMetadata(): true {}
    public function addEmptyDir(string $directory): void {}
    public function addFile(string $filename, ?string $localName = null): void {}
    public function addFromString(string $localName, string $contents): void {}
    public function offsetSet($localName, $value): void {}
    public function offsetUnset($localName): void {}
    public function copy(string $from, string $to): true {}
    public function delete(string $localName): true {}
    public function compressFiles(int $compression): void {}
    public function decompressFiles(): true {}
    public function compress(int $compression, ?string $extension = null): ?PharData {}
    public function decompress(?string $extension = null): ?PharData {}
    public function convertToExecutable(?int $format = null, ?int $compression = null, ?string $extension = null): ?Phar {}
    public function convertToData(?int $format = null, ?int $compression = null, ?string $extension = null): ?PharData {}
    public function extractTo(string $directory, array|string|null $files = null, bool $overwrite = false): bool {}
    public function buildFromIterator(Traversable $iterator, ?string $baseDirectory = null): array {}

    public function buildFromDirectory(string $directory, string $pattern = ""): array {
        if (!$this instanceof PharData && !Phar::canWrite()) {
            throw new UnexpectedValueException('Cannot write to archive - write operations restricted by INI setting');
        }
        $files = new RecursiveIteratorIterator(new RecursiveDirectoryIterator($directory, FilesystemIterator::SKIP_DOTS | FilesystemIterator::UNIX_PATHS));
        if ($pattern !== '') {
            $files = new RegexIterator($files, $pattern);
        }
        return $this->buildFromIterator($files, $directory);
    }

    public function offsetExists($localName): bool {
        if (is_array($localName)) {
            throw new TypeError(__METHOD__ . '(): Argument #1 ($localName) must be of type string, array given');
        }
        return $this->__exists((string) $localName, is_a($this->getInfoClassName(), PharFileInfo::class, true));
    }

    public function offsetGet($localName): SplFileInfo {
        if (is_array($localName)) {
            throw new TypeError(__METHOD__ . '(): Argument #1 ($localName) must be of type string, array given');
        }
        $url = $this->__url((string) $localName);
        $class = $this->getInfoClassName();
        return new $class($url);
    }

    private function getInfoClassName(): string {
        return $this->__infoClass;
    }

    public static function mapPhar(?string $alias = null, int $offset = 0): bool {}
    public static function loadPhar(string $filename, ?string $alias = null): bool {}
    final public static function running(bool $returnPhar = true): string {}
    final public static function mount(string $pharPath, string $externalPath): void {}
    final public static function unlinkArchive(string $filename): true {}
    final public static function createDefaultStub(?string $index = null, ?string $webIndex = null): string {}
    final public static function apiVersion(): string {}
    final public static function canCompress(int $compression = 0): bool {}
    final public static function canWrite(): bool {}
    final public static function getSupportedSignatures(): array {}
    final public static function getSupportedCompression(): array {}
    final public static function interceptFileFuncs(): void {}
    final public static function isValidPharFilename(string $filename, bool $executable = true): bool {}
    final public static function mungServer(array $variables): void {}
    final public static function webPhar(?string $alias = null, ?string $index = null, ?string $fileNotFoundScript = null, array $mimeTypes = [], mixed $rewrite = null): void {
        $__file = self::__web($alias, $index, $fileNotFoundScript, $mimeTypes, $rewrite);
        if ($__file !== null) {
            include $__file;
            exit;
        }
    }
    private static function __web(?string $alias, ?string $index, ?string $fileNotFoundScript, array $mimeTypes, mixed $rewrite): ?string {}
}

class PharFileInfo extends SplFileInfo {
    public function __construct(string $filename) {
        parent::__construct($this->__open($filename));
    }

    private function __open(string $filename): string {}

    public function __destruct() {}

    public function chmod(int $perms): void {}
    public function compress(int $compression): true {}
    public function decompress(): true {}
    public function delMetadata(): true {}
    public function getCompressedSize(): int {}
    public function getCRC32(): int {}
    public function getContent(): string {}
    public function getMetadata(array $unserializeOptions = []): mixed {}
    public function getPharFlags(): int {}
    public function hasMetadata(): bool {}
    public function isCompressed(?int $compression = null): bool {}
    public function isCRCChecked(): bool {}
    public function setMetadata(mixed $metadata): void {}
}
