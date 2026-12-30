<?php
// Follows ext/spl/spl_iterators.c of php-src (Modified BSD License, The PHP
// Group and Contributors); see THIRD_PARTY_NOTICES.md.
// RegexIterator and RecursiveRegexIterator (ext/spl/spl_iterators.c).

class RegexIterator extends FilterIterator
{
    public const USE_KEY = 1;
    public const INVERT_MATCH = 2;
    public const MATCH = 0;
    public const GET_MATCH = 1;
    public const ALL_MATCHES = 2;
    public const SPLIT = 3;
    public const REPLACE = 4;

    public ?string $replacement = null;
    protected string $__regex = '';
    protected int $__mode = 0;
    protected int $__rflags = 0;
    protected int $__pregFlags = 0;

    public function __construct(Iterator $iterator, string $pattern, int $mode = RegexIterator::MATCH, int $flags = 0, int $pregFlags = 0)
    {
        $this->__splRegexConstruct($iterator, $pattern, $mode, $flags, $pregFlags);
    }

    protected function __splRegexConstruct(Iterator $iterator, string $pattern, int $mode, int $flags, int $pregFlags): void
    {
        if ($mode < 0 || $mode > 4) {
            throw new ValueError(static::__splRegexName() . '::__construct(): Argument #3 ($mode) must be RegexIterator::MATCH, RegexIterator::GET_MATCH, RegexIterator::ALL_MATCHES, RegexIterator::SPLIT, or RegexIterator::REPLACE');
        }
        $this->__rflags = $flags;
        $this->__pregFlags = $pregFlags;
        // A bad pattern is a warning promoted to an InvalidArgumentException.
        $where = static::__splRegexName() . '::__construct(): ';
        set_error_handler(static function (int $no, string $msg) use ($where): bool {
            throw new InvalidArgumentException(str_replace('preg_match(): ', $where, $msg));
        });
        try {
            preg_match($pattern, '');
        } finally {
            restore_error_handler();
        }
        $this->__mode = $mode;
        $this->__regex = $pattern;
        $this->__splInit($iterator);
    }

    protected static function __splRegexName(): string
    {
        return 'RegexIterator';
    }

    public function accept(): bool
    {
        $this->__splCheck();
        if (!$this->__has) {
            return false;
        }
        if ($this->__rflags & self::USE_KEY) {
            $subject = (string) $this->__key;
        } else {
            if (is_array($this->__cur)) {
                return false;
            }
            $subject = (string) $this->__cur;
        }
        switch ($this->__mode) {
            case self::MATCH:
                $result = preg_match($this->__regex, $subject) >= 1;
                break;
            case self::ALL_MATCHES:
            case self::GET_MATCH:
                $matches = [];
                if ($this->__mode === self::ALL_MATCHES) {
                    $count = preg_match_all($this->__regex, $subject, $matches, $this->__pregFlags === 0 ? PREG_PATTERN_ORDER : $this->__pregFlags);
                } else {
                    $count = preg_match($this->__regex, $subject, $matches, $this->__pregFlags);
                }
                $this->__cur = $matches;
                $result = $count > 0;
                break;
            case self::SPLIT:
                $parts = preg_split($this->__regex, $subject, -1, $this->__pregFlags);
                $this->__cur = $parts;
                $result = is_array($parts) && count($parts) > 1;
                break;
            default:
                $count = 0;
                $replaced = preg_replace($this->__regex, (string) $this->replacement, $subject, -1, $count);
                if ($replaced === null) {
                    return false;
                }
                if ($this->__rflags & self::USE_KEY) {
                    $this->__key = $replaced;
                } else {
                    $this->__cur = $replaced;
                }
                $result = $count > 0;
        }
        if ($this->__rflags & self::INVERT_MATCH) {
            return !$result;
        }

        return $result;
    }

    public function getRegex(): string
    {
        $this->__splCheck();

        return $this->__regex;
    }

    public function getMode(): int
    {
        $this->__splCheck();

        return $this->__mode;
    }

    public function setMode(int $mode): void
    {
        if ($mode < 0 || $mode > 4) {
            throw new ValueError('RegexIterator::setMode(): Argument #1 ($mode) must be RegexIterator::MATCH, RegexIterator::GET_MATCH, RegexIterator::ALL_MATCHES, RegexIterator::SPLIT, or RegexIterator::REPLACE');
        }
        $this->__splCheck();
        $this->__mode = $mode;
    }

    public function getFlags(): int
    {
        $this->__splCheck();

        return $this->__rflags;
    }

    public function setFlags(int $flags): void
    {
        $this->__splCheck();
        $this->__rflags = $flags;
    }

    public function getPregFlags(): int
    {
        $this->__splCheck();

        return $this->__pregFlags;
    }

    public function setPregFlags(int $pregFlags): void
    {
        $this->__splCheck();
        $this->__pregFlags = $pregFlags;
    }
}

class RecursiveRegexIterator extends RegexIterator implements RecursiveIterator
{
    public function __construct(RecursiveIterator $iterator, string $pattern, int $mode = RecursiveRegexIterator::MATCH, int $flags = 0, int $pregFlags = 0)
    {
        $this->__splRegexConstruct($iterator, $pattern, $mode, $flags, $pregFlags);
    }

    protected static function __splRegexName(): string
    {
        return 'RecursiveRegexIterator';
    }

    public function accept(): bool
    {
        $this->__splCheck();
        if (!$this->__has) {
            return false;
        }
        if (is_array($this->__cur)) {
            return count($this->__cur) > 0;
        }

        return parent::accept();
    }

    public function hasChildren(): bool
    {
        $this->__splCheck();

        return $this->__it->hasChildren();
    }

    public function getChildren(): RecursiveRegexIterator
    {
        $this->__splCheck();

        return new static($this->__it->getChildren(), $this->__regex, $this->__mode, $this->__rflags, $this->__pregFlags);
    }
}
