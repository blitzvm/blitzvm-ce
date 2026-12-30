<?php
// SplFileInfo and the directory iterators, after php-src 8.6 ext/spl/spl_directory.c
// (BSD-3-Clause, The PHP Group and Contributors). Properties starting with __ are not PHP's.

class SplFileInfo implements Stringable
{
    // spl_filesystem_object: path and file_name, plus the classes used by getFileInfo/openFile.
    protected ?string $__path = null;
    // Where the include path found the file of a `SplFileObject`.
    protected ?string $__opened = null;
    protected ?string $__file = null;
    protected string $__infoClass = 'SplFileInfo';
    protected string $__fileClass = 'SplFileObject';
    protected ?array $__ents = null;
    protected int $__ptr = 0;
    protected string $__entry = '';
    protected int $__index = 0;
    protected int $__dflags = 0;
    protected ?string $__subPath = null;
    protected ?array $__glob = null;
    protected mixed $__stream = null;

    // spl_filesystem_info_set_filename
    public function __construct(string $filename)
    {
        if (str_contains($filename, "\0")) {
            throw new ValueError('SplFileInfo::__construct(): Argument #1 ($filename) must not contain any null bytes');
        }
        $len = strlen($filename);
        if ($len > 1 && $filename[$len - 1] === '/') {
            $this->__setFilename($filename);

            return;
        }
        $this->__file = $filename;
        $slash = strrpos($filename, '/');
        $this->__path = $slash === false ? '' : substr($filename, 0, $slash);
    }

    // spl_filesystem_info_set_filename
    protected function __setFilename(string $path): void
    {
        $len = strlen($path);
        if ($len > 1 && $path[$len - 1] === '/') {
            do {
                $len--;
            } while ($len > 1 && $path[$len - 1] === '/');
            $this->__file = substr($path, 0, $len);
        } else {
            $this->__file = $path;
        }
        while ($len > 1 && $path[$len - 1] !== '/') {
            $len--;
        }
        if ($len) {
            $len--;
        }
        $this->__path = substr($path, 0, $len);
    }

    // spl_filesystem_object_get_path
    protected function __getPath(): ?string
    {
        if ($this->__glob !== null) {
            $cur = $this->__glob[$this->__ptr - 1] ?? null;
            if ($cur === null) {
                return null;
            }
            $slash = strrpos($cur, '/');
            $dir = $slash === false ? '' : substr($cur, 0, $slash);

            return $dir === '' ? null : $dir;
        }

        return $this->__path;
    }

    // spl_filesystem_object_get_file_name
    protected function __getFileName(): string
    {
        if ($this->__file !== null) {
            return $this->__file;
        }
        if ($this->__ents === null) {
            throw new Error('Object not initialized');
        }
        $path = $this->__getPath();
        $name = $this->__entry;
        if ($path === null) {
            return $this->__file = $name;
        }

        return $this->__file = $path . '/' . $name;
    }

    // spl_filesystem_object_get_pathname
    protected function __getPathname(): ?string
    {
        if ($this->__ents !== null) {
            if ($this->__entry !== '') {
                return $this->__getFileName();
            }

            return null;
        }

        return $this->__file;
    }

    // The part of file_name after path (getFilename/getBasename/getExtension of a plain SplFileInfo).
    private function __nameOnly(): string
    {
        if ($this->__file === null) {
            throw new Error('Object not initialized');
        }
        $path = $this->__getPath();
        if ($path !== null && $path !== '' && strlen($path) < strlen($this->__file)) {
            return substr($this->__file, strlen($path) + 1);
        }

        return $this->__file;
    }

    public function getPath(): string
    {
        if ($this->__glob === null) {
            return $this->__path ?? '';
        }

        return $this->__getPath() ?? '';
    }

    public function getFilename(): string
    {
        $file = $this->__file;
        if ($file === null || $this->__glob !== null) {
            return $this->__nameOnly();
        }
        $path = $this->__path;
        if ($path !== null && $path !== '' && strlen($path) < strlen($file)) {
            return substr($file, strlen($path) + 1);
        }

        return $file;
    }

    public function getExtension(): string
    {
        $base = basename($this->__nameOnly());
        $pos = strrpos($base, '.');

        return $pos === false ? '' : substr($base, $pos + 1);
    }

    public function getBasename(string $suffix = ''): string
    {
        return basename($this->__nameOnly(), $suffix);
    }

    public function getPathname(): string
    {
        if ($this->__ents === null) {
            return $this->__file ?? '';
        }

        return $this->__getPathname() ?? '';
    }

    // A failed stat is an exception and no warning.
    private function __stat(string $method, string $function, bool $link = false): mixed
    {
        $file = $this->__getFileName();
        // php_stat answers false for no name at all.
        if ($file === '') {
            return false;
        }
        if (file_exists($file) || ($link && is_link($file))) {
            return $function($file);
        }
        throw new RuntimeException('SplFileInfo::' . $method . '(): ' . ($link ? 'Lstat' : 'stat') . ' failed for ' . $file);
    }

    public function getPerms(): int|false
    {
        return $this->__stat('getPerms', 'fileperms');
    }

    public function getInode(): int|false
    {
        return $this->__stat('getInode', 'fileinode');
    }

    public function getSize(): int|false
    {
        return $this->__stat('getSize', 'filesize');
    }

    public function getOwner(): int|false
    {
        return $this->__stat('getOwner', 'fileowner');
    }

    public function getGroup(): int|false
    {
        return $this->__stat('getGroup', 'filegroup');
    }

    public function getATime(): int|false
    {
        return $this->__stat('getATime', 'fileatime');
    }

    public function getMTime(): int|false
    {
        return $this->__stat('getMTime', 'filemtime');
    }

    public function getCTime(): int|false
    {
        return $this->__stat('getCTime', 'filectime');
    }

    public function getType(): string|false
    {
        return $this->__stat('getType', 'filetype', true);
    }

    public function isWritable(): bool
    {
        return is_writable($this->__file ?? $this->__getFileName());
    }

    public function isReadable(): bool
    {
        return is_readable($this->__file ?? $this->__getFileName());
    }

    public function isExecutable(): bool
    {
        return is_executable($this->__file ?? $this->__getFileName());
    }

    public function isFile(): bool
    {
        return is_file($this->__file ?? $this->__getFileName());
    }

    public function isDir(): bool
    {
        return is_dir($this->__file ?? $this->__getFileName());
    }

    public function isLink(): bool
    {
        return is_link($this->__file ?? $this->__getFileName());
    }

    public function getLinkTarget(): string|false
    {
        $file = $this->__getFileName();
        if ($file === '') {
            throw new ValueError('Filename must not be empty');
        }
        $target = @readlink($file);
        if ($target === false) {
            $why = file_exists($file) ? 'Invalid argument' : 'No such file or directory';
            throw new RuntimeException("Unable to read link $file, error: $why");
        }

        return $target;
    }

    public function getRealPath(): string|false
    {
        if ($this->__ents !== null && $this->__file === null && $this->__entry !== '') {
            $this->__getFileName();
        }
        $file = $this->__opened ?? $this->__file;
        // A directory with no entry: the working directory.
        if ($file === null && $this->__ents !== null) {
            return realpath('');
        }

        return $file !== null ? realpath($file) : false;
    }

    // spl_filesystem_object_create_type(SPL_FS_INFO)
    public function getFileInfo(?string $class = null): SplFileInfo
    {
        $class ??= $this->__infoClass;
        if ($this->__ents !== null && $this->__entry === '') {
            throw new RuntimeException('Could not open file');
        }

        return new $class($this->__getFileName());
    }

    public function getPathInfo(?string $class = null): ?SplFileInfo
    {
        if ($class === null) {
            $class = $this->__infoClass;
        } elseif (!is_a($class, SplFileInfo::class, true)) {
            throw new TypeError('SplFileInfo::getPathInfo(): Argument #1 ($class) must be a class name derived from SplFileInfo or null, ' . $class . ' given');
        }
        $path = $this->__getPathname();
        if ($path !== null && $path !== '') {
            return new $class(dirname($path));
        }

        return null;
    }

    // spl_filesystem_object_create_type(SPL_FS_FILE)
    public function openFile(string $mode = 'r', bool $useIncludePath = false, $context = null): SplFileObject
    {
        if ($this->__ents !== null && $this->__entry === '') {
            throw new RuntimeException('Could not open file');
        }
        if ($context !== null && !\is_resource($context)) {
            throw new TypeError('SplFileInfo::openFile(): Argument #3 ($context) must be of type resource or null, ' . \get_debug_type($context) . ' given');
        }
        $class = $this->__fileClass;

        return new $class($this->__getFileName(), $mode, $useIncludePath, $context);
    }

    // Z_PARAM_CLASS with a base class (zend_parse_arg_class): the name must resolve and derive from it.
    private function __classArg(string $class, string $base, string $method): string
    {
        if (!is_a($class, $base, true)) {
            throw new TypeError('SplFileInfo::' . $method . '(): Argument #1 ($class) must be a class name derived from ' . $base . ', "' . $class . '" given');
        }

        return $class;
    }

    public function setFileClass(string $class = SplFileObject::class): void
    {
        $this->__fileClass = $this->__classArg($class, SplFileObject::class, 'setFileClass');
    }

    public function setInfoClass(string $class = SplFileInfo::class): void
    {
        $this->__infoClass = $this->__classArg($class, SplFileInfo::class, 'setInfoClass');
    }

    public function __toString(): string
    {
        return $this->getPathname();
    }

    public function __debugInfo(): array
    {
        $out = __spl_debug_iterator($this);
        $path = $this->__getPathname();
        $out["\0SplFileInfo\0pathName"] = $path ?? '';
        if ($this->__file !== null) {
            $dir = $this->__getPath();
            $out["\0SplFileInfo\0fileName"] = ($dir !== null && $dir !== '' && strlen($dir) < strlen($this->__file))
                ? substr($this->__file, strlen($dir) + 1) : $this->__file;
        }

        return $out;
    }

    final public function _bad_state_ex(): void
    {
        throw new Error('The parent constructor was not called: the object is in an invalid state');
    }
}

class DirectoryIterator extends SplFileInfo implements SeekableIterator
{
    public function __construct(string $directory)
    {
        $this->__dirConstruct($directory, 0, 'DirectoryIterator', false);
    }

    // spl_filesystem_dir_read: the next readdir entry, '' at the end.
    protected function __dirRead(): void
    {
        $this->__file = null;
        $this->__entry = isset($this->__ents[$this->__ptr]) ? $this->__ents[$this->__ptr++] : '';
    }

    protected function __dirSkipDots(): bool
    {
        return ($this->__dflags & FilesystemIterator::SKIP_DOTS) !== 0;
    }

    // spl_filesystem_dir_open
    protected function __dirOpen(string $path, string $caller): void
    {
        $list = [];
        if (str_starts_with($path, 'glob://')) {
            $matches = glob(substr($path, 7)) ?: [];
            $this->__glob = $matches;
            foreach ($matches as $m) {
                $list[] = basename($m);
            }
            $this->__path = $path;
        } else {
            $why = null;
            set_error_handler(static function ($no, $message) use (&$why) {
                $why ??= $message;

                return true;
            });
            try {
                $h = opendir($path);
            } finally {
                restore_error_handler();
            }
            if ($h === false) {
                $why = substr((string) $why, strpos((string) $why, 'Failed to open directory'));
                throw new UnexpectedValueException($caller . '::__construct(): ' . $why);
            }
            while (($name = readdir($h)) !== false) {
                $list[] = $name;
            }
            closedir($h);
            $len = strlen($path);
            $this->__path = ($len > 1 && $path[$len - 1] === '/') ? substr($path, 0, $len - 1) : $path;
        }
        $this->__ents = $list;
        $this->__ptr = 0;
        $this->__index = 0;
        $this->__file = null;
        do {
            $this->__dirRead();
        } while ($this->__dirSkipDots() && $this->__entry !== '' && ($this->__entry === '.' || $this->__entry === '..'));
    }

    // spl_filesystem_object_construct
    protected function __dirConstruct(string $path, int $flags, string $caller, bool $glob, bool $hasFlags = false, int $defaults = 0): void
    {
        if ($path === '') {
            throw new ValueError($caller . '::__construct(): Argument #1 ($' . ($glob ? 'pattern' : 'directory') . ') must not be empty');
        }
        if (str_contains($path, "\0")) {
            throw new ValueError($caller . '::__construct(): Argument #1 ($' . ($glob ? 'pattern' : 'directory') . ') must not contain any null bytes');
        }
        if ($this->__path !== null) {
            throw new Error('Directory object is already initialized');
        }
        $this->__dflags = $flags;
        if ($glob && !str_starts_with($path, 'glob://')) {
            $path = 'glob://' . $path;
        }
        $this->__dirOpen($path, $caller);
    }

    public function getFilename(): string
    {
        if ($this->__ents === null) {
            $this->__dirCheck();
        }

        return $this->__entry;
    }

    public function getExtension(): string
    {
        $this->__dirCheck();
        $base = basename($this->__entry);
        $pos = strrpos($base, '.');

        return $pos === false ? '' : substr($base, $pos + 1);
    }

    public function getBasename(string $suffix = ''): string
    {
        $this->__dirCheck();

        return basename($this->__entry, $suffix);
    }

    protected function __dirCheck(): void
    {
        if ($this->__ents === null) {
            throw new Error('Object not initialized');
        }
    }

    public function isDot(): bool
    {
        $this->__dirCheck();

        return $this->__entry === '.' || $this->__entry === '..';
    }

    public function rewind(): void
    {
        $this->__dirCheck();
        $this->__index = 0;
        $this->__ptr = 0;
        $this->__dirRead();
    }

    public function valid(): bool
    {
        if ($this->__ents === null) {
            $this->__dirCheck();
        }

        return $this->__entry !== '';
    }

    public function key(): int|string
    {
        if ($this->__ents === null) {
            $this->__dirCheck();
        }

        return $this->__index;
    }

    public function current(): string|SplFileInfo|static
    {
        if ($this->__ents === null) {
            $this->__dirCheck();
        }

        return $this;
    }

    // spl_filesystem_dir_read until an entry that is not skipped, written out.
    public function next(): void
    {
        $ents = $this->__ents;
        if ($ents === null) {
            $this->__dirCheck();
        }
        $this->__index++;
        $skip = ($this->__dflags & FilesystemIterator::SKIP_DOTS) !== 0;
        $ptr = $this->__ptr;
        do {
            if (isset($ents[$ptr])) {
                $entry = $ents[$ptr++];
            } else {
                $entry = '';
            }
        } while ($skip && ($entry === '.' || $entry === '..'));
        $this->__ptr = $ptr;
        $this->__entry = $entry;
        $this->__file = null;
    }

    public function seek(int $offset): void
    {
        $this->__dirCheck();
        if ($this->__index > $offset) {
            $this->rewind();
        }
        while ($this->__index < $offset) {
            if (!$this->valid()) {
                throw new OutOfBoundsException("Seek position $offset is out of range");
            }
            $this->next();
        }
    }

    public function __toString(): string
    {
        return $this->getFilename();
    }

    public function __debugInfo(): array
    {
        $out = parent::__debugInfo();
        $out["\0DirectoryIterator\0glob"] = $this->__glob === null ? false : $this->__path;
        $out["\0RecursiveDirectoryIterator\0subPathName"] = $this->__subPath ?? '';

        return $out;
    }
}

class FilesystemIterator extends DirectoryIterator
{
    public const CURRENT_MODE_MASK = 240;
    public const CURRENT_AS_PATHNAME = 32;
    public const CURRENT_AS_FILEINFO = 0;
    public const CURRENT_AS_SELF = 16;
    public const KEY_MODE_MASK = 3840;
    public const KEY_AS_PATHNAME = 0;
    public const FOLLOW_SYMLINKS = 16384;
    public const KEY_AS_FILENAME = 256;
    public const NEW_CURRENT_AND_KEY = 256;
    public const OTHER_MODE_MASK = 28672;
    public const SKIP_DOTS = 4096;
    public const UNIX_PATHS = 8192;

    public function __construct(string $directory, int $flags = FilesystemIterator::KEY_AS_PATHNAME | FilesystemIterator::CURRENT_AS_FILEINFO | FilesystemIterator::SKIP_DOTS)
    {
        $this->__dirConstruct($directory, $flags, 'FilesystemIterator', false);
    }

    public function rewind(): void
    {
        $this->__index = 0;
        $ents = $this->__ents;
        $skip = ($this->__dflags & self::SKIP_DOTS) !== 0;
        $ptr = 0;
        do {
            if (isset($ents[$ptr])) {
                $entry = $ents[$ptr++];
            } else {
                $entry = '';
            }
        } while ($skip && ($entry === '.' || $entry === '..'));
        $this->__ptr = $ptr;
        $this->__entry = $entry;
        $this->__file = null;
    }

    public function key(): string
    {
        if (($this->__dflags & self::KEY_MODE_MASK) === self::KEY_AS_FILENAME) {
            return $this->__entry;
        }

        return $this->__file ?? $this->__getFileName();
    }

    // spl_filesystem_object_create_type: php makes the info object itself and does not call an overridden getFileInfo().
    public function current(): string|SplFileInfo|static
    {
        $mode = $this->__dflags & self::CURRENT_MODE_MASK;
        if ($mode === self::CURRENT_AS_FILEINFO) {
            if ($this->__entry === '' && $this->__ents !== null) {
                throw new RuntimeException('Could not open file');
            }
            $class = $this->__infoClass;

            return new $class($this->__file ?? $this->__getFileName());
        }
        if ($mode === self::CURRENT_AS_PATHNAME) {
            return $this->__file ?? $this->__getFileName();
        }

        return $this;
    }

    public function getFlags(): int
    {
        return $this->__dflags & (self::KEY_MODE_MASK | self::CURRENT_MODE_MASK | self::OTHER_MODE_MASK);
    }

    public function setFlags(int $flags): void
    {
        $mask = self::KEY_MODE_MASK | self::CURRENT_MODE_MASK | self::OTHER_MODE_MASK;
        $this->__dflags = ($this->__dflags & ~$mask) | ($flags & $mask);
    }
}

class RecursiveDirectoryIterator extends FilesystemIterator implements RecursiveIterator
{
    public function __construct(string $directory, int $flags = FilesystemIterator::KEY_AS_PATHNAME | FilesystemIterator::CURRENT_AS_FILEINFO)
    {
        $this->__dirConstruct($directory, $flags, 'RecursiveDirectoryIterator', false);
    }

    public function hasChildren(bool $allowLinks = false): bool
    {
        $entry = $this->__entry;
        if ($entry === '' || $entry === '.' || $entry === '..') {
            return false;
        }
        $file = $this->__file ?? $this->__getFileName();
        if (is_link($file) && !$allowLinks && !($this->__dflags & self::FOLLOW_SYMLINKS)) {
            return false;
        }

        return is_dir($file);
    }

    public function getChildren(): RecursiveDirectoryIterator
    {
        $file = $this->__getFileName();
        $child = new static($file, $this->__dflags);
        $child->__subPath = ($this->__subPath !== null && $this->__subPath !== '')
            ? $this->__subPath . '/' . $this->__entry : $this->__entry;
        $child->__infoClass = $this->__infoClass;
        $child->__fileClass = $this->__fileClass;

        return $child;
    }

    public function getSubPath(): string
    {
        return $this->__subPath ?? '';
    }

    public function getSubPathname(): string
    {
        if ($this->__subPath !== null) {
            return $this->__subPath . '/' . $this->__entry;
        }

        return $this->__entry;
    }
}

class GlobIterator extends FilesystemIterator implements Countable
{
    public function __construct(string $pattern, int $flags = FilesystemIterator::KEY_AS_PATHNAME | FilesystemIterator::CURRENT_AS_FILEINFO)
    {
        $this->__dirConstruct($pattern, $flags, 'GlobIterator', true);
    }

    public function count(): int
    {
        if ($this->__glob === null) {
            throw new Error('GlobIterator is not initialized');
        }

        return count($this->__glob);
    }
}
