<?php
// The classes of the curl extension. What the handles hold lives in Rust;
// methods with an empty body are implemented there.

final class CurlHandle {
    public function __construct() { throw new Error('Cannot directly construct CurlHandle, use curl_init() instead'); }
    public function __clone() {}
    public function __serialize(): array { throw new Exception("Serialization of 'CurlHandle' is not allowed"); }
    public function __unserialize(array $data): void { throw new Exception("Unserialization of 'CurlHandle' is not allowed"); }
}

final class CurlMultiHandle {
    public function __construct() { throw new Error('Cannot directly construct CurlMultiHandle, use curl_multi_init() instead'); }
    public function __clone() { throw new Error('Trying to clone an uncloneable object of class CurlMultiHandle'); }
    public function __serialize(): array { throw new Exception("Serialization of 'CurlMultiHandle' is not allowed"); }
    public function __unserialize(array $data): void { throw new Exception("Unserialization of 'CurlMultiHandle' is not allowed"); }
}

final class CurlShareHandle {
    public function __construct() { throw new Error('Cannot directly construct CurlShareHandle, use curl_share_init() instead'); }
    public function __clone() { throw new Error('Trying to clone an uncloneable object of class CurlShareHandle'); }
    public function __serialize(): array { throw new Exception("Serialization of 'CurlShareHandle' is not allowed"); }
    public function __unserialize(array $data): void { throw new Exception("Unserialization of 'CurlShareHandle' is not allowed"); }
}

final class CurlSharePersistentHandle {
    public readonly array $options;

    public function __construct() { throw new Error('Cannot directly construct CurlSharePersistentHandle, use curl_share_init_persistent() instead'); }
    public function __clone() { throw new Error('Trying to clone an uncloneable object of class CurlSharePersistentHandle'); }
    public function __serialize(): array { throw new Exception("Serialization of 'CurlSharePersistentHandle' is not allowed"); }
    public function __unserialize(array $data): void { throw new Exception("Unserialization of 'CurlSharePersistentHandle' is not allowed"); }
}

class CURLFile {
    public string $name = "";
    public string $mime = "";
    public string $postname = "";

    public function __construct(string $filename, ?string $mime_type = null, ?string $posted_filename = null)
    {
        if (str_contains($filename, "\0")) {
            throw new ValueError('CURLFile::__construct(): Argument #1 ($filename) must not contain any null bytes');
        }
        $this->name = $filename;
        if ($mime_type !== null) {
            $this->mime = $mime_type;
        }
        if ($posted_filename !== null) {
            $this->postname = $posted_filename;
        }
    }

    public function getFilename(): string { return $this->name; }
    public function getMimeType(): string { return $this->mime; }
    public function getPostFilename(): string { return $this->postname; }
    public function setMimeType(string $mime_type): void { $this->mime = $mime_type; }
    public function setPostFilename(string $posted_filename): void { $this->postname = $posted_filename; }
}

class CURLStringFile {
    public string $data;
    public string $postname;
    public string $mime;

    public function __construct(string $data, string $postname, string $mime = "application/octet-stream")
    {
        $this->data = $data;
        $this->postname = $postname;
        $this->mime = $mime;
    }
}

function curl_file_create(string $filename, ?string $mime_type = null, ?string $posted_filename = null): CURLFile
{
    return new CURLFile($filename, $mime_type, $posted_filename);
}
