<?php
// The classes of ext/soap; their methods are implemented in Rust.

namespace Soap {
    final class Url
    {
        public function __clone() { throw new Error('Trying to clone an uncloneable object of class Soap\\Url'); }
    }

    final class Sdl
    {
        public function __clone() { throw new Error('Trying to clone an uncloneable object of class Soap\\Sdl'); }
    }
}

namespace {
    class SoapParam
    {
        public string $param_name;
        public mixed $param_data;

        public function __construct(mixed $data, string $name) {}
    }

    class SoapHeader
    {
        public string $namespace;
        public string $name;
        public mixed $data = null;
        public bool $mustUnderstand;
        public string|int|null $actor;

        public function __construct(string $namespace, string $name, mixed $data = null, bool $mustUnderstand = false, string|int|null $actor = null) {}
    }

    class SoapFault extends Exception
    {
        public string $faultstring;
        public ?string $faultcode = null;
        public ?string $faultcodens = null;
        public ?string $faultactor = null;
        public mixed $detail = null;
        public ?string $_name = null;
        public mixed $headerfault = null;
        public string $lang = "";

        public function __construct(array|string|null $code, string $string, ?string $actor = null, mixed $details = null, ?string $name = null, mixed $headerFault = null, string $lang = "") {}

        public function __toString(): string {}
    }

    class SoapVar
    {
        public int $enc_type;
        public mixed $enc_value = null;
        public ?string $enc_stype = null;
        public ?string $enc_ns = null;
        public ?string $enc_name = null;
        public ?string $enc_namens = null;

        public function __construct(mixed $data, ?int $encoding, ?string $typeName = null, ?string $typeNamespace = null, ?string $nodeName = null, ?string $nodeNamespace = null) {}
    }

    class SoapServer
    {
        private ?SoapFault $__soap_fault = null;

        public function __construct(?string $wsdl, array $options = []) {}

        public function __clone() { throw new Error('Trying to clone an uncloneable object of class SoapServer'); }

        /** @tentative-return-type */
        public function fault(string $code, string $string, string $actor = "", mixed $details = null, string $name = "", string $lang = ""): void {}

        /** @tentative-return-type */
        public function addSoapHeader(SoapHeader $header): void {}

        /** @tentative-return-type */
        public function setPersistence(int $mode): void {}

        /** @tentative-return-type */
        public function setClass(string $class, mixed ...$args): void {}

        /** @tentative-return-type */
        public function setObject(object $object): void {}

        /** @tentative-return-type */
        public function getFunctions(): array {}

        /** @tentative-return-type */
        public function addFunction($functions): void {}

        /** @tentative-return-type */
        public function handle(?string $request = null): void {}

        public function __getLastResponse(): ?string {}
    }

    class SoapClient
    {
        private ?string $uri = null;
        private ?int $style = null;
        private ?int $use = null;
        private ?string $location = null;
        private bool $trace = false;
        private ?int $compression = null;
        private ?Soap\Sdl $sdl = null;
        /** @var resource|null */
        private $httpsocket = null;
        private ?Soap\Url $httpurl = null;

        private ?string $_login = null;
        private ?string $_password = null;
        private bool $_use_digest = false;
        private ?string $_digest = null;
        private ?string $_proxy_host = null;
        private ?int $_proxy_port = null;
        private ?string $_proxy_login = null;
        private ?string $_proxy_password = null;
        private bool $_exceptions = true;
        private ?string $_encoding = null;
        private ?array $_classmap = null;
        private ?int $_features = null;
        private int $_connection_timeout = 0;
        /** @var resource|null */
        private $_stream_context = null;
        private ?string $_user_agent = null;
        private bool $_keep_alive = true;
        private ?int $_ssl_method = null;
        private int $_soap_version;
        private ?int $_use_proxy = null;
        private array $_cookies = [];
        private ?array $__default_headers = null;
        private ?SoapFault $__soap_fault = null;
        private ?string $__last_request = null;
        private ?string $__last_response = null;
        private ?string $__last_request_headers = null;
        private ?string $__last_response_headers = null;
        private int $_keep_headers = 0;

        public function __construct(?string $wsdl, array $options = []) {}

        /** @tentative-return-type */
        public function __call(string $name, array $args): mixed {}

        /** @tentative-return-type */
        public function __soapCall(string $name, array $args, ?array $options = null, $inputHeaders = null, &$outputHeaders = null): mixed {}

        /** @tentative-return-type */
        public function __getFunctions(): ?array {}

        /** @tentative-return-type */
        public function __getTypes(): ?array {}

        /** @tentative-return-type */
        public function __getLastRequest(): ?string {}

        /** @tentative-return-type */
        public function __getLastResponse(): ?string {}

        /** @tentative-return-type */
        public function __getLastRequestHeaders(): ?string {}

        /** @tentative-return-type */
        public function __getLastResponseHeaders(): ?string {}

        /** @tentative-return-type */
        public function __doRequest(string $request, string $location, string $action, int $version, bool $oneWay = false, ?string $uriParserClass = null): ?string {}

        /** @tentative-return-type */
        public function __setCookie(string $name, ?string $value = null): void {}

        /** @tentative-return-type */
        public function __getCookies(): array {}

        /** @tentative-return-type */
        public function __setSoapHeaders($headers = null): bool {}

        /** @tentative-return-type */
        public function __setLocation(?string $location = null): ?string {}
    }
}
