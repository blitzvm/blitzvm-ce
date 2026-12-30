<?php
// Io\Poll and StreamPollHandle (ext/standard/io_poll.c). The waiting itself is
// done in `poll.rs`.

namespace Io {
    class IoException extends \Exception {}
}

namespace Io\Poll {
    enum Backend {
        case Auto;
        case Poll;
        case Epoll;
        case Kqueue;
        case EventPorts;
        case WSAPoll;

        /** @return list<Backend> */
        public static function getAvailableBackends(): array {
            return [self::Poll, self::Epoll];
        }

        public function isAvailable(): bool {
            return $this === self::Auto || $this === self::Poll || $this === self::Epoll;
        }

        public function supportsEdgeTriggering(): bool {
            return $this === self::Auto || $this === self::Epoll;
        }
    }

    // A case stands for the bit of its position.
    enum Event {
        case Read;
        case Write;
        case Error;
        case HangUp;
        case ReadHangUp;
        case OneShot;
        case EdgeTriggered;
    }

    interface Handle {}

    final class Watcher {
        private $handle;
        private $watched = 0;
        private $triggered = 0;
        private $data = null;
        // Set by the stream's closing, which took the watcher out.
        private $removed = false;
        private $context = null;

        private final function __construct() {}

        // The C objects have no properties to show.
        public function __debugInfo(): array { return []; }

        public static function __new(): self { return new self(); }

        public function getHandle(): Handle { return $this->handle; }

        /** @return list<Event> */
        public function getWatchedEvents(): array { return self::__events($this->watched); }

        /** @return list<Event> */
        public function getTriggeredEvents(): array { return self::__events($this->triggered); }

        public function getData(): mixed { return $this->data; }

        public function hasTriggered(Event $event): bool {
            return ($this->triggered & self::__bits([$event])) !== 0;
        }

        public function isActive(): bool {
            return !$this->removed && $this->context?->get() !== null && \__poll_open($this);
        }

        public function modify(array $events, mixed $data = null): void {
            $bits = self::__bits($events);
            if (!$bits) {
                throw new \TypeError('Io\\Poll\\Watcher::modify(): Argument #1 ($events) must be array of Event enums');
            }
            $this->__modifyEvents($bits);
            if (\func_num_args() > 1) {
                $this->data = $data;
            }
        }

        public function modifyEvents(array $events): void {
            $bits = self::__bits($events);
            if (!$bits) {
                throw new \TypeError('Io\\Poll\\Watcher::modifyEvents(): Argument #1 ($events) must be array of Event enums');
            }
            $this->__modifyEvents($bits);
        }

        public function modifyData(mixed $data): void {
            if (!$this->isActive()) {
                throw new InactiveWatcherException('Cannot modify inactive watcher');
            }
            $this->data = $data;
        }

        public function remove(): void {
            if (!$this->isActive()) {
                // Closing the stream removed it already.
                if (!$this->removed && !\is_resource($this->handle->getStream())) {
                    return;
                }
                throw new InactiveWatcherException('Cannot remove inactive watcher');
            }
            $this->context->get()->__forget($this);
        }

        public function __modifyEvents(int $bits): void {
            if (!$this->isActive()) {
                throw new InactiveWatcherException('Cannot modify inactive watcher');
            }
            if ($error = \__poll_modify($this, $bits)) {
                throw new FailedWatcherModificationException('Failed to modify watcher in polling system', $error);
            }
            $this->watched = $bits;
        }

        public function __start(\StreamPollHandle $handle, int $watched, mixed $data, Context $context): void {
            $this->handle = $handle;
            $this->watched = $watched;
            $this->data = $data;
            $this->context = \WeakReference::create($context);
        }

        public function __report(int $events): void {
            $this->triggered = $events;
        }

        public function __removed(): void {
            $this->removed = true;
        }

        /** Level-triggered reading, which buffered data satisfies. */
        public function __readsBuffered(): bool {
            return ($this->watched & (1 | 64)) === 1;
        }

        public function __oneShot(): bool {
            return ($this->watched & 32) !== 0;
        }

        public static function __bits(array $events): int {
            $bits = 0;
            foreach ($events as $event) {
                if (!$event instanceof Event) {
                    return 0;
                }
                $bits |= 1 << \array_search($event, Event::cases(), true);
            }
            return $bits;
        }

        private static function __events(int $bits): array {
            $events = [];
            foreach (Event::cases() as $position => $event) {
                if ($bits & (1 << $position)) {
                    $events[] = $event;
                }
            }
            return $events;
        }
    }

    final class Context {
        private $backend = null;
        /** By object id. */
        private $watchers = [];
        /** Ids of one-shots that fired from their buffer or the backend. */
        private $disarmed = [];

        public function __debugInfo(): array { return []; }

        public function __construct(Backend $backend = Backend::Auto) {
            if ($this->backend !== null) {
                throw new \Error('Io\\Poll\\Context object is already constructed');
            }
            if (!$backend->isAvailable()) {
                throw new BackendUnavailableException("Backend {$backend->name} not available");
            }
            $this->backend = $backend === Backend::Auto ? Backend::Epoll : $backend;
            if ($error = \__poll_context($this, $this->backend === Backend::Epoll)) {
                throw new FailedContextInitializationException('Failed to initialize polling context', $error);
            }
        }

        public function add(Handle $handle, array $events, mixed $data = null): Watcher {
            $bits = Watcher::__bits($events);
            if (!$bits) {
                throw new \TypeError('Io\\Poll\\Context::add(): Argument #2 ($events) must be array of Event enums');
            }
            $stream = $handle->getStream();
            if (!\is_resource($stream)) {
                throw new InvalidHandleException('Invalid handle for polling');
            }
            $this->__prune();
            foreach ($this->watchers as $watcher) {
                if ($watcher->getHandle()->getStream() === $stream) {
                    throw new HandleAlreadyWatchedException('Handle already added');
                }
            }
            $watcher = Watcher::__new();
            $error = \__poll_add($this, $watcher, $stream, $bits);
            if ($error < 0) {
                throw new InvalidHandleException('Invalid handle for polling');
            }
            if ($error === 4) {
                throw new HandleAlreadyWatchedException('Handle already added');
            }
            if ($error) {
                throw new FailedHandleAddException('Failed to add handle', $error);
            }
            $watcher->__start($handle, $bits, $data, $this);
            return $this->watchers[\spl_object_id($watcher)] = $watcher;
        }

        /** @return list<Watcher> */
        public function wait(?\Time\Duration $timeout = null, ?int $maxEvents = null): array {
            if ($timeout?->negative) {
                throw new \ValueError('Io\\Poll\\Context::wait(): Argument #1 ($timeout) must not be negative');
            }
            if ($maxEvents !== null && $maxEvents <= 0) {
                throw new \ValueError('Io\\Poll\\Context::wait(): Argument #2 ($maxEvents) must be greater than 0');
            }
            if ($maxEvents > 2147483647) {
                throw new \ValueError('Io\\Poll\\Context::wait(): Argument #2 ($maxEvents) must be less than or equal to 2147483647');
            }
            $this->__prune();
            $max = $maxEvents ?? (\count($this->watchers) ?: 64);

            // Buffered data goes first, then a look at the backend without waiting.
            $buffered = [];
            foreach ($this->watchers as $id => $watcher) {
                if (\count($buffered) < $max && !isset($this->disarmed[$id]) && $watcher->__readsBuffered()
                        && \__poll_buffered($watcher->getHandle()->getStream())) {
                    $buffered[$id] = 1;
                }
            }
            $found = [];
            if (\count($buffered) < $max) {
                $seconds = $buffered ? 0 : $timeout?->seconds;
                $nanoseconds = $buffered ? 0 : ($timeout?->nanoseconds ?? 0);
                $found = \__poll_wait($this, $seconds, $nanoseconds, $max - \count($buffered));
                if (\is_int($found)) {
                    if (!$buffered || $found !== 7) {
                        throw new FailedPollWaitException('Poll wait failed', $found);
                    }
                    $found = [];
                }
            }

            $events = $buffered;
            foreach ($found as $id => $bits) {
                if (!isset($this->watchers[$id])) {
                    continue;
                }
                if ($this->watchers[$id]->__oneShot()) {
                    $this->disarmed[$id] = true;
                }
                $events[$id] = ($events[$id] ?? 0) | $bits;
            }
            foreach ($buffered as $id => $_) {
                // A one-shot reported from the buffer alone is still armed below.
                if ($this->watchers[$id]->__oneShot() && !isset($this->disarmed[$id])) {
                    $this->disarmed[$id] = true;
                    \__poll_modify($this->watchers[$id], 32);
                }
            }

            $result = [];
            foreach ($events as $id => $bits) {
                $this->watchers[$id]->__report($bits);
                $result[] = $this->watchers[$id];
            }
            return $result;
        }

        public function getBackend(): Backend { return $this->backend; }

        public function __forget(Watcher $watcher): void {
            \__poll_remove($watcher);
            $watcher->__removed();
            $id = \spl_object_id($watcher);
            unset($this->watchers[$id], $this->disarmed[$id]);
        }

        public function __rearm(int $id): void {
            unset($this->disarmed[$id]);
        }

        // Lets go of the watchers whose streams were closed.
        private function __prune(): void {
            foreach ($this->watchers as $id => $watcher) {
                if (!\__poll_open($watcher)) {
                    unset($this->watchers[$id], $this->disarmed[$id]);
                }
            }
        }
    }

    class PollException extends \Io\IoException {}

    abstract class FailedPollOperationException extends PollException {
        public const int ERROR_NONE = 0;
        public const int ERROR_SYSTEM = 1;
        public const int ERROR_NOMEM = 2;
        public const int ERROR_INVALID = 3;
        public const int ERROR_EXISTS = 4;
        public const int ERROR_NOTFOUND = 5;
        public const int ERROR_TIMEOUT = 6;
        public const int ERROR_INTERRUPTED = 7;
        public const int ERROR_PERMISSION = 8;
        public const int ERROR_TOOBIG = 9;
        public const int ERROR_AGAIN = 10;
        public const int ERROR_NOSUPPORT = 11;
    }

    class FailedContextInitializationException extends FailedPollOperationException {}

    class FailedHandleAddException extends FailedPollOperationException {}

    class FailedWatcherModificationException extends FailedPollOperationException {}

    class FailedPollWaitException extends FailedPollOperationException {}

    class BackendUnavailableException extends PollException {}

    class InactiveWatcherException extends PollException {}

    class HandleAlreadyWatchedException extends PollException {}

    class InvalidHandleException extends PollException {}
}

namespace {
    final class StreamPollHandle implements Io\Poll\Handle {
        private $stream = null;

        public function __debugInfo(): array { return []; }

        /** @param resource $stream */
        public function __construct($stream) {
            if (!is_resource($stream)) {
                if (gettype($stream) === 'resource (closed)') {
                    throw new TypeError('StreamPollHandle::__construct(): Argument #1 ($stream) must be an open stream resource');
                }
                throw new TypeError('StreamPollHandle::__construct(): Argument #1 ($stream) must be of type resource, ' . get_debug_type($stream) . ' given');
            }
            if ($this->stream !== null) {
                throw new Error('StreamPollHandle object is already constructed');
            }
            $this->stream = $stream;
        }

        /** @return resource */
        public function getStream() { return $this->stream; }

        public function isValid(): bool { return $this->stream !== null && __poll_usable($this->stream); }
    }
}
