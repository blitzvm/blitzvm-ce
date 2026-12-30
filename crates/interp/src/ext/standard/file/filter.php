<?php
// Follows `ext/standard/user_filters.c`
// of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
// THIRD_PARTY_NOTICES.md.
class php_user_filter {
    public string $filtername = "";
    public mixed $params = "";
    /** @var resource|null */
    public $stream = null;

    public function filter($in, $out, &$consumed, bool $closing): int { return PSFS_ERR_FATAL; }
    public function seek(int $offset, int $whence, int $chain): bool { return true; }
    public function onCreate(): bool { return true; }
    public function onClose(): void {}
}

final class StreamBucket {
    /** @var resource */
    public $bucket;
    public string $data;
    public int $datalen;
    public int $dataLength;
}
