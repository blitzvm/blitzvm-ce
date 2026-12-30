<?php
// Follows ext/spl/spl_iterators.c of php-src (Modified BSD License, The PHP
// Group and Contributors); see THIRD_PARTY_NOTICES.md.
// SPL iterator interfaces and classes (ext/spl/spl_iterators.c, spl_observer.c, spl_array.c).
// Ported method by method: the order of rewind/valid/current/key/next calls on the inner
// iterator is observable and follows spl_dual_it_* / spl_recursive_it_* in php-src 8.6.

interface OuterIterator extends Iterator
{
    public function getInnerIterator(): ?Iterator;
}

interface RecursiveIterator extends Iterator
{
    public function hasChildren(): bool;

    public function getChildren(): ?RecursiveIterator;
}

interface SplObserver
{
    public function update(SplSubject $subject): void;
}

interface SplSubject
{
    public function attach(SplObserver $observer): void;

    public function detach(SplObserver $observer): void;

    public function notify(): void;
}

// spl_dual_it_*: IteratorIterator and every class that wraps one inner iterator.
class IteratorIterator implements OuterIterator
{
    public function __debugInfo(): array { return __spl_debug_iterator($this); }

    protected ?Iterator $__it = null;
    protected bool $__ctor = false;
    protected bool $__has = false;
    protected mixed $__cur = null;
    protected bool $__hasKey = false;
    protected mixed $__key = null;
    protected int $__pos = 0;

    public function __construct(Traversable $iterator, ?string $class = null)
    {
        if (func_num_args() > 2) {
            throw new ArgumentCountError('IteratorIterator::__construct() expects at most 2 arguments, ' . func_num_args() . ' given');
        }
        $this->__splInit($iterator, $class);
    }

    // spl_dual_it_construct, the part shared by every dual iterator: unwrap aggregates.
    protected function __splInit(Traversable $iterator, ?string $class = null): void
    {
        if (!($iterator instanceof Iterator)) {
            if ($class !== null) {
                if (!class_exists($class) && !interface_exists($class)) {
                    throw new LogicException('Class to downcast to not found or not base class or does not implement Traversable');
                }
                if (!($iterator instanceof $class)) {
                    throw new LogicException('Class to downcast to not found or not base class or does not implement Traversable');
                }
            }
            // Cast to a class, it is that class's iterator, even if a
            // subclass has another.
            if ($class !== null && $iterator instanceof IteratorAggregate) {
                $iterator = (new ReflectionMethod($class, 'getIterator'))->invoke($iterator);
            }
            while ($iterator instanceof IteratorAggregate && !($iterator instanceof Iterator)) {
                $outer = $iterator;
                $iterator = $outer->getIterator();
                if (!($iterator instanceof Traversable)) {
                    throw new LogicException(get_class($outer) . '::getIterator() must return an object that implements Traversable');
                }
            }
        }
        $this->__it = $iterator;
        $this->__ctor = true;
    }

    protected function __splCheck(): void
    {
        if (!$this->__ctor) {
            throw new Error('The object is in an invalid state as the parent constructor was not called');
        }
    }

    // spl_dual_it_free
    protected function __splFree(): void
    {
        $this->__has = false;
        $this->__cur = null;
        $this->__hasKey = false;
        $this->__key = null;
    }

    // spl_dual_it_rewind
    protected function __splRewind(): void
    {
        $this->__splFree();
        $this->__pos = 0;
        $this->__it->rewind();
    }

    // spl_dual_it_fetch
    protected function __splFetch(bool $checkMore): bool
    {
        $this->__splFree();
        if (!$checkMore || $this->__it->valid()) {
            $this->__cur = $this->__it->current();
            $this->__has = true;
            $this->__key = $this->__it->key();
            $this->__hasKey = true;

            return true;
        }

        return false;
    }

    // spl_dual_it_next
    protected function __splNext(bool $free): void
    {
        if ($free) {
            $this->__splFree();
        } elseif ($this->__it === null) {
            throw new Error("The inner constructor wasn't initialized with an iterator instance");
        }
        $this->__it->next();
        $this->__pos++;
    }

    public function getInnerIterator(): ?Iterator
    {
        $this->__splCheck();

        return $this->__it;
    }

    // The public methods below are spl_dual_it_rewind/fetch/next written out in one body each (no helper calls):
    // they run once per element of every wrapper level. The order of calls on the inner iterator is php's.
    public function rewind(): void
    {
        if (!$this->__ctor) {
            $this->__splCheck();
        }
        $this->__has = false;
        $this->__cur = null;
        $this->__hasKey = false;
        $this->__key = null;
        $this->__pos = 0;
        $it = $this->__it;
        $it->rewind();
        if ($it->valid()) {
            $this->__cur = $it->current();
            $this->__has = true;
            $this->__key = $it->key();
            $this->__hasKey = true;
        }
    }

    public function valid(): bool
    {
        if (!$this->__ctor) {
            $this->__splCheck();
        }

        return $this->__has;
    }

    public function key(): mixed
    {
        if (!$this->__ctor) {
            $this->__splCheck();
        }

        return $this->__hasKey ? $this->__key : null;
    }

    public function current(): mixed
    {
        if (!$this->__ctor) {
            $this->__splCheck();
        }

        return $this->__has ? $this->__cur : null;
    }

    public function next(): void
    {
        if (!$this->__ctor) {
            $this->__splCheck();
        }
        $this->__has = false;
        $this->__cur = null;
        $this->__hasKey = false;
        $this->__key = null;
        $it = $this->__it;
        $it->next();
        $this->__pos++;
        if ($it->valid()) {
            $this->__cur = $it->current();
            $this->__has = true;
            $this->__key = $it->key();
            $this->__hasKey = true;
        }
    }

    // spl_dual_it_get_method: methods the wrapper lacks are looked up on the inner iterator.
    public function __call(string $name, array $arguments): mixed
    {
        if ($this->__it !== null && method_exists($this->__it, $name)) {
            return $this->__it->$name(...$arguments);
        }

        throw new Error('Call to undefined method ' . static::class . '::' . $name . '()');
    }
}

abstract class FilterIterator extends IteratorIterator
{
    abstract public function accept(): bool;

    public function __construct(Iterator $iterator)
    {
        $this->__splInit($iterator);
    }

    // spl_filter_it_fetch
    protected function __splFilterFetch(): void
    {
        while ($this->__splFetch(true)) {
            if ($this->accept()) {
                return;
            }
            $this->__it->next();
        }
        $this->__splFree();
    }

    // spl_filter_it_rewind and spl_filter_it_next with spl_filter_it_fetch and spl_dual_it_fetch written out:
    // each round frees the element, asks valid(), fetches current() and key(), then accept().
    public function rewind(): void
    {
        if (!$this->__ctor) {
            $this->__splCheck();
        }
        $this->__pos = 0;
        $it = $this->__it;
        $this->__has = false;
        $this->__cur = null;
        $this->__hasKey = false;
        $this->__key = null;
        $it->rewind();
        while ($it->valid()) {
            $this->__cur = $it->current();
            $this->__has = true;
            $this->__key = $it->key();
            $this->__hasKey = true;
            if ($this->accept()) {
                return;
            }
            $it->next();
            $this->__has = false;
            $this->__cur = null;
            $this->__hasKey = false;
            $this->__key = null;
        }
    }

    public function next(): void
    {
        if (!$this->__ctor) {
            $this->__splCheck();
        }
        $it = $this->__it;
        $this->__has = false;
        $this->__cur = null;
        $this->__hasKey = false;
        $this->__key = null;
        $it->next();
        $this->__pos++;
        while ($it->valid()) {
            $this->__cur = $it->current();
            $this->__has = true;
            $this->__key = $it->key();
            $this->__hasKey = true;
            if ($this->accept()) {
                return;
            }
            $it->next();
            $this->__has = false;
            $this->__cur = null;
            $this->__hasKey = false;
            $this->__key = null;
        }
    }
}

class CallbackFilterIterator extends FilterIterator
{
    protected $__callback;

    public function __construct(Iterator $iterator, callable $callback)
    {
        $this->__splInit($iterator);
        $this->__callback = $callback;
    }

    public function accept(): bool
    {
        if (!$this->__has || !$this->__hasKey) {
            return false;
        }

        // The callback gets copies: one that asks for a reference is told.
        return call_user_func($this->__callback, $this->__cur, $this->__key, $this->__it);
    }
}

abstract class RecursiveFilterIterator extends FilterIterator implements RecursiveIterator
{
    public function __construct(RecursiveIterator $iterator)
    {
        $this->__splInit($iterator);
    }

    public function hasChildren(): bool
    {
        if (!$this->__ctor) {
            $this->__splCheck();
        }

        return $this->__it->hasChildren();
    }

    public function getChildren(): ?RecursiveFilterIterator
    {
        if (!$this->__ctor) {
            $this->__splCheck();
        }

        return new static($this->__it->getChildren());
    }
}

class RecursiveCallbackFilterIterator extends CallbackFilterIterator implements RecursiveIterator
{
    public function __construct(RecursiveIterator $iterator, callable $callback)
    {
        $this->__splInit($iterator);
        $this->__callback = $callback;
    }

    public function hasChildren(): bool
    {
        $this->__splCheck();

        return $this->__it->hasChildren();
    }

    public function getChildren(): RecursiveCallbackFilterIterator
    {
        $this->__splCheck();

        return new static($this->__it->getChildren(), $this->__callback);
    }
}

class ParentIterator extends RecursiveFilterIterator
{
    public function __construct(RecursiveIterator $iterator)
    {
        $this->__splInit($iterator);
    }

    public function accept(): bool
    {
        $this->__splCheck();

        return $this->__it->hasChildren();
    }
}

class RecursiveArrayIterator extends ArrayIterator implements RecursiveIterator
{
    public const CHILD_ARRAYS_ONLY = 4;

    public function hasChildren(): bool
    {
        if (!$this->valid()) {
            return false;
        }
        $entry = $this->current();

        return is_array($entry) || (is_object($entry) && ($this->__flags() & self::CHILD_ARRAYS_ONLY) === 0);
    }

    public function getChildren(): ?RecursiveArrayIterator
    {
        if (!$this->valid()) {
            return null;
        }
        $entry = $this->current();
        if (is_object($entry)) {
            if ($this->__flags() & self::CHILD_ARRAYS_ONLY) {
                return null;
            }
            if ($entry instanceof static) {
                return $entry;
            }
        }

        return new static($entry, $this->__flags());
    }
}

// spl_recursive_it_*: the traversal state machine, one entry per level of nesting.
// Whether SimpleXML's own iterator stands on nothing. The valid() a subclass
// declares is not asked, as it is not one of the calls PHP makes here.
function __spl_off_element(object $iterator): bool {
    return $iterator instanceof SimpleXMLElement
        && !(new ReflectionMethod(SimpleXMLElement::class, 'valid'))->invoke($iterator);
}

class RecursiveIteratorIterator implements OuterIterator
{
    public function __debugInfo(): array { return __spl_debug_iterator($this); }

    public const LEAVES_ONLY = 0;
    public const SELF_FIRST = 1;
    public const CHILD_FIRST = 2;
    public const CATCH_GET_CHILD = 16;

    // RS_NEXT, RS_TEST, RS_SELF, RS_CHILD, RS_START
    private const RS_NEXT = 0;
    private const RS_TEST = 1;
    private const RS_SELF = 2;
    private const RS_CHILD = 3;
    private const RS_START = 4;

    protected array $__its = [];
    protected array $__states = [];
    protected array $__curs = [];
    protected array $__hasCur = [];
    protected int $__level = 0;
    protected int $__mode = 0;
    protected int $__flags = 0;
    protected int $__maxDepth = -1;
    protected bool $__inIteration = false;
    protected bool $__ready = false;
    //
    // 8 callGetChildren, 16 beginChildren, 32 endChildren, 64 nextElement.
    protected int $__hooks = 0;

    public function __construct(object $iterator, int $mode = RecursiveIteratorIterator::LEAVES_ONLY, int $flags = 0)
    {
        $this->__splRitInit($iterator, $mode, $flags);
    }

    protected function __splRitInit(object $iterator, int $mode, int $flags): void
    {
        if ($iterator instanceof IteratorAggregate && !($iterator instanceof Iterator)) {
            $aggregate = $iterator;
            $iterator = $aggregate->getIterator();
            if (!($iterator instanceof Traversable)) {
                throw new LogicException(get_class($aggregate) . '::getIterator() must return an object that implements Traversable');
            }
        }
        if (!($iterator instanceof RecursiveIterator)) {
            throw new InvalidArgumentException('An instance of RecursiveIterator or IteratorAggregate creating it is required');
        }
        $this->__level = 0;
        $this->__mode = $mode;
        $this->__flags = $flags;
        $this->__maxDepth = -1;
        $this->__inIteration = false;
        $this->__its = [$iterator];
        $this->__states = [self::RS_START];
        $this->__curs = [null];
        $this->__hasCur = [false];
        $this->__hooks = 127;
        $this->__ready = true;
    }

    protected function __splRitCheck(): void
    {
        if (!$this->__ready) {
            throw new Error('Object is not initialized');
        }
    }

    private function __splCanCatch(): bool
    {
        return ($this->__flags & self::CATCH_GET_CHILD) !== 0;
    }

    // spl_recursive_it_move_forward_ex. The hooks a subclass overrides are called, the others not (php keeps a
    // function pointer only for an override, spl_recursive_it_it_construct); without a callHasChildren or
    // callGetChildren override the sub iterator is asked directly.
    private function __splRitForward(): void
    {
        if (!$this->__ready) {
            $this->__splRitCheck();
        }
        $hooks = $this->__hooks;
        while (true) {
            $level = $this->__level;
            $iterator = $this->__its[$level];
            switch ($this->__states[$level]) {
                case self::RS_NEXT:
                    try {
                        $this->__hasCur[$level] = false;
                        $iterator->next();
                    } catch (Throwable $e) {
                        if (!$this->__splCanCatch()) {
                            throw $e;
                        }
                    }
                    // fall through
                case self::RS_START:
                    $valid = $iterator->valid();
                    if ($this->__level !== $level || $this->__its[$this->__level] !== $iterator) {
                        return;
                    }
                    if (!$valid) {
                        break;
                    }
                    $this->__states[$level] = self::RS_TEST;
                    // fall through
                case self::RS_TEST:
                    $hasChildren = false;
                    try {
                        $hasChildren = ($hooks & 4) !== 0 ? $this->callHasChildren() : $this->__its[$this->__level]->hasChildren();
                    } catch (Throwable $e) {
                        if (!$this->__splCanCatch()) {
                            $this->__states[$this->__level] = self::RS_NEXT;
                            throw $e;
                        }
                    }
                    if ($hasChildren) {
                        if ($this->__maxDepth === -1 || $this->__maxDepth > $this->__level) {
                            $this->__states[$this->__level] = $this->__mode === self::SELF_FIRST ? self::RS_SELF : self::RS_CHILD;
                            continue 2;
                        } elseif ($this->__mode === self::LEAVES_ONLY) {
                            // Not a leaf and not recursed into: skip it.
                            $this->__states[$this->__level] = self::RS_NEXT;
                            continue 2;
                        }
                    }
                    $this->__states[$this->__level] = self::RS_NEXT;
                    if (($hooks & 64) !== 0) {
                        try {
                            $this->nextElement();
                        } catch (Throwable $e) {
                            if (!$this->__splCanCatch()) {
                                throw $e;
                            }
                        }
                    }

                    return;
                case self::RS_SELF:
                    if (($hooks & 64) !== 0 && ($this->__mode === self::SELF_FIRST || $this->__mode === self::CHILD_FIRST)) {
                        $this->nextElement();
                    }
                    $this->__states[$this->__level] = $this->__mode === self::SELF_FIRST ? self::RS_CHILD : self::RS_NEXT;

                    return;
                case self::RS_CHILD:
                    try {
                        $child = ($hooks & 8) !== 0 ? $this->callGetChildren() : $this->__its[$this->__level]->getChildren();
                    } catch (Throwable $e) {
                        if (!$this->__splCanCatch()) {
                            throw $e;
                        }
                        $this->__states[$this->__level] = self::RS_NEXT;
                        continue 2;
                    }
                    if (!($child instanceof RecursiveIterator)) {
                        throw new UnexpectedValueException('Objects returned by RecursiveIterator::getChildren() must implement RecursiveIterator');
                    }
                    $this->__states[$this->__level] = $this->__mode === self::CHILD_FIRST ? self::RS_SELF : self::RS_NEXT;
                    $this->__level++;
                    $this->__its[$this->__level] = $child;
                    $this->__states[$this->__level] = self::RS_START;
                    $this->__curs[$this->__level] = null;
                    $this->__hasCur[$this->__level] = false;
                    $child->rewind();
                    if (($hooks & 16) !== 0) {
                        try {
                            $this->beginChildren();
                        } catch (Throwable $e) {
                            if (!$this->__splCanCatch()) {
                                throw $e;
                            }
                        }
                    }
                    continue 2;
            }
            // No more elements on this level.
            if ($this->__level > 0) {
                if (($hooks & 32) !== 0) {
                    try {
                        $this->endChildren();
                    } catch (Throwable $e) {
                        if (!$this->__splCanCatch()) {
                            throw $e;
                        }
                    }
                }
                if ($this->__level > 0 && $this->__its[$this->__level] === $iterator) {
                    unset($this->__its[$this->__level], $this->__states[$this->__level], $this->__curs[$this->__level], $this->__hasCur[$this->__level]);
                    $this->__level--;
                }
            } else {
                return;
            }
        }
    }

    public function rewind(): void
    {
        if (!$this->__ready) {
            $this->__splRitCheck();
        }
        while ($this->__level > 0) {
            unset($this->__its[$this->__level], $this->__states[$this->__level], $this->__curs[$this->__level], $this->__hasCur[$this->__level]);
            $this->__level--;
            if (($this->__hooks & 32) !== 0) {
                $this->endChildren();
            }
        }
        $this->__states[0] = self::RS_START;
        $this->__hasCur[0] = false;
        $this->__its[0]->rewind();
        if (($this->__hooks & 1) !== 0 && !$this->__inIteration) {
            $this->beginIteration();
        }
        $this->__inIteration = true;
        $this->__splRitForward();
    }

    // spl_recursive_it_valid_ex
    public function valid(): bool
    {
        if (!$this->__ready) {
            return false;
        }
        for ($level = $this->__level; $level >= 0; $level--) {
            if ($this->__its[$level]->valid()) {
                return true;
            }
        }
        if (($this->__hooks & 2) !== 0 && $this->__inIteration) {
            $this->endIteration();
        }
        $this->__inIteration = false;

        return false;
    }

    public function key(): mixed
    {
        if (!$this->__ready) {
            $this->__splRitCheck();
        }

        // SimpleXML's own iterator gives null where it stands on nothing.
        $iterator = $this->__its[$this->__level];

        return __spl_off_element($iterator) ? null : $iterator->key();
    }

    public function current(): mixed
    {
        if (!$this->__ready) {
            $this->__splRitCheck();
        }
        if (__spl_off_element($this->__its[$this->__level])) {
            return null;
        }
        $level = $this->__level;
        if (!$this->__hasCur[$level]) {
            $this->__curs[$level] = $this->__its[$level]->current();
            $this->__hasCur[$level] = true;
        }

        return $this->__curs[$level];
    }

    public function next(): void
    {
        $this->__splRitForward();
    }

    public function getDepth(): int
    {
        return $this->__level;
    }

    public function getSubIterator(?int $level = null): ?RecursiveIterator
    {
        if ($level === null) {
            $level = $this->__level;
        } elseif ($level < 0 || $level > $this->__level) {
            return null;
        }
        if (!$this->__ready) {
            throw new Error('The object is in an invalid state as the parent constructor was not called');
        }

        return $this->__its[$level];
    }

    public function getInnerIterator(): RecursiveIterator
    {
        $this->__splRitCheck();

        return $this->__its[$this->__level];
    }

    public function beginIteration(): void
    {
    }

    public function endIteration(): void
    {
    }

    public function callHasChildren(): bool
    {
        if (!$this->__ready) {
            return false;
        }

        return $this->__its[$this->__level]->hasChildren();
    }

    public function callGetChildren(): ?RecursiveIterator
    {
        $this->__splRitCheck();

        return $this->__its[$this->__level]->getChildren();
    }

    public function beginChildren(): void
    {
    }

    public function endChildren(): void
    {
    }

    public function nextElement(): void
    {
    }

    public function setMaxDepth(int $maxDepth = -1): void
    {
        if ($maxDepth < -1) {
            throw new ValueError('RecursiveIteratorIterator::setMaxDepth(): Argument #1 ($maxDepth) must be greater than or equal to -1');
        }
        $this->__maxDepth = min($maxDepth, 2147483647);
    }

    public function getMaxDepth(): int|false
    {
        return $this->__maxDepth === -1 ? false : $this->__maxDepth;
    }

    // spl_recursive_it_get_method: unknown methods go to the current sub iterator.
    public function __call(string $name, array $arguments): mixed
    {
        if (!$this->__ready) {
            throw new Error('The ' . static::class . " instance wasn't initialized properly");
        }
        $sub = $this->__its[$this->__level];
        if (method_exists($sub, $name)) {
            return $sub->$name(...$arguments);
        }

        throw new Error('Call to undefined method ' . static::class . '::' . $name . '()');
    }
}
