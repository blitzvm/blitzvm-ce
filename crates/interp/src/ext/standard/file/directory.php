<?php
// Follows `ext/standard/dir.c`
// of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
// THIRD_PARTY_NOTICES.md.
final class Directory {
    public readonly string $path;
    public readonly mixed $handle;

    public function close(): void {
        // `php_dir_get_directory_stream_from_this`
        $type = isset($this->handle) ? gettype($this->handle) : null;
        if ($type === 'resource (closed)') {
            throw new TypeError('Directory::close(): cannot use Directory resource after it has been closed');
        }
        if ($type !== 'resource' || !str_ends_with(stream_get_meta_data($this->handle)['stream_type'] ?? '', 'dir')) {
            throw new Error('Internal directory stream has been altered');
        }
        closedir($this->handle);
    }

    public function rewind(): void {
        // `php_dir_get_directory_stream_from_this`
        $type = isset($this->handle) ? gettype($this->handle) : null;
        if ($type === 'resource (closed)') {
            throw new TypeError('Directory::rewind(): cannot use Directory resource after it has been closed');
        }
        if ($type !== 'resource' || !str_ends_with(stream_get_meta_data($this->handle)['stream_type'] ?? '', 'dir')) {
            throw new Error('Internal directory stream has been altered');
        }
        rewinddir($this->handle);
    }

    public function read(): string|false {
        // `php_dir_get_directory_stream_from_this`
        $type = isset($this->handle) ? gettype($this->handle) : null;
        if ($type === 'resource (closed)') {
            throw new TypeError('Directory::read(): cannot use Directory resource after it has been closed');
        }
        if ($type !== 'resource' || !str_ends_with(stream_get_meta_data($this->handle)['stream_type'] ?? '', 'dir')) {
            throw new Error('Internal directory stream has been altered');
        }
        return readdir($this->handle);
    }
}
