<?php
// SplFixedArray (ext/spl/spl_fixedarray.c): integer offsets 0..size-1 only.

class SplFixedArray implements IteratorAggregate, ArrayAccess, Countable, JsonSerializable {
    private $data = [];
    // The size asked for while a resize is running (cached_resize).
    private $__pending = null;

    public function __construct(int $size = 0) {
        if ($size < 0) {
            throw new ValueError('SplFixedArray::__construct(): Argument #1 ($size) must be greater than or equal to 0');
        }
        // Not while a resize runs its destructors (spl_fixedarray_resize).
        if ($this->__pending === null && !$this->data && $size > 0) {
            $this->data = array_fill(0, $size, null);
        }
    }

    public function count(): int { return count($this->data); }
    public function getSize(): int { return count($this->data); }
    public function toArray(): array { return $this->data; }

    public function setSize(int $size): true {
        if ($size < 0) {
            throw new ValueError('SplFixedArray::setSize(): Argument #1 ($size) must be greater than or equal to 0');
        }
        $this->__resize($size);
        return true;
    }

    // A destructor of a removed element may ask for another size, which is
    // applied when this one is done (spl_fixedarray_resize).
    private function __resize(int $size): void {
        if ($this->__pending !== null) {
            $this->__pending = $size;
            return;
        }
        $this->__pending = $size;
        try {
            do {
                $size = $this->__pending;
                if ($size < count($this->data)) {
                    $removed = array_splice($this->data, $size);
                    unset($removed);
                }
                while (count($this->data) < $size) {
                    $this->data[] = null;
                }
            } while ($this->__pending !== $size);
        } finally {
            $this->__pending = null;
        }
    }

    public static function fromArray(array $array, bool $preserveKeys = true): SplFixedArray {
        $result = new SplFixedArray();
        if (!$preserveKeys) {
            __spl_reserve(count($array));
            $result->data = array_values($array);
            return $result;
        }
        $last = -1;
        foreach ($array as $key => $value) {
            if (!is_int($key) || $key < 0) {
                throw new InvalidArgumentException('array must contain only positive integer keys');
            }
            $last = max($last, $key);
        }
        if ($last === PHP_INT_MAX) {
            throw new InvalidArgumentException('integer overflow detected');
        }
        __spl_reserve($last + 1);
        $result->setSize($last + 1);
        foreach ($array as $key => $value) {
            $result->data[$key] = $value;
        }
        return $result;
    }

    public function offsetExists($index): bool {
        $index = $this->__index($index);
        return $index >= 0 && $index < count($this->data) && $this->data[$index] !== null;
    }

    public function offsetGet($index): mixed {
        return $this->data[$this->__checked($index)];
    }

    public function offsetSet($index, mixed $value): void {
        if ($index === null) {
            throw new Error('[] operator not supported for SplFixedArray');
        }
        $this->data[$this->__checked($index)] = $value;
    }

    public function offsetUnset($index): void {
        $this->data[$this->__checked($index)] = null;
    }

    // Numeric strings, floats and booleans count as integers.
    private function __index(mixed $index): int {
        if ($index === null) {
            throw new Error('[] operator not supported for SplFixedArray');
        }
        if (is_int($index)) {
            return $index;
        }
        if (is_float($index)) {
            // As any integer operand, with the deprecation for a lost fraction.
            return $index | 0;
        }
        if (is_bool($index) || (is_string($index) && (string) (int) $index === $index)) {
            return (int) $index;
        }
        if (is_resource($index)) {
            $id = (int) $index;
            trigger_error("Resource ID#$id used as offset, casting to integer ($id)", E_USER_WARNING);
            return $id;
        }
        throw new TypeError('Cannot access offset of type ' . get_debug_type($index) . ' on SplFixedArray');
    }

    private function __checked(mixed $index): int {
        $index = $this->__index($index);
        if ($index < 0 || $index >= count($this->data)) {
            throw new OutOfBoundsException('Index invalid or out of range');
        }
        return $index;
    }

    public function getIterator(): Iterator {
        for ($i = 0; $i < count($this->data); $i++) {
            yield $i => $this->data[$i];
        }
    }

    public function jsonSerialize(): array { return $this->data; }

    public function __serialize(): array {
        return $this->data + __spl_debug($this, 'SplFixedArray', ['data', '__pending'], []);
    }

    public function __unserialize(array $data): void {
        // Only an empty array is filled, and not during a resize.
        if ($this->data || $this->__pending !== null) {
            return;
        }
        __spl_reserve(count($data));
        $elements = [];
        foreach ($data as $key => $value) {
            if (is_int($key)) {
                $elements[] = $value;
            } else {
                $this->$key = $value;
            }
        }
        $this->data = $elements;
    }

    public function __wakeup(): void {
        // PHP moves the properties into a table of their number of elements.
        __spl_reserve(count(get_object_vars($this)));
    }

    public function __debugInfo(): array {
        $properties = __spl_debug($this, 'SplFixedArray', ['data', '__pending'], []);
        return $this->data + $properties;
    }
}
