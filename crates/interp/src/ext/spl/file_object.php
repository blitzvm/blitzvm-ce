<?php
// SplFileObject and SplTempFileObject, after php-src 8.6 ext/spl/spl_directory.c
// (BSD-3-Clause, The PHP Group and Contributors).

class SplFileObject extends SplFileInfo implements RecursiveIterator, SeekableIterator
{
    public const DROP_NEW_LINE = 1;
    public const READ_AHEAD = 2;
    public const SKIP_EMPTY = 4;
    public const READ_CSV = 8;

    protected ?string $__openMode = null;
    protected int $__fflags = 0;
    protected ?string $__line = null;
    protected ?array $__csv = null;
    protected int $__lineNum = 0;
    protected int $__maxLine = 0;
    protected string $__delim = ',';
    protected string $__encl = '"';
    protected string $__esc = '\\';
    // Until setCsvControl() is given an escape (is_escape_default).
    protected bool $__escDefault = true;

    public function __construct(string $filename, string $mode = 'r', bool $useIncludePath = false, $context = null)
    {
        if ($filename === '') {
            throw new ValueError('SplFileObject::__construct(): Argument #1 ($filename) must not be empty');
        }
        if ($this->__stream !== null) {
            throw new Error('Cannot call constructor twice');
        }
        $this->__fileOpen($filename, $mode, $useIncludePath, $context, 'SplFileObject');
        $len = strlen($filename);
        if ($len > 1 && $filename[$len - 1] === '/') {
            $len--;
        }
        while ($len > 1 && $filename[$len - 1] !== '/') {
            $len--;
        }
        if ($len) {
            $len--;
        }
        // The path is that of the file the stream opened, which the include
        // path may have found (the stream's `orig_path`).
        $opened = $useIncludePath ? stream_resolve_include_path($filename) : false;
        if ($opened !== false) {
            $this->__opened = $opened;
            $len = strrpos($opened, '/') + 1;
            $filename = $opened;
            if ($len) {
                $len--;
            }
        }
        $this->__path = substr($filename, 0, $len);
    }

    // spl_filesystem_file_open
    protected function __fileOpen(string $filename, string $mode, bool $useIncludePath, $context, string $caller): void
    {
        if (is_dir($filename)) {
            throw new LogicException('Cannot use SplFileObject with directories');
        }
        $this->__openMode = $mode;
        $last = null;
        set_error_handler(static function ($no, $msg) use (&$last) { $last = $msg; return true; });
        try {
            $stream = $context === null ? fopen($filename, $mode, $useIncludePath) : fopen($filename, $mode, $useIncludePath, $context);
        } finally {
            restore_error_handler();
        }
        if ($stream === false) {
            $why = ($last !== null && ($at = strpos($last, 'Failed to open stream: ')) !== false) ? substr($last, $at + 23)
                : ((!file_exists($filename) && ($mode[0] ?? 'r') === 'r') ? 'No such file or directory'
                : (!is_dir(dirname($filename)) ? 'No such file or directory' : 'Permission denied'));
            throw new RuntimeException($caller . '::__construct(): Failed to open stream: ' . $why);
        }
        __spl_keep_stream($stream);
        $this->__stream = $stream;
        $len = strlen($filename);
        $this->__file = ($len > 1 && $filename[$len - 1] === '/') ? substr($filename, 0, $len - 1) : $filename;
    }

    protected function __fileCheck(): void
    {
        if ($this->__stream === null) {
            throw new Error('Object not initialized');
        }
    }

    // spl_filesystem_file_free_line
    private function __freeLine(): void
    {
        $this->__line = null;
        $this->__csv = null;
    }

    private function __cannotRead(): never
    {
        throw new RuntimeException('Cannot read from file ' . $this->__file);
    }

    // spl_filesystem_file_read_ex
    private function __readEx(bool $silent, int $lineAdd, bool $csv): bool
    {
        $this->__freeLine();
        if (feof($this->__stream)) {
            if (!$silent) {
                $this->__cannotRead();
            }

            return false;
        }
        $buf = $this->__maxLine > 0 ? fgets($this->__stream, $this->__maxLine + 1) : fgets($this->__stream);
        if ($buf === false) {
            if (!$silent) {
                $this->__cannotRead();
            }

            return false;
        }
        if (!$csv && ($this->__fflags & self::DROP_NEW_LINE)) {
            $n = strlen($buf);
            if ($n > 0 && $buf[$n - 1] === "\n") {
                $n--;
                if ($n > 0 && $buf[$n - 1] === "\r") {
                    $n--;
                }
                $buf = substr($buf, 0, $n);
            }
        }
        $this->__line = $buf;
        $this->__lineNum += $lineAdd;

        return true;
    }

    private function __read(bool $silent, bool $csv): bool
    {
        return $this->__readEx($silent, $this->__line !== null ? 1 : 0, $csv);
    }

    private function __lineEmpty(): bool
    {
        $l = $this->__line;

        return $l === '' || (($this->__fflags & self::READ_CSV) && ($this->__fflags & self::DROP_NEW_LINE) && ($l === "\n" || $l === "\r\n"));
    }

    // spl_filesystem_file_read_csv
    private function __readCsv(string $delim, string $encl, string $esc, bool $silent): ?array
    {
        do {
            if (!$this->__read($silent, true)) {
                return null;
            }
        } while ($this->__lineEmpty() && ($this->__fflags & self::SKIP_EMPTY));
        $buf = $this->__line;
        $this->__csv = null;
        // The record may go on over further lines: read it again as CSV.
        fseek($this->__stream, -strlen($buf), SEEK_CUR);
        $row = fgetcsv($this->__stream, 0, $delim, $encl, $esc);
        $this->__csv = $row;

        return $row;
    }

    // spl_filesystem_file_read_line_ex
    private function __readLineEx(bool $silent): bool
    {
        if ($this->__fflags & self::READ_CSV) {
            return $this->__readCsv($this->__delim, $this->__encl, $this->__esc, $silent) !== null;
        }
        // An overridden getCurrentLine() supplies the line.
        if ((new ReflectionMethod($this, 'getCurrentLine'))->class !== SplFileObject::class) {
            $this->__freeLine();
            if (feof($this->__stream)) {
                if (!$silent) {
                    $this->__cannotRead();
                }

                return false;
            }
            $line = $this->getCurrentLine();
            if (!is_string($line)) {
                throw new TypeError(static::class . '::getCurrentLine(): Return value must be of type string, ' . get_debug_type($line) . ' returned');
            }
            if ($this->__line !== null || $this->__csv !== null) {
                $this->__lineNum++;
            }
            $this->__freeLine();
            $this->__line = $line;

            return true;
        }

        return $this->__read($silent, false);
    }

    private function __readLine(bool $silent): bool
    {
        $ret = $this->__readLineEx($silent);
        while (($this->__fflags & self::SKIP_EMPTY) && $ret && $this->__lineEmpty()) {
            $this->__freeLine();
            $ret = $this->__readLineEx($silent);
        }

        return $ret;
    }

    // spl_filesystem_file_rewind
    private function __rewind(): void
    {
        if ($this->__stream === null) {
            throw new Error('Object not initialized');
        }
        if (!@rewind($this->__stream)) {
            // Silenced: a wrapper class without stream_eof is not asked by PHP here.
            if (!@stream_get_meta_data($this->__stream)['seekable']) {
                trigger_error('SplFileObject::rewind(): Stream does not support seeking', E_USER_WARNING);
            }
            throw new RuntimeException('Cannot rewind file ' . $this->__file);
        }
        $this->__freeLine();
        $this->__lineNum = 0;
        if ($this->__fflags & self::READ_AHEAD) {
            $this->__readLine(true);
        }
    }

    public function rewind(): void
    {
        $this->__rewind();
    }

    public function eof(): bool
    {
        $this->__fileCheck();

        return feof($this->__stream);
    }

    public function valid(): bool
    {
        if ($this->__fflags & self::READ_AHEAD) {
            return $this->__line !== null || $this->__csv !== null;
        }
        if ($this->__stream === null) {
            return false;
        }

        return !feof($this->__stream);
    }

    public function fgets(): string
    {
        $this->__fileCheck();
        if ($this->__line !== null) {
            $out = $this->__line;
            $this->__freeLine();
            $this->__lineNum++;

            return $out;
        }
        if (!$this->__readEx(true, 1, false)) {
            if (feof($this->__stream)) {
                return '';
            }
            $this->__cannotRead();
        }
        $out = $this->__line;
        $this->__freeLine();

        return $out;
    }

    public function fread(int $length): string|false
    {
        $this->__fileCheck();
        if ($length <= 0) {
            throw new ValueError('SplFileObject::fread(): Argument #1 ($length) must be greater than 0');
        }

        return fread($this->__stream, $length);
    }

    private function __csvEscape(?string $escape, int $arg, string $fn): string
    {
        // spl_csv_enclosure_param_handling
        if ($escape === null) {
            if ($this->__escDefault) {
                trigger_error('SplFileObject::' . $fn . '(): the $escape parameter must be provided, as its default value will change, either explicitly or via SplFileObject::setCsvControl()', E_USER_DEPRECATED);
            }
            return $this->__esc;
        }
        if (strlen($escape) > 1) {
            throw new ValueError('SplFileObject::' . $fn . '(): Argument #' . $arg . ' ($escape) must be empty or a single character');
        }

        return $escape;
    }

    #[\Deprecated(since: '8.6')]
    public function fgetcsv(string $separator = ',', string $enclosure = '"', string $escape = '\\'): array|false
    {
        $this->__fileCheck();
        $args = func_num_args();
        $delim = $args >= 1 ? $separator : $this->__delim;
        $encl = $args >= 2 ? $enclosure : $this->__encl;
        if (strlen($delim) !== 1) {
            throw new ValueError('SplFileObject::fgetcsv(): Argument #1 ($separator) must be a single character');
        }
        if (strlen($encl) !== 1) {
            throw new ValueError('SplFileObject::fgetcsv(): Argument #2 ($enclosure) must be a single character');
        }
        $esc = $this->__csvEscape($args >= 3 ? $escape : null, 3, 'fgetcsv');
        $row = $this->__readCsv($delim, $encl, $esc, true);

        return $row ?? false;
    }

    #[\Deprecated(since: '8.6')]
    public function fputcsv(array $fields, string $separator = ',', string $enclosure = '"', string $escape = '\\', string $eol = "\n"): int|false
    {
        $this->__fileCheck();
        $args = func_num_args();
        $delim = $args >= 2 ? $separator : $this->__delim;
        $encl = $args >= 3 ? $enclosure : $this->__encl;
        if (strlen($delim) !== 1) {
            throw new ValueError('SplFileObject::fputcsv(): Argument #2 ($separator) must be a single character');
        }
        if (strlen($encl) !== 1) {
            throw new ValueError('SplFileObject::fputcsv(): Argument #3 ($enclosure) must be a single character');
        }
        $esc = $this->__csvEscape($args >= 4 ? $escape : null, 4, 'fputcsv');

        return fputcsv($this->__stream, $fields, $delim, $encl, $esc, $eol);
    }

    #[\Deprecated(since: '8.6')]
    public function setCsvControl(string $separator = ',', string $enclosure = '"', string $escape = '\\'): void
    {
        $args = func_num_args();
        if (strlen($separator) !== 1) {
            throw new ValueError('SplFileObject::setCsvControl(): Argument #1 ($separator) must be a single character');
        }
        if (strlen($enclosure) !== 1) {
            throw new ValueError('SplFileObject::setCsvControl(): Argument #2 ($enclosure) must be a single character');
        }
        if (strlen($escape) > 1) {
            throw new ValueError('SplFileObject::setCsvControl(): Argument #3 ($escape) must be empty or a single character');
        }
        // php_csv_handle_escape_argument
        if ($args < 3) {
            trigger_error('SplFileObject::setCsvControl(): the $escape parameter must be provided as its default value will change', E_USER_DEPRECATED);
        } else {
            $this->__escDefault = false;
        }
        $this->__delim = $separator;
        $this->__encl = $enclosure;
        $this->__esc = $escape;
    }

    #[\Deprecated(since: '8.6')]
    public function getCsvControl(): array
    {
        return [$this->__delim, $this->__encl, $this->__esc];
    }

    public function flock(int $operation, &$wouldBlock = null): bool
    {
        $this->__fileCheck();

        return flock($this->__stream, $operation, $wouldBlock);
    }

    public function fflush(): bool
    {
        $this->__fileCheck();

        return fflush($this->__stream);
    }

    public function ftell(): int|false
    {
        $this->__fileCheck();

        return ftell($this->__stream);
    }

    public function fseek(int $offset, int $whence = SEEK_SET): int
    {
        $this->__fileCheck();
        $this->__freeLine();

        return fseek($this->__stream, $offset, $whence);
    }

    public function fgetc(): string|false
    {
        $this->__fileCheck();
        $this->__freeLine();
        $c = fgetc($this->__stream);
        if ($c === false) {
            return false;
        }
        if ($c === "\n") {
            $this->__lineNum++;
        }

        return $c;
    }

    public function fpassthru(): int
    {
        $this->__fileCheck();

        return fpassthru($this->__stream);
    }

    public function fscanf(string $format, mixed &...$vars): array|int|null
    {
        $this->__fileCheck();
        $this->__read(false, false);

        return sscanf($this->__line, $format, ...$vars);
    }

    public function fwrite(string $data, ?int $length = null): int|false
    {
        $this->__fileCheck();
        if ($length !== null) {
            $data = $length >= 0 ? substr($data, 0, $length) : '';
        }
        if ($data === '') {
            return 0;
        }

        return fwrite($this->__stream, $data);
    }

    public function fstat(): array
    {
        $this->__fileCheck();

        return __spl_fstat($this->__stream);
    }

    public function ftruncate(int $size): bool
    {
        $this->__fileCheck();
        if ($size < 0) {
            throw new ValueError('SplFileObject::ftruncate(): Argument #1 ($size) must be greater than or equal to 0');
        }

        $wrapper = @stream_get_meta_data($this->__stream)['wrapper_data'] ?? null;
        if (is_object($wrapper) && !method_exists($wrapper, 'stream_truncate')) {
            throw new LogicException("Can't truncate file " . $this->getPathname());
        }
        return ftruncate($this->__stream, $size);
    }

    public function current(): string|array|false
    {
        $this->__fileCheck();
        if ($this->__line === null && $this->__csv === null) {
            $this->__readLine(true);
        }
        if ($this->__line !== null && (!($this->__fflags & self::READ_CSV) || $this->__csv === null)) {
            return $this->__line;
        }
        if ($this->__csv !== null) {
            return $this->__csv;
        }

        return false;
    }

    public function key(): int
    {
        return $this->__lineNum;
    }

    public function next(): void
    {
        $this->__fileCheck();
        if ($this->__line === null && $this->__csv === null) {
            if (!$this->__readLine(true)) {
                return;
            }
        }
        $this->__freeLine();
        if ($this->__fflags & self::READ_AHEAD) {
            $this->__readLine(true);
        }
        $this->__lineNum++;
    }

    public function setFlags(int $flags): void
    {
        $this->__fflags = $flags;
    }

    public function getFlags(): int
    {
        return $this->__fflags & 15;
    }

    public function setMaxLineLen(int $maxLength): void
    {
        if ($maxLength < 0) {
            throw new ValueError('SplFileObject::setMaxLineLen(): Argument #1 ($maxLength) must be greater than or equal to 0');
        }
        $this->__maxLine = $maxLength;
    }

    public function getMaxLineLen(): int
    {
        return $this->__maxLine;
    }

    public function hasChildren(): false
    {
        return false;
    }

    public function getChildren(): null
    {
        return null;
    }

    public function seek(int $line): void
    {
        $this->__fileCheck();
        if ($line < 0) {
            throw new ValueError('SplFileObject::seek(): Argument #1 ($line) must be greater than or equal to 0');
        }
        $this->__rewind();
        for ($i = 0; $i < $line; $i++) {
            if (!$this->__readLine(true)) {
                break;
            }
        }
        if ($line > 0 && !($this->__fflags & self::READ_AHEAD)) {
            $this->__lineNum++;
            $this->__freeLine();
        }
    }

    public function getCurrentLine(): string
    {
        return $this->fgets();
    }

    public function __toString(): string
    {
        $this->__fileCheck();
        if ($this->__line === null) {
            if (!$this->__readLine(true)) {
                return '';
            }
        }

        return $this->__line;
    }

    public function __debugInfo(): array
    {
        $out = parent::__debugInfo();
        $out["\0SplFileObject\0openMode"] = $this->__openMode;
        $out["\0SplFileObject\0delimiter"] = $this->__delim;
        $out["\0SplFileObject\0enclosure"] = $this->__encl;

        return $out;
    }
}

class SplTempFileObject extends SplFileObject
{
    public function __construct(int $maxMemory = 2 * 1024 * 1024)
    {
        if ($this->__stream !== null) {
            throw new Error('Cannot call constructor twice');
        }
        if ($maxMemory < 0) {
            $name = 'php://memory';
        } elseif (func_num_args()) {
            $name = 'php://temp/maxmemory:' . $maxMemory;
        } else {
            $name = 'php://temp';
        }
        $this->__openMode = 'wb';
        // The maxmemory spill threshold only changes where the data lives, not what is observable.
        $stream = @fopen($maxMemory < 0 ? 'php://memory' : 'php://temp', 'wb');
        if ($stream === false) {
            throw new RuntimeException('SplTempFileObject::__construct(): Failed to open stream: operation failed');
        }
        __spl_keep_stream($stream);
        $this->__stream = $stream;
        $this->__file = $name;
        $this->__path = '';
    }
}
