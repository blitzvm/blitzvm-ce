<?php
// The objects of the openssl extension. Their contents live in Rust.
// Methods with an empty body are written in Rust.

namespace Openssl {
    class OpensslException extends \Exception {}

    final class Psk {
        public const int MAX_PSK_LEN = 256;
        public const int MAX_IDENTITY_LEN = 128;

        public readonly string $psk;
        public readonly ?string $identity;

        public function __construct(string $psk, ?string $identity = null) {
            if ($psk === '') {
                throw new \ValueError('Openssl\\Psk::__construct(): Argument #1 ($psk) must not be empty');
            }
            if (\strlen($psk) > self::MAX_PSK_LEN) {
                throw new \ValueError('Openssl\\Psk::__construct(): Argument #1 ($psk) must not exceed 256 bytes');
            }
            if ($identity !== null && \strlen($identity) > self::MAX_IDENTITY_LEN) {
                throw new \ValueError('Openssl\\Psk::__construct(): Argument #2 ($identity) must not exceed 128 bytes');
            }
            $this->psk = $psk;
            $this->identity = $identity;
        }
    }

    final class Session {
        public readonly string $id;

        public function __construct() { throw new \Error('Cannot directly construct Openssl\\Session, use Openssl\\Session::import() or TLS session callbacks'); }
        public function __clone() { throw new \Error('Trying to clone an uncloneable object of class Openssl\\Session'); }
        public function export(int $format = \OPENSSL_ENCODING_PEM): string {}
        public static function import(string $data, int $format = \OPENSSL_ENCODING_PEM): Session {}
        public function isResumable(): bool {}
        public function getTimeout(): int {}
        public function getCreatedAt(): int {}
        public function getProtocol(): ?string {}
        public function getCipher(): ?string {}
        public function hasTicket(): bool {}
        public function getTicketLifetimeHint(): ?int {}
        public function __serialize(): array {}
        public function __unserialize(array $data): void {}
    }
}

namespace {

final class OpenSSLCertificate {
    public function __construct() { throw new Error('Cannot directly construct OpenSSLCertificate, use openssl_x509_read() instead'); }
    public function __clone() { throw new Error('Trying to clone an uncloneable object of class OpenSSLCertificate'); }
    public function __serialize(): array { throw new Exception("Serialization of 'OpenSSLCertificate' is not allowed"); }
    public function __unserialize(array $data): void { throw new Exception("Unserialization of 'OpenSSLCertificate' is not allowed"); }
}

final class OpenSSLCertificateSigningRequest {
    public function __construct() { throw new Error('Cannot directly construct OpenSSLCertificateSigningRequest, use openssl_csr_new() instead'); }
    public function __clone() { throw new Error('Trying to clone an uncloneable object of class OpenSSLCertificateSigningRequest'); }
    public function __serialize(): array { throw new Exception("Serialization of 'OpenSSLCertificateSigningRequest' is not allowed"); }
    public function __unserialize(array $data): void { throw new Exception("Unserialization of 'OpenSSLCertificateSigningRequest' is not allowed"); }
}

final class OpenSSLAsymmetricKey {
    public function __construct() { throw new Error('Cannot directly construct OpenSSLAsymmetricKey, use openssl_pkey_new() instead'); }
    public function __clone() { throw new Error('Trying to clone an uncloneable object of class OpenSSLAsymmetricKey'); }
    public function __serialize(): array { throw new Exception("Serialization of 'OpenSSLAsymmetricKey' is not allowed"); }
    public function __unserialize(array $data): void { throw new Exception("Unserialization of 'OpenSSLAsymmetricKey' is not allowed"); }
}
}
