<?php
// SplHeap and SplPriorityQueue (ext/spl/spl_heap.c): a binary heap in a list,
// sifted the same way as PHP does, so equal elements come out in PHP's order.

abstract class SplHeap implements Iterator, Countable {
    private $flags = 0;
    private $isCorrupted = false;
    private $heap = [];
    private $writing = false;

    abstract protected function compare(mixed $value1, mixed $value2): int;

    public function insert(mixed $value): true {
        $this->__checkWritable();
        $position = count($this->heap);
        $this->heap[] = $value;
        $this->writing = true;
        try {
            while ($position > 0) {
                $parent = intdiv($position - 1, 2);
                if ($this->compare($this->heap[$parent], $value) >= 0) {
                    break;
                }
                $this->heap[$position] = $this->heap[$parent];
                $position = $parent;
            }
        } catch (Throwable $e) {
            $this->isCorrupted = true;
            $this->heap[$position] = $value;
            throw $e;
        } finally {
            $this->writing = false;
        }
        $this->heap[$position] = $value;
        return true;
    }

    public function extract(): mixed {
        $this->__checkWritable();
        if (!$this->heap) {
            throw new RuntimeException("Can't extract from an empty heap");
        }
        return $this->__deleteTop();
    }

    private function __deleteTop(): mixed {
        $top = $this->heap[0];
        $limit = intdiv(count($this->heap) - 1, 2);
        $bottom = array_pop($this->heap);
        $count = count($this->heap);
        if ($count === 0) {
            return $top;
        }
        $parent = 0;
        $this->writing = true;
        try {
            while ($parent < $limit) {
                $child = $parent * 2 + 1;
                if ($child + 1 < $count && $this->compare($this->heap[$child + 1], $this->heap[$child]) > 0) {
                    $child++;
                }
                if ($this->compare($bottom, $this->heap[$child]) >= 0) {
                    break;
                }
                $this->heap[$parent] = $this->heap[$child];
                $parent = $child;
            }
        } catch (Throwable $e) {
            $this->isCorrupted = true;
            $this->heap[$parent] = $bottom;
            throw $e;
        } finally {
            $this->writing = false;
        }
        $this->heap[$parent] = $bottom;
        return $top;
    }

    public function top(): mixed {
        $this->__checkCorrupted();
        if (!$this->heap) {
            throw new RuntimeException("Can't peek at an empty heap");
        }
        return $this->heap[0];
    }

    private function __checkWritable(): void {
        $this->__checkCorrupted();
        if ($this->writing) {
            throw new RuntimeException('Heap cannot be changed when it is already being modified.');
        }
    }

    private function __checkCorrupted(): void {
        if ($this->isCorrupted) {
            throw new RuntimeException('Heap is corrupted, heap properties are no longer ensured.');
        }
    }

    public function count(): int { return count($this->heap); }
    public function isEmpty(): bool { return !$this->heap; }
    public function isCorrupted(): bool { return $this->isCorrupted; }
    public function recoverFromCorruption(): true { $this->isCorrupted = false; return true; }

    // Iterating a heap takes the elements out of it.
    public function rewind(): void {}
    public function valid(): bool { return (bool) $this->heap; }
    public function key(): int { return count($this->heap) - 1; }
    public function current(): mixed { return $this->heap[0] ?? null; }

    public function next(): void {
        if ($this->writing) {
            $this->__checkWritable();
        }
        if ($this->heap) {
            $this->__deleteTop();
        }
    }

    public function __serialize(): array {
        $this->__checkCorrupted();
        if ($this->writing) {
            throw new RuntimeException('Cannot serialize heap while it is being modified.');
        }
        $members = __spl_debug($this, 'SplHeap', ['flags', 'isCorrupted', 'heap', 'writing'], []);
        return [$members, ['flags' => 0, 'heap_elements' => $this->heap]];
    }

    public function __unserialize(array $data): void {
        $this->__checkWritable();
        $invalid = 'Invalid serialization data for ' . static::class . ' object';
        if (count($data) !== 2 || !is_array($data[0] ?? null)) {
            throw new Exception($invalid);
        }
        __spl_load_properties($this, $data[0]);
        $state = $data[1] ?? null;
        if (!is_array($state) || !is_array($state['heap_elements'] ?? null)) {
            throw new Exception($invalid);
        }
        $this->heap = [];
        foreach ($state['heap_elements'] as $element) {
            $this->insert($element);
        }
        $this->__checkCorrupted();
    }

    public function __debugInfo(): array {
        return __spl_debug($this, 'SplHeap', ['flags', 'isCorrupted', 'heap', 'writing'],
            ['flags' => $this->flags, 'isCorrupted' => $this->isCorrupted, 'heap' => $this->heap]);
    }
}

class SplMinHeap extends SplHeap {
    protected function compare(mixed $value1, mixed $value2): int { return $value2 <=> $value1; }
}

class SplMaxHeap extends SplHeap {
    protected function compare(mixed $value1, mixed $value2): int { return $value1 <=> $value2; }
}

class SplPriorityQueue implements Iterator, Countable {
    public const EXTR_BOTH = 3;
    public const EXTR_PRIORITY = 2;
    public const EXTR_DATA = 1;

    private $flags = 1;
    private $isCorrupted = false;
    private $heap = [];
    private $writing = false;

    public function compare(mixed $priority1, mixed $priority2): int { return $priority1 <=> $priority2; }

    public function insert(mixed $value, mixed $priority): true {
        $this->__checkWritable();
        $element = ['data' => $value, 'priority' => $priority];
        $position = count($this->heap);
        $this->heap[] = $element;
        $this->writing = true;
        try {
            while ($position > 0) {
                $parent = intdiv($position - 1, 2);
                if ($this->compare($this->heap[$parent]['priority'], $priority) >= 0) {
                    break;
                }
                $this->heap[$position] = $this->heap[$parent];
                $position = $parent;
            }
        } catch (Throwable $e) {
            $this->isCorrupted = true;
            $this->heap[$position] = $element;
            throw $e;
        } finally {
            $this->writing = false;
        }
        $this->heap[$position] = $element;
        return true;
    }

    public function extract(): mixed {
        $this->__checkWritable();
        if (!$this->heap) {
            throw new RuntimeException("Can't extract from an empty heap");
        }
        return $this->__extracted($this->__deleteTop());
    }

    public function top(): mixed {
        $this->__checkCorrupted();
        if (!$this->heap) {
            throw new RuntimeException("Can't peek at an empty heap");
        }
        return $this->__extracted($this->heap[0]);
    }

    private function __deleteTop(): array {
        $top = $this->heap[0];
        $limit = intdiv(count($this->heap) - 1, 2);
        $bottom = array_pop($this->heap);
        $count = count($this->heap);
        if ($count === 0) {
            return $top;
        }
        $parent = 0;
        $this->writing = true;
        try {
            while ($parent < $limit) {
                $child = $parent * 2 + 1;
                if ($child + 1 < $count && $this->compare($this->heap[$child + 1]['priority'], $this->heap[$child]['priority']) > 0) {
                    $child++;
                }
                if ($this->compare($bottom['priority'], $this->heap[$child]['priority']) >= 0) {
                    break;
                }
                $this->heap[$parent] = $this->heap[$child];
                $parent = $child;
            }
        } catch (Throwable $e) {
            $this->isCorrupted = true;
            $this->heap[$parent] = $bottom;
            throw $e;
        } finally {
            $this->writing = false;
        }
        $this->heap[$parent] = $bottom;
        return $top;
    }

    // What top() and extract() give, as chosen by setExtractFlags().
    private function __extracted(array $element): mixed {
        return match ($this->flags) {
            self::EXTR_BOTH => $element,
            self::EXTR_PRIORITY => $element['priority'],
            default => $element['data'],
        };
    }

    public function setExtractFlags(int $flags): true {
        if (($flags & self::EXTR_BOTH) === 0) {
            throw new RuntimeException('Must specify at least one extract flag');
        }
        $this->flags = $flags & self::EXTR_BOTH;
        return true;
    }

    private function __checkWritable(): void {
        $this->__checkCorrupted();
        if ($this->writing) {
            throw new RuntimeException('Heap cannot be changed when it is already being modified.');
        }
    }

    private function __checkCorrupted(): void {
        if ($this->isCorrupted) {
            throw new RuntimeException('Heap is corrupted, heap properties are no longer ensured.');
        }
    }

    public function getExtractFlags(): int { return $this->flags; }
    public function count(): int { return count($this->heap); }
    public function isEmpty(): bool { return !$this->heap; }
    public function isCorrupted(): bool { return $this->isCorrupted; }
    public function recoverFromCorruption(): true { $this->isCorrupted = false; return true; }

    public function rewind(): void {}
    public function valid(): bool { return (bool) $this->heap; }
    public function key(): int { return count($this->heap) - 1; }
    public function current(): mixed { return $this->heap ? $this->__extracted($this->heap[0]) : null; }

    public function next(): void {
        if ($this->writing) {
            $this->__checkWritable();
        }
        if ($this->heap) {
            $this->__deleteTop();
        }
    }

    public function __serialize(): array {
        $this->__checkCorrupted();
        if ($this->writing) {
            throw new RuntimeException('Cannot serialize heap while it is being modified.');
        }
        $members = __spl_debug($this, 'SplPriorityQueue', ['flags', 'isCorrupted', 'heap', 'writing'], []);
        return [$members, ['flags' => $this->flags, 'heap_elements' => $this->heap]];
    }

    public function __unserialize(array $data): void {
        $this->__checkWritable();
        $invalid = 'Invalid serialization data for ' . static::class . ' object';
        if (count($data) !== 2 || !is_array($data[0] ?? null)) {
            throw new Exception($invalid);
        }
        __spl_load_properties($this, $data[0]);
        $state = $data[1] ?? null;
        if (!is_array($state) || !is_int($state['flags'] ?? null) || ($state['flags'] & self::EXTR_BOTH) === 0 || !is_array($state['heap_elements'] ?? null)) {
            throw new Exception($invalid);
        }
        foreach ($state['heap_elements'] as $element) {
            if (!is_array($element) || count($element) !== 2
                || !array_key_exists('data', $element) || !array_key_exists('priority', $element)) {
                throw new Exception($invalid);
            }
        }
        $this->flags = $state['flags'] & self::EXTR_BOTH;
        $this->heap = [];
        foreach ($state['heap_elements'] as $element) {
            $this->insert($element['data'], $element['priority']);
        }
        $this->__checkCorrupted();
    }

    public function __debugInfo(): array {
        return __spl_debug($this, 'SplPriorityQueue', ['flags', 'isCorrupted', 'heap', 'writing'],
            ['flags' => $this->flags, 'isCorrupted' => $this->isCorrupted, 'heap' => $this->heap]);
    }
}
