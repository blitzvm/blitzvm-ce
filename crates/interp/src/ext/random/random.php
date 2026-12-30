<?php
// The classes of ext/random. Methods with an empty body are written in Rust.

namespace Random {
    interface Engine {
        public function generate(): string;
    }

    interface CryptoSafeEngine extends Engine {}

    enum IntervalBoundary {
        case ClosedOpen;
        case ClosedClosed;
        case OpenClosed;
        case OpenOpen;
    }

    class RandomError extends \Error {}

    class BrokenRandomEngineError extends RandomError {}

    class RandomException extends \Exception {}

    final class Randomizer {
        public readonly Engine $engine;

        public function __construct(?Engine $engine = null) {
            $this->engine = $engine ?? new Engine\Secure();
        }

        public function nextInt(): int {}
        public function nextFloat(): float {}
        public function getFloat(float $min, float $max, IntervalBoundary $boundary = IntervalBoundary::ClosedOpen): float {}
        public function getInt(int $min, int $max): int {}
        public function getBytes(int $length): string {}
        public function getBytesFromString(string $string, int $length): string {}
        public function shuffleArray(array $array): array {}
        public function shuffleBytes(string $bytes): string {}
        public function pickArrayKeys(array $array, int $num): array {}

        public function __serialize(): array {
            return [\get_object_vars($this)];
        }

        public function __unserialize(array $data): void {
            $invalid = 'Invalid serialization data for Random\Randomizer object';
            if (\count($data) !== 1 || !\is_array($data[0] ?? null) || !(($data[0]['engine'] ?? null) instanceof Engine)) {
                throw new \Exception($invalid);
            }
            try {
                foreach ($data[0] as $name => $value) {
                    $this->$name = $value;
                }
            } catch (\Error) {
                throw new \Exception($invalid);
            }
        }
    }
}

namespace Random\Engine {
    final class Mt19937 implements \Random\Engine {
        public function __construct(int|null $seed = null, int $mode = \MT_RAND_MT19937) {}
        public function generate(): string {}
        public function __serialize(): array {}
        public function __unserialize(array $data): void {}
        public function __debugInfo(): array {}
    }

    final class PcgOneseq128XslRr64 implements \Random\Engine {
        public function __construct(string|int|null $seed = null) {}
        public function generate(): string {}
        public function jump(int $advance): void {}
        public function __serialize(): array {}
        public function __unserialize(array $data): void {}
        public function __debugInfo(): array {}
    }

    final class Xoshiro256StarStar implements \Random\Engine {
        public function __construct(string|int|null $seed = null) {}
        public function generate(): string {}
        public function jump(): void {}
        public function jumpLong(): void {}
        public function __serialize(): array {}
        public function __unserialize(array $data): void {}
        public function __debugInfo(): array {}
    }

    final class Secure implements \Random\CryptoSafeEngine {
        public function generate(): string {}
    }
}
