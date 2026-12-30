<?php
// ArrayObject and ArrayIterator (ext/spl/spl_array.c). The storage is an array,
// an object whose properties are then the elements, or another of these two,
// whose storage is used. The __spl_ao_ functions work on what that comes to.

/** The payload of `ArrayObject::unserialize`, as `PHP_METHOD(ArrayObject, unserialize)`
 *  reads it: the flags, storage and members, or the offset where it is wrong. */
function __spl_read_array(string $data, string $at): array|int {
    // Named, as a closure would take an object's number.
    return __spl_numbered('__spl_read_array_parts', [$data, $at]);
}

function __spl_read_array_parts(string $data, string $at): array|int {
    if (($data[0] ?? '') !== 'x') {
        return 0;
    }
    if (($data[1] ?? '') !== ':') {
        return 1;
    }
    $offset = 2;
    if (!__spl_unserialize_next($data, $offset, $flags, $at) || !is_int($flags)) {
        return $offset;
    }
    $storage = null;
    // An object that is its own storage has none written.
    if (!($flags & 0x01000000) && ($data[$offset] ?? '') !== 'm') {
        if (!in_array($data[$offset] ?? '', ['a', 'O', 'C', 'r'], true)) {
            return $offset;
        }
        if (!__spl_unserialize_next($data, $offset, $storage, $at) || !is_array($storage) && !is_object($storage)) {
            return $offset;
        }
        if (($data[$offset] ?? '') !== ';') {
            return $offset;
        }
        $offset++;
    }
    if (($data[$offset] ?? '') !== 'm') {
        return $offset;
    }
    if (($data[$offset + 1] ?? '') !== ':') {
        return $offset + 1;
    }
    $offset += 2;
    if (!__spl_unserialize_next($data, $offset, $members, $at) || !is_array($members)) {
        return $offset;
    }
    return [$flags, $storage, $members];
}

function __spl_check_key(mixed $key, object $container, string $use = 'access'): void {
    if (is_array($key) || is_object($key)) {
        $type = get_debug_type($key);
        throw new TypeError(match ($use) {
            'unset' => "Cannot unset offset of type $type on " . get_class($container),
            'isset' => "Cannot access offset of type $type in isset or empty",
            default => "Cannot access offset of type $type on " . get_class($container),
        });
    }
}

// spl_array_set_array
function __spl_check_storage(array|object $storage, object $container, string $function): void {
    if (!is_object($storage)) {
        return;
    }
    $class = $container instanceof ArrayIterator ? 'ArrayIterator' : 'ArrayObject';
    trigger_error("$function(): Using an object as a backing array for $class is deprecated, as it allows violating class constraints and invariants", E_USER_DEPRECATED);
    if ($storage instanceof ArrayObject || $storage instanceof ArrayIterator) {
        return;
    }
    if ($storage instanceof SplFixedArray || $storage instanceof DateInterval || $storage instanceof DateTimeInterface
        || $storage instanceof DateTimeZone || $storage instanceof DatePeriod || $storage instanceof Closure) {
        throw new InvalidArgumentException('Overloaded object of type ' . get_class($storage) . ' is not compatible with ' . get_class($container));
    }
    if ($storage instanceof UnitEnum) {
        throw new InvalidArgumentException('Enums are not compatible with ' . get_class($container));
    }
}

// ArrayObject::serialize() and ArrayIterator::serialize(). The flag 0x1000000
// (SPL_ARRAY_IS_SELF) says that no storage follows.
function __spl_legacy_serialize(object $container, int $flags, array|object $storage, array $members): string {
    if ($storage === $container) {
        [$head, $tail] = __spl_serialize_each([$flags | 0x1000000, $members]);
        return 'x:' . $head . 'm:' . $tail;
    }
    [$head, $held, $tail] = __spl_serialize_each([$flags, $storage, $members]);
    return 'x:' . $head . $held . ';m:' . $tail;
}

function __spl_offset_get(object $container, mixed $key): mixed {
    __spl_check_key($key, $container);
    $found = __spl_ao_get($container, $key);
    if ($found !== null) {
        return $found[0];
    }
    $shown = is_string($key) && (string) (int) $key !== $key || $key === null || __spl_ao_is_object($container) ? '"' . $key . '"' : (int) $key;
    trigger_error("Undefined array key $shown", E_USER_WARNING);
    return null;
}

interface SeekableIterator extends Iterator {
    public function seek(int $offset): void;
}

class ArrayObject implements IteratorAggregate, ArrayAccess, Serializable, Countable {
    public const STD_PROP_LIST = 1;
    public const ARRAY_AS_PROPS = 2;

    private $storage = [];
    private $flags = 0;
    private $iteratorClass = 'ArrayIterator';
    private $__sorting = 0;

    public function __construct(array|object $array = [], int $flags = 0, string $iteratorClass = ArrayIterator::class) {
        if (func_num_args() === 0) {
            return;
        }
        if (func_num_args() > 3) {
            throw new ArgumentCountError('ArrayObject::__construct() expects at most 3 arguments, ' . func_num_args() . ' given');
        }
        if (!is_a($iteratorClass, ArrayIterator::class, true)) {
            throw new TypeError("ArrayObject::__construct(): Argument #3 (\$iteratorClass) must be a class name derived from ArrayIterator, \"$iteratorClass\" given");
        }
        $this->iteratorClass = $iteratorClass;
        $this->__checkSorting();
        __spl_check_storage($array, $this, 'ArrayObject::__construct');
        if (func_num_args() === 1 && ($array instanceof ArrayObject || $array instanceof ArrayIterator)) {
            $flags = __spl_ao_flags($array);
        }
        $this->storage = $array;
        $this->flags = $flags;
    }

    public function offsetExists(mixed $key): bool {
        __spl_check_key($key, $this, 'isset');
        return __spl_ao_get($this, $key) !== null;
    }

    public function offsetGet(mixed $key): mixed {
        __spl_check_key($key, $this);
        return __spl_offset_get($this, $key);
    }

    public function offsetSet(mixed $key, mixed $value): void {
        __spl_check_key($key, $this);
        $this->__checkSorting();
        if ($key === null && __spl_ao_is_object($this)) {
            throw new Error('Cannot append properties to objects, use ' . static::class . '::offsetSet() instead');
        }
        __spl_ao_set($this, $key, $value);
    }

    public function offsetUnset(mixed $key): void {
        __spl_check_key($key, $this, 'unset');
        $this->__checkSorting();
        __spl_ao_unset($this, $key);
    }

    public function append(mixed $value): void {
        if (__spl_ao_is_object($this)) {
            throw new Error('Cannot append properties to objects, use ' . static::class . '::offsetSet() instead');
        }
        $this->offsetSet(null, $value);
    }

    private function __checkSorting(): void {
        if ($this->__sorting > 0) {
            throw new Error('Modification of ArrayObject during sorting is prohibited');
        }
    }

    // spl_array_method calls the function of the same name.
    private function __checkFunction(string $function): void {
        if (!function_exists($function)) {
            throw new Error("Cannot call method $function when function $function is disabled");
        }
    }

    public function getArrayCopy(): array { return __spl_ao_table($this); }
    public function count(): int { return __spl_ao_count($this); }

    public function exchangeArray(array|object $array): array {
        $this->__checkSorting();
        $old = __spl_ao_table($this);
        __spl_check_storage($array, $this, 'ArrayObject::exchangeArray');
        if ($array instanceof ArrayObject || $array instanceof ArrayIterator) {
            $this->flags |= __spl_ao_flags($array);
        }
        $this->storage = $array;
        return $old;
    }

    public function getFlags(): int { return $this->flags; }
    public function setFlags(int $flags): void { $this->flags = $flags; }
    public function getIteratorClass(): string { return $this->iteratorClass; }
    public function setIteratorClass(string $iteratorClass): void {
        if (!is_a($iteratorClass, ArrayIterator::class, true)) {
            throw new TypeError("ArrayObject::setIteratorClass(): Argument #1 (\$iteratorClass) must be a class name derived from ArrayIterator, \"$iteratorClass\" given");
        }
        $this->iteratorClass = $iteratorClass;
    }

    public function getIterator(): Iterator {
        $class = $this->iteratorClass;
        // The constructor is not called (spl_array_object_new_ex).
        $iterator = \Reflection\Internal\instantiate($class);
        $iterator->__shareStorage($this, $this->flags);
        return $iterator;
    }

    // A clone has a copy of the elements (spl_array_object_new_ex).
    public function __clone() {
        $storage = $this->storage;
        if ($storage !== $this && is_object($storage)) {
            // What was its own storage is so in the copy too.
            $self = $storage instanceof self && get_class($storage) === static::class && $storage->storage === $storage;
            $this->storage = $self ? $this : __spl_ao_table($this);
        }
    }

    public function asort(int $flags = SORT_REGULAR): true {
        $this->__checkFunction('asort');
        $array = __spl_ao_table($this);
        $this->__sorting++;
        try {
            asort($array, $flags);
        } finally {
            $this->__sorting--;
        }
        __spl_ao_replace($this, $array);
        return true;
    }
    public function ksort(int $flags = SORT_REGULAR): true {
        $this->__checkFunction('ksort');
        $array = __spl_ao_table($this);
        $this->__sorting++;
        try {
            ksort($array, $flags);
        } finally {
            $this->__sorting--;
        }
        __spl_ao_replace($this, $array);
        return true;
    }
    public function uasort($callback): true {
        $this->__checkFunction('uasort');
        $array = __spl_ao_table($this);
        $this->__sorting++;
        try {
            uasort($array, $callback);
        } finally {
            $this->__sorting--;
        }
        __spl_ao_replace($this, $array);
        return true;
    }
    public function uksort($callback): true {
        $this->__checkFunction('uksort');
        $array = __spl_ao_table($this);
        $this->__sorting++;
        try {
            uksort($array, $callback);
        } finally {
            $this->__sorting--;
        }
        __spl_ao_replace($this, $array);
        return true;
    }
    public function natsort(): true {
        $this->__checkFunction('natsort');
        if (func_num_args() > 0) {
            throw new ArgumentCountError(static::class . '::natsort() expects exactly 0 arguments, ' . func_num_args() . ' given');
        }
        $array = __spl_ao_table($this);
        natsort($array);
        __spl_ao_replace($this, $array);
        return true;
    }
    public function natcasesort(): true {
        $this->__checkFunction('natcasesort');
        if (func_num_args() > 0) {
            throw new ArgumentCountError(static::class . '::natcasesort() expects exactly 0 arguments, ' . func_num_args() . ' given');
        }
        $array = __spl_ao_table($this);
        natcasesort($array);
        __spl_ao_replace($this, $array);
        return true;
    }

    // With ARRAY_AS_PROPS an unknown property is an element of the storage.
    public function __get($name) {
        if ($this->flags & self::ARRAY_AS_PROPS) {
            return $this->offsetGet($name);
        }
        // The state of these two is no property; other hidden ones are.
        foreach (get_mangled_object_vars($this) as $key => $unused) {
            $parts = explode("\0", (string) $key);
            if (count($parts) === 3 && $parts[2] === $name) {
                $visibility = $parts[1] === '*' ? 'protected' : 'private';
                throw new Error("Cannot access $visibility property " . static::class . "::$$name");
            }
        }
        trigger_error('Undefined property: ' . static::class . '::$' . $name, E_USER_WARNING);
        return null;
    }

    public function __set($name, $value) {
        if ($this->flags & self::ARRAY_AS_PROPS) {
            $this->offsetSet($name, $value);
        } else {
            $this->$name = $value;
        }
    }

    public function __isset($name) {
        return ($this->flags & self::ARRAY_AS_PROPS) && $this->offsetExists($name) && $this->offsetGet($name) !== null;
    }

    public function __unset($name) {
        if ($this->flags & self::ARRAY_AS_PROPS) {
            $this->offsetUnset($name);
        }
    }

    public function serialize(): string {
        return __spl_legacy_serialize($this, $this->flags, $this->storage, __spl_debug($this, 'ArrayObject', ['flags', 'iteratorClass', 'storage', '__sorting'], []));
    }

    public function unserialize(string $data): void {
        if ($data === '') {
            return;
        }
        $this->__checkSorting();
        $read = __spl_read_array($data, __METHOD__ . '()');
        if (is_int($read)) {
            throw new UnexpectedValueException("Error at offset $read of " . strlen($data) . " bytes");
        }
        [$flags, $storage, $members] = $read;
        $this->flags = $flags & 0xFFFF;
        if (is_object($storage)) {
            __spl_check_storage($storage, $this, 'ArrayObject::unserialize');
        }
        $this->storage = $storage ?? $this;
        __spl_load_properties($this, $members);
    }

    public function __serialize(): array {
        $members = __spl_debug($this, 'ArrayObject', ['flags', 'iteratorClass', 'storage', '__sorting'], []);
        $self = $this->storage === $this;
        $iteratorClass = $this->iteratorClass === 'ArrayIterator' ? null : $this->iteratorClass;
        return [$self ? $this->flags | 0x1000000 : $this->flags, $self ? null : $this->storage, $members, $iteratorClass];
    }

    public function __unserialize(array $data): void {
        if (!isset($data[0], $data[2]) || !array_key_exists(1, $data) || !is_int($data[0]) || !is_array($data[2])
            || isset($data[3]) && !is_string($data[3])) {
            throw new UnexpectedValueException('Incomplete or ill-typed serialization data');
        }
        $this->flags = $data[0] & 0xFFFF;
        if ($data[0] & 0x1000000) {
            $this->storage = $this;
        } else {
            if (!is_array($data[1]) && !is_object($data[1])) {
                throw new InvalidArgumentException('Passed variable is not an array or object');
            }
            __spl_check_storage($data[1], $this, 'ArrayObject::__unserialize');
            $this->storage = $data[1];
        }
        __spl_load_properties($this, $data[2]);
        if (isset($data[3])) {
            if (!class_exists($data[3])) {
                throw new UnexpectedValueException("Cannot deserialize ArrayObject with iterator class '{$data[3]}'; no such class exists");
            }
            if (!is_a($data[3], ArrayIterator::class, true)) {
                throw new UnexpectedValueException("Cannot deserialize ArrayObject with iterator class '{$data[3]}'; this class is not derived from ArrayIterator");
            }
            $this->iteratorClass = $data[3];
        }
    }

    public function __debugInfo(): array {
        $shown = $this->storage === $this ? [] : ['storage' => $this->storage];
        return __spl_debug($this, 'ArrayObject', ['flags', 'iteratorClass', 'storage', '__sorting'], $shown);
    }
}

class ArrayIterator implements SeekableIterator, ArrayAccess, Serializable, Countable {
    public const STD_PROP_LIST = 1;
    public const ARRAY_AS_PROPS = 2;

    private $storage = [];
    private $flags = 0;
    private $__sorting = 0;
    // Where the iterator is: the place in the table and the key seen there.
    private $position = 0;
    private $current = null;

    public function __construct(array|object $array = [], int $flags = 0) {
        if (func_num_args() === 0) {
            return;
        }
        __spl_check_storage($array, $this, 'ArrayIterator::__construct');
        if (func_num_args() === 1 && ($array instanceof ArrayObject || $array instanceof ArrayIterator)) {
            $flags = __spl_ao_flags($array);
        }
        $this->storage = $array;
        $this->flags = $flags;
    }

    // A copy of what was its own storage is its own again.
    public function __clone() {
        $storage = $this->storage;
        if ($storage !== $this && $storage instanceof self && get_class($storage) === static::class && $storage->storage === $storage) {
            $this->storage = $this;
        }
    }

    public function __shareStorage(object $container, int $flags): void {
        $this->storage = $container;
        $this->flags = $flags;
    }

    public function offsetExists(mixed $key): bool {
        __spl_check_key($key, $this, 'isset');
        return __spl_ao_get($this, $key) !== null;
    }

    public function offsetGet(mixed $key): mixed {
        __spl_check_key($key, $this);
        return __spl_offset_get($this, $key);
    }

    public function offsetSet(mixed $key, mixed $value): void {
        __spl_check_key($key, $this);
        $this->__checkSorting();
        if ($key === null && __spl_ao_is_object($this)) {
            throw new Error('Cannot append properties to objects, use ' . static::class . '::offsetSet() instead');
        }
        __spl_ao_set($this, $key, $value);
    }

    public function offsetUnset(mixed $key): void {
        __spl_check_key($key, $this, 'unset');
        $this->__checkSorting();
        __spl_ao_unset($this, $key);
    }

    public function append(mixed $value): void {
        if (__spl_ao_is_object($this)) {
            throw new Error('Cannot append properties to objects, use ' . static::class . '::offsetSet() instead');
        }
        $this->offsetSet(null, $value);
    }

    private function __checkSorting(): void {
        if ($this->__sorting > 0) {
            throw new Error('Modification of ArrayObject during sorting is prohibited');
        }
    }

    public function getArrayCopy(): array { return __spl_ao_table($this); }
    public function count(): int { return __spl_ao_count($this); }

    #[\Deprecated(since: '8.6')]
    public function getFlags(): int { return $this->flags; }
    #[\Deprecated(since: '8.6')]
    public function setFlags(int $flags): void { $this->flags = $flags; }

    protected function __flags(): int { return $this->flags; }

    // The entry the iterator is at, or null past the end.
    private function __entry(): ?array {
        $entry = __spl_ao_entry($this, $this->position, $this->current);
        $this->position = $entry[0];
        $this->current = $entry[1] ?? null;
        return isset($entry[1]) ? $entry : null;
    }

    public function rewind(): void {
        $this->position = 0;
        $this->current = null;
        $this->__entry();
    }

    public function valid(): bool { return $this->__entry() !== null; }

    public function current(): mixed {
        $entry = $this->__entry();
        return $entry === null ? null : $entry[2];
    }

    public function key(): string|int|null {
        $entry = $this->__entry();
        return $entry === null ? null : $entry[1];
    }

    public function next(): void {
        if ($this->__entry() !== null) {
            $this->position++;
            $this->current = null;
            $this->__entry();
        }
    }

    public function seek(int $offset): void {
        if ($offset >= 0) {
            $this->rewind();
            for ($i = 0; $i < $offset && $this->__entry() !== null; $i++) {
                $this->next();
            }
            if ($this->__entry() !== null) {
                return;
            }
        }
        throw new OutOfBoundsException("Seek position $offset is out of range");
    }

    #[\Deprecated(since: '8.6')]
    public function asort(int $flags = SORT_REGULAR): true {
        $array = __spl_ao_table($this);
        $this->__sorting++;
        try {
            asort($array, $flags);
        } finally {
            $this->__sorting--;
        }
        __spl_ao_replace($this, $array);
        $this->rewind();
        return true;
    }
    #[\Deprecated(since: '8.6')]
    public function ksort(int $flags = SORT_REGULAR): true {
        $array = __spl_ao_table($this);
        $this->__sorting++;
        try {
            ksort($array, $flags);
        } finally {
            $this->__sorting--;
        }
        __spl_ao_replace($this, $array);
        $this->rewind();
        return true;
    }
    #[\Deprecated(since: '8.6')]
    public function uasort($callback): true {
        $array = __spl_ao_table($this);
        $this->__sorting++;
        try {
            uasort($array, $callback);
        } finally {
            $this->__sorting--;
        }
        __spl_ao_replace($this, $array);
        $this->rewind();
        return true;
    }
    #[\Deprecated(since: '8.6')]
    public function uksort($callback): true {
        $array = __spl_ao_table($this);
        $this->__sorting++;
        try {
            uksort($array, $callback);
        } finally {
            $this->__sorting--;
        }
        __spl_ao_replace($this, $array);
        $this->rewind();
        return true;
    }
    #[\Deprecated(since: '8.6')]
    public function natsort(): true {
        if (func_num_args() > 0) {
            throw new ArgumentCountError(static::class . '::natsort() expects exactly 0 arguments, ' . func_num_args() . ' given');
        }
        $array = __spl_ao_table($this);
        natsort($array);
        __spl_ao_replace($this, $array);
        $this->rewind();
        return true;
    }
    #[\Deprecated(since: '8.6')]
    public function natcasesort(): true {
        if (func_num_args() > 0) {
            throw new ArgumentCountError(static::class . '::natcasesort() expects exactly 0 arguments, ' . func_num_args() . ' given');
        }
        $array = __spl_ao_table($this);
        natcasesort($array);
        __spl_ao_replace($this, $array);
        $this->rewind();
        return true;
    }

    // With ARRAY_AS_PROPS an unknown property is an element of the storage.
    public function __get($name) {
        if ($this->flags & self::ARRAY_AS_PROPS) {
            return $this->offsetGet($name);
        }
        // The state of these two is no property; other hidden ones are.
        foreach (get_mangled_object_vars($this) as $key => $unused) {
            $parts = explode("\0", (string) $key);
            if (count($parts) === 3 && $parts[2] === $name) {
                $visibility = $parts[1] === '*' ? 'protected' : 'private';
                throw new Error("Cannot access $visibility property " . static::class . "::$$name");
            }
        }
        trigger_error('Undefined property: ' . static::class . '::$' . $name, E_USER_WARNING);
        return null;
    }

    public function __set($name, $value) {
        if ($this->flags & self::ARRAY_AS_PROPS) {
            $this->offsetSet($name, $value);
        } else {
            $this->$name = $value;
        }
    }

    public function __isset($name) {
        return ($this->flags & self::ARRAY_AS_PROPS) && $this->offsetExists($name) && $this->offsetGet($name) !== null;
    }

    public function __unset($name) {
        if ($this->flags & self::ARRAY_AS_PROPS) {
            $this->offsetUnset($name);
        }
    }

    #[\Deprecated(since: '8.6')]
    public function serialize(): string {
        return __spl_legacy_serialize($this, $this->flags, $this->storage, __spl_debug($this, 'ArrayIterator', ['flags', 'storage', '__sorting', 'position', 'current'], []));
    }

    #[\Deprecated(since: '8.6')]
    public function unserialize(string $data): void {
        if ($data === '') {
            return;
        }
        $this->__checkSorting();
        $read = __spl_read_array($data, __METHOD__ . '()');
        if (is_int($read)) {
            throw new UnexpectedValueException("Error at offset $read of " . strlen($data) . " bytes");
        }
        [$flags, $storage, $members] = $read;
        $this->flags = $flags & 0xFFFF;
        if (is_object($storage)) {
            __spl_check_storage($storage, $this, 'ArrayIterator::unserialize');
        }
        $this->storage = $storage ?? $this;
        __spl_load_properties($this, $members);
        $this->rewind();
    }

    public function __serialize(): array {
        $members = __spl_debug($this, 'ArrayIterator', ['flags', 'storage', '__sorting', 'position', 'current'], []);
        $self = $this->storage === $this;
        return [$self ? $this->flags | 0x1000000 : $this->flags, $self ? null : $this->storage, $members, null];
    }

    public function __unserialize(array $data): void {
        if (!isset($data[0], $data[2]) || !array_key_exists(1, $data) || !is_int($data[0]) || !is_array($data[2])
            || isset($data[3]) && !is_string($data[3])) {
            throw new UnexpectedValueException('Incomplete or ill-typed serialization data');
        }
        $this->flags = $data[0] & 0xFFFF;
        if ($data[0] & 0x1000000) {
            $this->storage = $this;
        } else {
            if (!is_array($data[1]) && !is_object($data[1])) {
                throw new InvalidArgumentException('Passed variable is not an array or object');
            }
            __spl_check_storage($data[1], $this, 'ArrayIterator::__unserialize');
            $this->storage = $data[1];
        }
        __spl_load_properties($this, $data[2]);
        $this->rewind();
    }

    public function __debugInfo(): array {
        $shown = $this->storage === $this ? [] : ['storage' => $this->storage];
        return __spl_debug($this, 'ArrayIterator', ['flags', 'storage', '__sorting', 'position', 'current'], $shown);
    }
}
