<?php
// Follows ext/spl/spl_iterators.c of php-src (Modified BSD License, The PHP
// Group and Contributors); see THIRD_PARTY_NOTICES.md.
// SPL iterator classes (ext/spl/spl_iterators.c, spl_observer.c), part 2: limit, caching, append, multiple.

class LimitIterator extends IteratorIterator
{
    protected int $__offset = 0;
    protected int $__count = -1;

    public function __construct(Iterator $iterator, int $offset = 0, int $limit = -1)
    {
        if ($offset < 0) {
            throw new ValueError('LimitIterator::__construct(): Argument #2 ($offset) must be greater than or equal to 0');
        }
        if ($limit < -1) {
            throw new ValueError('LimitIterator::__construct(): Argument #3 ($limit) must be greater than or equal to -1');
        }
        $this->__offset = $offset;
        $this->__count = $limit;
        $this->__splInit($iterator);
    }

    // spl_limit_it_valid
    private function __splLimitValid(): bool
    {
        if ($this->__count !== -1 && $this->__pos - $this->__offset >= $this->__count) {
            return false;
        }

        return $this->__it->valid();
    }

    // spl_limit_it_seek
    private function __splLimitSeek(int $pos): void
    {
        $this->__splFree();
        if ($pos < $this->__offset) {
            throw new OutOfBoundsException("Cannot seek to $pos which is below the offset {$this->__offset}");
        }
        if ($this->__count !== -1 && $pos - $this->__offset >= $this->__count) {
            throw new OutOfBoundsException("Cannot seek to $pos which is behind offset {$this->__offset} plus count {$this->__count}");
        }
        if ($pos !== $this->__pos && $this->__it instanceof SeekableIterator) {
            $this->__splFree();
            $this->__it->seek($pos);
            $this->__pos = $pos;
            if ($this->__splLimitValid()) {
                $this->__splFetch(false);
            }
        } else {
            // A forward seek is emulated with next() calls; a backward seek by a rewind first.
            if ($pos < $this->__pos) {
                $this->__splRewind();
            }
            while ($pos > $this->__pos && $this->__it->valid()) {
                $this->__splNext(true);
            }
            if ($this->__it->valid()) {
                $this->__splFetch(true);
            }
        }
    }

    public function rewind(): void
    {
        $this->__splCheck();
        $this->__splRewind();
        $this->__splLimitSeek($this->__offset);
    }

    public function valid(): bool
    {
        $this->__splCheck();

        return ($this->__count === -1 || $this->__pos - $this->__offset < $this->__count) && $this->__has;
    }

    public function next(): void
    {
        $this->__splCheck();
        $this->__splNext(true);
        if ($this->__count === -1 || $this->__pos - $this->__offset < $this->__count) {
            $this->__splFetch(true);
        }
    }

    public function seek(int $offset): int
    {
        $this->__splCheck();
        $this->__splLimitSeek($offset);

        return $this->__pos;
    }

    public function getPosition(): int
    {
        $this->__splCheck();

        return $this->__pos;
    }
}

class CachingIterator extends IteratorIterator implements ArrayAccess, Countable, Stringable
{
    public const CALL_TOSTRING = 1;
    public const CATCH_GET_CHILD = 16;
    public const TOSTRING_USE_KEY = 2;
    public const TOSTRING_USE_CURRENT = 4;
    public const TOSTRING_USE_INNER = 8;
    public const FULL_CACHE = 256;

    protected int $__flags = 0;
    protected array $__cache = [];
    protected ?string $__str = null;
    protected ?RecursiveCachingIterator $__children = null;

    public function __construct(Iterator $iterator, int $flags = CachingIterator::CALL_TOSTRING)
    {
        $this->__splCitConstruct($iterator, $flags);
    }

    protected function __splCitConstruct(Iterator $iterator, int $flags): void
    {
        if (self::__splCitCheckFlags($flags) === false) {
            throw new ValueError(static::__splCitCtorName() . '::__construct(): Argument #2 ($flags) must contain only one of CachingIterator::CALL_TOSTRING, CachingIterator::TOSTRING_USE_KEY, CachingIterator::TOSTRING_USE_CURRENT, or CachingIterator::TOSTRING_USE_INNER');
        }
        $this->__flags |= $flags & 0xFFFF;
        $this->__splInit($iterator);
    }

    protected static function __splCitCtorName(): string
    {
        return 'CachingIterator';
    }

    private static function __splCitCheckFlags(int $flags): bool
    {
        $n = (($flags & 1) ? 1 : 0) + (($flags & 2) ? 1 : 0) + (($flags & 4) ? 1 : 0) + (($flags & 8) ? 1 : 0);

        return $n <= 1;
    }

    protected function __splFree(): void
    {
        parent::__splFree();
        $this->__str = null;
        $this->__children = null;
    }

    // spl_caching_it_next
    protected function __splCachingNext(): void
    {
        if ($this->__splFetch(true)) {
            $this->__flags |= 0x10000;
            if ($this->__flags & self::FULL_CACHE) {
                $this->__cache[$this->__key] = $this->__cur;
            }
            if ($this instanceof RecursiveCachingIterator) {
                try {
                    if ($this->__it->hasChildren()) {
                        $children = $this->__it->getChildren();
                        $this->__children = new RecursiveCachingIterator($children, $this->__flags & 0xFFFF);
                    }
                } catch (Throwable $e) {
                    if (!($this->__flags & self::CATCH_GET_CHILD)) {
                        throw $e;
                    }
                }
            }
            if ($this->__flags & (self::TOSTRING_USE_INNER | self::CALL_TOSTRING)) {
                $this->__str = ($this->__flags & self::TOSTRING_USE_INNER) ? (string) $this->__it : (string) $this->__cur;
            }
            $this->__splNext(false);
        } else {
            $this->__flags &= ~0x10000;
        }
    }

    public function rewind(): void
    {
        $this->__splCheck();
        $this->__splRewind();
        $this->__cache = [];
        $this->__splCachingNext();
    }

    public function valid(): bool
    {
        $this->__splCheck();

        return ($this->__flags & 0x10000) !== 0;
    }

    public function next(): void
    {
        $this->__splCheck();
        $this->__splCachingNext();
    }

    public function hasNext(): bool
    {
        $this->__splCheck();

        return $this->__it->valid();
    }

    public function __toString(): string
    {
        $this->__splCheck();
        if (!($this->__flags & (self::CALL_TOSTRING | self::TOSTRING_USE_KEY | self::TOSTRING_USE_CURRENT | self::TOSTRING_USE_INNER))) {
            throw new BadMethodCallException(static::class . ' does not fetch string value (see CachingIterator::__construct)');
        }
        if ($this->__flags & self::TOSTRING_USE_KEY) {
            return (string) $this->__key;
        }
        if ($this->__flags & self::TOSTRING_USE_CURRENT) {
            return (string) $this->__cur;
        }

        return $this->__str ?? '';
    }

    private function __splFullCache(): void
    {
        if (!($this->__flags & self::FULL_CACHE)) {
            throw new BadMethodCallException(static::class . ' does not use a full cache (see CachingIterator::__construct)');
        }
    }

    public function offsetSet(mixed $key, mixed $value): void
    {
        $this->__splCheck();
        $this->__splFullCache();
        $this->__cache[self::__splKey($key, 'offsetSet')] = $value;
    }

    // The key is parsed as a string parameter ("S").
    private static function __splKey(mixed $key, string $method): string
    {
        if ($key === null) {
            trigger_error("CachingIterator::$method(): Passing null to parameter #1 (\$key) of type string is deprecated", E_USER_DEPRECATED);
        } elseif (is_array($key) || is_resource($key) || is_object($key) && !$key instanceof Stringable) {
            throw new TypeError("CachingIterator::$method(): Argument #1 (\$key) must be of type string, " . get_debug_type($key) . ' given');
        }
        return (string) $key;
    }

    public function offsetGet(mixed $key): mixed
    {
        $this->__splCheck();
        $this->__splFullCache();
        $key = self::__splKey($key, 'offsetGet');
        if (!array_key_exists($key, $this->__cache)) {
            trigger_error('Undefined array key "' . $key . '"', E_USER_WARNING);

            return null;
        }

        return $this->__cache[$key];
    }

    public function offsetUnset(mixed $key): void
    {
        $this->__splCheck();
        $this->__splFullCache();
        unset($this->__cache[self::__splKey($key, 'offsetUnset')]);
    }

    public function offsetExists(mixed $key): bool
    {
        $this->__splCheck();
        $this->__splFullCache();

        return isset($this->__cache[self::__splKey($key, 'offsetExists')]);
    }

    public function getCache(): array
    {
        $this->__splCheck();
        $this->__splFullCache();

        return $this->__cache;
    }

    public function getFlags(): int
    {
        $this->__splCheck();

        return $this->__flags;
    }

    public function setFlags(int $flags): void
    {
        $this->__splCheck();
        if (self::__splCitCheckFlags($flags) === false) {
            throw new ValueError('CachingIterator::setFlags(): Argument #1 ($flags) must contain only one of CachingIterator::CALL_TOSTRING, CachingIterator::TOSTRING_USE_KEY, CachingIterator::TOSTRING_USE_CURRENT, or CachingIterator::TOSTRING_USE_INNER');
        }
        if (($this->__flags & self::CALL_TOSTRING) !== 0 && ($flags & self::CALL_TOSTRING) === 0) {
            throw new InvalidArgumentException('Unsetting flag CALL_TO_STRING is not possible');
        }
        if (($this->__flags & self::TOSTRING_USE_INNER) !== 0 && ($flags & self::TOSTRING_USE_INNER) === 0) {
            throw new InvalidArgumentException('Unsetting flag TOSTRING_USE_INNER is not possible');
        }
        if (($flags & self::FULL_CACHE) !== 0 && ($this->__flags & self::FULL_CACHE) === 0) {
            $this->__cache = [];
        }
        $this->__flags = ($this->__flags & ~0xFFFF) | ($flags & 0xFFFF);
    }

    public function count(): int
    {
        $this->__splCheck();
        $this->__splFullCache();

        return count($this->__cache);
    }
}

class RecursiveCachingIterator extends CachingIterator implements RecursiveIterator
{
    public function __construct(Iterator $iterator, int $flags = RecursiveCachingIterator::CALL_TOSTRING)
    {
        if (!$iterator instanceof RecursiveIterator) {
            throw new TypeError('RecursiveCachingIterator::__construct(): Argument #1 ($iterator) must be of type RecursiveIterator, ' . get_class($iterator) . ' given');
        }
        $this->__splCitConstruct($iterator, $flags);
    }

    protected static function __splCitCtorName(): string
    {
        return 'RecursiveCachingIterator';
    }

    public function hasChildren(): bool
    {
        $this->__splCheck();

        return $this->__children !== null;
    }

    public function getChildren(): ?RecursiveCachingIterator
    {
        $this->__splCheck();

        return $this->__children;
    }
}

class NoRewindIterator extends IteratorIterator
{
    //
    private bool $__nrHas = false;
    private mixed $__nrCur = null;

    public function __construct(Iterator $iterator)
    {
        $this->__splInit($iterator);
    }

    public function rewind(): void
    {
    }

    public function valid(): bool
    {
        $this->__splCheck();

        return $this->__it->valid();
    }

    public function key(): mixed
    {
        $this->__splCheck();

        return $this->__it->key();
    }

    public function current(): mixed
    {
        $this->__splCheck();
        if (!$this->__nrHas) {
            $this->__nrCur = $this->__it->current();
            $this->__nrHas = true;
        }

        return $this->__nrCur;
    }

    public function next(): void
    {
        $this->__splCheck();
        $this->__nrHas = false;
        $this->__nrCur = null;
        $this->__it->next();
    }
}

class InfiniteIterator extends IteratorIterator
{
    public function __construct(Iterator $iterator)
    {
        $this->__splInit($iterator);
    }

    public function next(): void
    {
        $this->__splCheck();
        $this->__splNext(true);
        if ($this->__it->valid()) {
            $this->__splFetch(false);
        } else {
            $this->__splRewind();
            if ($this->__it->valid()) {
                $this->__splFetch(false);
            }
        }
    }
}

class AppendIterator extends IteratorIterator
{
    private ArrayIterator $__iterators;

    public function __construct()
    {
        if ($this->__ctor) {
            throw new BadMethodCallException('AppendIterator::getIterator() must be called exactly once per instance');
        }
        if (func_num_args() > 0) {
            throw new ArgumentCountError('AppendIterator::__construct() expects exactly 0 arguments, ' . func_num_args() . ' given');
        }
        $this->__iterators = new ArrayIterator();
        $this->__ctor = true;
    }

    // spl_append_it_next_iterator
    private function __splAppendNextIterator(): bool
    {
        $this->__splFree();
        if ($this->__it !== null) {
            $this->__it = null;
        }
        if ($this->__iterators->valid()) {
            $this->__it = $this->__iterators->current();
            $this->__splRewind();

            return true;
        }

        return false;
    }

    // spl_append_it_fetch
    private function __splAppendFetch(): void
    {
        while ($this->__it === null || !$this->__it->valid()) {
            $this->__iterators->next();
            if (!$this->__splAppendNextIterator()) {
                return;
            }
        }
        $this->__splFetch(false);
    }

    public function append(Iterator $iterator): void
    {
        $this->__splCheck();
        if ($this->__iterators->valid() && ($this->__it === null || !$this->__it->valid())) {
            $this->__iterators->append($iterator);
            $this->__iterators->next();
        } else {
            $this->__iterators->append($iterator);
        }
        if ($this->__it === null || !$this->__it->valid()) {
            if (!$this->__iterators->valid()) {
                $this->__iterators->rewind();
            }
            do {
                $this->__splAppendNextIterator();
            } while ($this->__it !== $iterator);
            $this->__splAppendFetch();
        }
    }

    public function current(): mixed
    {
        if ($this->__it === null) {
            return null;
        }
        $this->__splFetch(true);

        return $this->__has ? $this->__cur : null;
    }

    public function rewind(): void
    {
        $this->__iterators->rewind();
        if ($this->__splAppendNextIterator()) {
            $this->__splAppendFetch();
        }
    }

    public function valid(): bool
    {
        return $this->__has;
    }

    public function next(): void
    {
        if ($this->__it !== null && $this->__it->valid()) {
            $this->__splNext(true);
        }
        $this->__splAppendFetch();
    }

    public function getIteratorIndex(): ?int
    {
        return $this->__iterators->key();
    }

    public function getArrayIterator(): ArrayIterator
    {
        return $this->__iterators;
    }
}

// spl_observer.c MultipleIterator: attached iterators live in an id-keyed list.
class MultipleIterator implements Iterator
{
    public const MIT_NEED_ANY = 0;
    public const MIT_NEED_ALL = 1;
    public const MIT_KEYS_NUMERIC = 0;
    public const MIT_KEYS_ASSOC = 2;

    private array $__its = [];
    private int $__flags;

    public function __construct(int $flags = MultipleIterator::MIT_NEED_ALL | MultipleIterator::MIT_KEYS_NUMERIC)
    {
        $this->__flags = $flags;
    }

    public function getFlags(): int
    {
        return $this->__flags;
    }

    public function setFlags(int $flags): void
    {
        $this->__flags = $flags;
    }

    public function attachIterator(Iterator $iterator, string|int|null $info = null): void
    {
        if ($info !== null) {
            foreach ($this->__its as [, $existing]) {
                if ($existing === $info) {
                    throw new InvalidArgumentException('Key duplication error');
                }
            }
        }
        $this->__its[spl_object_id($iterator)] = [$iterator, $info];
    }

    public function detachIterator(Iterator $iterator): void
    {
        unset($this->__its[spl_object_id($iterator)]);
    }

    public function containsIterator(Iterator $iterator): bool
    {
        return isset($this->__its[spl_object_id($iterator)]);
    }

    public function countIterators(): int
    {
        return count($this->__its);
    }

    public function rewind(): void
    {
        foreach ($this->__its as [$it]) {
            $it->rewind();
        }
    }

    public function next(): void
    {
        foreach ($this->__its as [$it]) {
            $it->next();
        }
    }

    public function valid(): bool
    {
        if (!$this->__its) {
            return false;
        }
        $expect = ($this->__flags & self::MIT_NEED_ALL) !== 0;
        foreach ($this->__its as [$it]) {
            if (($it->valid() === true) !== $expect) {
                return !$expect;
            }
        }

        return $expect;
    }

    private function __splGetAll(bool $current): array
    {
        $name = $current ? 'current' : 'key';
        if (!$this->__its) {
            throw new RuntimeException("Called $name() on an invalid iterator");
        }
        $out = [];
        foreach ($this->__its as [$it, $info]) {
            if ($it->valid() === true) {
                $value = $current ? $it->current() : $it->key();
            } elseif ($this->__flags & self::MIT_NEED_ALL) {
                throw new RuntimeException("Called $name() with non valid sub iterator");
            } else {
                $value = null;
            }
            if ($this->__flags & self::MIT_KEYS_ASSOC) {
                if (!is_int($info) && !is_string($info)) {
                    throw new InvalidArgumentException('Sub-Iterator is associated with NULL');
                }
                $out[$info] = $value;
            } else {
                $out[] = $value;
            }
        }

        return $out;
    }

    public function current(): array
    {
        return $this->__splGetAll(true);
    }

    public function key(): array
    {
        return $this->__splGetAll(false);
    }

    // Shown as the SplObjectStorage that PHP keeps the iterators in.
    public function __debugInfo(): array
    {
        $properties = __spl_debug($this, 'MultipleIterator', ['__its', '__flags'], []);
        $storage = [];
        foreach ($this->__its as [$iterator, $info]) {
            $storage[] = ['obj' => $iterator, 'inf' => $info];
        }
        $properties["\0SplObjectStorage\0storage"] = $storage;
        return $properties;
    }
}
