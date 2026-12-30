<?php
// The classes and interfaces that are part of the language. Methods with an
// empty body here are implemented in Rust (see the native method table).

interface Traversable {}

interface Iterator extends Traversable {
    public function current(): mixed;
    public function next(): void;
    public function key(): mixed;
    public function valid(): bool;
    public function rewind(): void;
}

interface IteratorAggregate extends Traversable {
    public function getIterator(): Traversable;
}

interface ArrayAccess {
    public function offsetExists(mixed $offset): bool;
    public function offsetGet(mixed $offset): mixed;
    public function offsetSet(mixed $offset, mixed $value): void;
    public function offsetUnset(mixed $offset): void;
}

interface Countable {
    public function count(): int;
}

interface Stringable {
    public function __toString(): string;
}

interface Serializable {
    public function serialize();
    public function unserialize(string $data);
}

// The methods every enum is given (zend_enum.c, zend_enum.stub.php).
interface UnitEnum {
    public static function cases(): array;
}

interface BackedEnum extends UnitEnum {
    public static function from(int|string $value): static;
    public static function tryFrom(int|string $value): ?static;
}

#[AllowDynamicProperties]
class stdClass {}

#[Attribute(Attribute::TARGET_CLASS)]
final class Attribute {
    public int $flags;
    const TARGET_CLASS = 1;
    const TARGET_FUNCTION = 2;
    const TARGET_METHOD = 4;
    const TARGET_PROPERTY = 8;
    const TARGET_CLASS_CONSTANT = 16;
    const TARGET_PARAMETER = 32;
    const TARGET_CONSTANT = 64;
    const TARGET_ALL = 127;
    const IS_REPEATABLE = 128;
    public function __construct(int $flags = Attribute::TARGET_ALL) { $this->flags = $flags; }
}

#[Attribute(Attribute::TARGET_CLASS)]
final class AllowDynamicProperties {}
#[Attribute(Attribute::TARGET_METHOD)]
final class ReturnTypeWillChange {}
#[Attribute(Attribute::TARGET_METHOD | Attribute::TARGET_PROPERTY | Attribute::TARGET_CLASS_CONSTANT)]
final class Override {}
#[Attribute(Attribute::TARGET_PARAMETER)]
final class SensitiveParameter {}
#[Attribute(Attribute::TARGET_ALL)]
final class DelayedTargetValidation {}
#[Attribute(Attribute::TARGET_METHOD | Attribute::TARGET_FUNCTION | Attribute::TARGET_CLASS_CONSTANT | Attribute::TARGET_CONSTANT | Attribute::TARGET_CLASS)]
final class Deprecated {
    public readonly ?string $message;
    public readonly ?string $since;
    public function __construct(?string $message = null, ?string $since = null) {
        $this->message = $message;
        $this->since = $since;
    }
}
#[Attribute(Attribute::TARGET_METHOD | Attribute::TARGET_FUNCTION)]
final class NoDiscard {
    public readonly ?string $message;
    public function __construct(?string $message = null) { $this->message = $message; }
}

final class SensitiveParameterValue {
    public function __construct(private readonly mixed $value) {}
    public function getValue(): mixed { return $this->value; }
    public function __debugInfo(): array { return []; }
}

final class Closure {
    public static function bind(Closure $closure, ?object $newThis, object|string|null $newScope = "static"): ?Closure {}
    public function bindTo(?object $newThis, object|string|null $newScope = "static"): ?Closure {}
    public function call(object $newThis, mixed ...$args): mixed {}
    public static function fromCallable(callable $callback): Closure {}
    public static function getCurrent(): Closure {}
}

final class Generator implements Iterator {
    public function rewind(): void {}
    public function valid(): bool {}
    public function current(): mixed {}
    public function key(): mixed {}
    public function next(): void {}
    public function send(mixed $value): mixed {}
    public function throw(Throwable $exception): mixed {}
    public function getReturn(): mixed {}
    public function __debugInfo(): array { return __generator_debug($this); }
}

interface Throwable extends Stringable {
    public function getMessage(): string;
    public function getCode();
    public function getFile(): string;
    public function getLine(): int;
    public function getTrace(): array;
    public function getPrevious(): ?Throwable;
    public function getTraceAsString(): string;
}

class Exception implements Throwable {
    protected $message = "";
    private string $string = "";
    protected $code = 0;
    protected string $file = "";
    protected int $line;
    private array $trace = [];
    private ?Throwable $previous = null;

    public function __construct(string $message = "", int $code = 0, ?Throwable $previous = null) {
        if ($message !== "") $this->message = $message;
        if ($code !== 0) $this->code = $code;
        if ($previous !== null) $this->previous = $previous;
    }
    public function __wakeup(): void {
        // A message or code of another type, as unserialize may put there.
        if (isset($this->message) && !is_string($this->message)) unset($this->message);
        if (isset($this->code) && !is_int($this->code) && !is_string($this->code)) unset($this->code);
    }
    final public function getMessage(): string { return $this->message; }
    final public function getCode() { return $this->code; }
    final public function getFile(): string { return $this->file; }
    final public function getLine(): int { return $this->line; }
    final public function getTrace(): array { return $this->trace; }
    final public function getPrevious(): ?Throwable { return $this->previous; }
    final public function getTraceAsString(): string {}
    public function __toString(): string {}
}

class ErrorException extends Exception {
    protected int $severity = E_ERROR;

    public function __construct(string $message = "", int $code = 0, int $severity = E_ERROR, ?string $filename = null, ?int $line = null, ?Throwable $previous = null) {
        parent::__construct($message, $code, $previous);
        $this->severity = $severity;
        if ($filename !== null) $this->file = $filename;
        // A file given without a line is at line 0.
        if ($line !== null) $this->line = $line;
        elseif ($filename !== null) $this->line = 0;
    }
    final public function getSeverity(): int { return $this->severity; }
}

class Error implements Throwable {
    protected $message = "";
    private string $string = "";
    protected $code = 0;
    protected string $file = "";
    protected int $line;
    private array $trace = [];
    private ?Throwable $previous = null;

    public function __construct(string $message = "", int $code = 0, ?Throwable $previous = null) {
        if ($message !== "") $this->message = $message;
        if ($code !== 0) $this->code = $code;
        if ($previous !== null) $this->previous = $previous;
    }
    public function __wakeup(): void {
        // A message or code of another type, as unserialize may put there.
        if (isset($this->message) && !is_string($this->message)) unset($this->message);
        if (isset($this->code) && !is_int($this->code) && !is_string($this->code)) unset($this->code);
    }
    final public function getMessage(): string { return $this->message; }
    final public function getCode() { return $this->code; }
    final public function getFile(): string { return $this->file; }
    final public function getLine(): int { return $this->line; }
    final public function getTrace(): array { return $this->trace; }
    final public function getPrevious(): ?Throwable { return $this->previous; }
    final public function getTraceAsString(): string {}
    public function __toString(): string {}
}

class CompileError extends Error {}
class ParseError extends CompileError {}
class TypeError extends Error {}
class ArgumentCountError extends TypeError {}

/** A generator that was yielded from is gone without a result. */
class ClosedGeneratorException extends Exception {}
class ValueError extends Error {}
class ArithmeticError extends Error {}
class DivisionByZeroError extends ArithmeticError {}
class UnhandledMatchError extends Error {}
class AssertionError extends Error {}
class FiberError extends Error {
    public function __construct()
    {
        throw new Error('The "FiberError" class is reserved for internal use and cannot be manually instantiated');
    }
}

/** @not-serializable */
final class Fiber {
    public function __construct(callable $callback) {}
    public function start(mixed ...$args): mixed {}
    public function resume(mixed $value = null): mixed {}
    public function throw(Throwable $exception): mixed {}
    public function isStarted(): bool {}
    public function isSuspended(): bool {}
    public function isRunning(): bool {}
    public function isTerminated(): bool {}
    public function getReturn(): mixed {}
    public static function getCurrent(): ?Fiber {}
    public static function suspend(mixed $value = null): mixed {}
}

class RuntimeException extends Exception {}
class LogicException extends Exception {}
class BadFunctionCallException extends LogicException {}
class BadMethodCallException extends BadFunctionCallException {}
class DomainException extends LogicException {}
class InvalidArgumentException extends LogicException {}
class LengthException extends LogicException {}
class OutOfRangeException extends LogicException {}
class OutOfBoundsException extends RuntimeException {}
class OverflowException extends RuntimeException {}
class RangeException extends RuntimeException {}
class UnderflowException extends RuntimeException {}
class UnexpectedValueException extends RuntimeException {}
class JsonException extends Exception {}

// What the iterators of built-in classes are. The closure gives the value of a
// step, or null past the last; it may move the step it is given, which is the
// key, when what it goes through has changed. A live one asks again each time
// it is read, the closure telling a step it has given from a new one.
final class InternalIterator implements Iterator {
    private int $at = 0;
    private bool $loaded = false;
    private mixed $value = null;

    public function __construct(private Closure $step, private bool $live = false) {}

    // PHP's iterator shows no properties.
    public function __debugInfo(): array {
        return [];
    }

    private function load(): void {
        if (!$this->loaded || $this->live) {
            $this->value = ($this->step)($this->at);
            $this->loaded = true;
        }
    }

    public function rewind(): void {
        $this->at = 0;
        $this->loaded = false;
        $this->load();
    }

    public function valid(): bool {
        $this->load();
        return $this->value !== null;
    }

    public function current(): mixed {
        $this->load();
        return is_object($this->value) ? clone $this->value : $this->value;
    }

    public function key(): mixed {
        $this->load();
        return $this->at;
    }

    public function next(): void {
        $this->load();
        $this->at++;
        $this->loaded = false;
        $this->load();
    }
}
