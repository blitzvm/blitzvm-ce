<?php
// The classes of the snmp extension. The methods of SNMP are written in Rust;
// its properties are declared ones, checked here as they are written.

namespace {

class SNMPException extends RuntimeException {}

class SNMP
{
    public const int VERSION_1 = 0;
    public const int VERSION_2c = 1;
    public const int VERSION_2C = 1;
    public const int VERSION_3 = 3;

    public const int ERRNO_NOERROR = 0;
    public const int ERRNO_ANY = 126;
    public const int ERRNO_GENERIC = 2;
    public const int ERRNO_TIMEOUT = 4;
    public const int ERRNO_ERROR_IN_REPLY = 8;
    public const int ERRNO_OID_NOT_INCREASING = 16;
    public const int ERRNO_OID_PARSING_ERROR = 32;
    public const int ERRNO_MULTIPLE_SET_QUERIES = 64;

    public array $info = [] {
        // Reading the property's own value in a hook gives it a value to hold.
        get => $this->info;
        set { throw new Error('Cannot write read-only property ' . get_class($this) . '::$info'); }
    }
    // The value is stored first, so that the type is what complains of a wrong
    // one and the range is that of the value converted.
    public ?int $max_oids = null {
        set(mixed $value) {
            $previous = $this->max_oids;
            $this->max_oids = $value;
            if ($this->max_oids !== null && $this->max_oids <= 0) {
                $this->max_oids = $previous;
                throw new ValueError('SNMP::$max_oids must be greater than 0 or null');
            }
        }
    }
    public bool $oid_increasing_check = false;
    public bool $quick_print = false;
    public bool $enum_print = false;
    public bool $numeric_index = false;
    public bool $numeric_timeticks = false;
    public bool $extended_index = false;
    public bool $dont_print_units = false;
    public bool $escape_quotes = false;
    public bool $print_hex_text = false;
    public int $valueretrieval = 0 {
        set(mixed $value) {
            $previous = $this->valueretrieval;
            $this->valueretrieval = $value;
            if ($this->valueretrieval < 0 || $this->valueretrieval > 3) {
                $this->valueretrieval = $previous;
                throw new ValueError('SNMP retrieval method must be a bitmask of SNMP_VALUE_LIBRARY, SNMP_VALUE_PLAIN, and SNMP_VALUE_OBJECT');
            }
        }
    }
    public int $oid_output_format = 0 {
        set(mixed $value) {
            $previous = $this->oid_output_format;
            $this->oid_output_format = $value;
            if ($this->oid_output_format < 1 || $this->oid_output_format > 6) {
                $this->oid_output_format = $previous;
                throw new ValueError('SNMP output print format must be a SNMP_OID_OUTPUT_* constant');
            }
        }
    }
    public int $exceptions_enabled = 0;

    public function __construct(int $version, string $hostname, #[\SensitiveParameter] string $community, int $timeout = -1, int $retries = -1) {}
    public function close(): bool {}
    public function setSecurity(
        string $securityLevel, string $authProtocol = "", #[\SensitiveParameter] string $authPassphrase = "",
        string $privacyProtocol = "", #[\SensitiveParameter] string $privacyPassphrase = "",
        string $contextName = "", string $contextEngineId = ""): bool {}
    public function setOidOutputFormat(Snmp\OidOutput $format): bool {}
    public function setStringOutputFormat(Snmp\StringOutput $format): bool {}
    public function get(array|string $objectId, bool $preserveKeys = false): mixed {}
    public function getnext(array|string $objectId): mixed {}
    public function walk(array|string $objectId, bool $suffixAsKey = false, int $maxRepetitions = -1, int $nonRepeaters = -1): array|false {}
    public function set(array|string $objectId, array|string $type, array|string $value): bool {}
    public function getErrno(): int {}
    public function getError(): string {}

    public function __clone() { throw new Error('Trying to clone an uncloneable object of class ' . get_class($this)); }
    public function __serialize(): array { throw new Exception("Serialization of '" . get_class($this) . "' is not allowed"); }
    public function __unserialize(array $data): void { throw new Exception("Unserialization of '" . get_class($this) . "' is not allowed"); }
}

}

namespace Snmp {

enum Mib
{
    case AllowUnderscores;
    case CommentTerm;
    case Replace;
}

enum OidOutput
{
    case Suffix;
    case Module;
    case Full;
    case Numeric;
    case Ucd;
    case None;
}

enum Output
{
    case NumericIndex;
    case EnumPrint;
    case EscapeQuotes;
    case QuickPrint;
    case NumericTimeticks;
    case HexText;
    case DontPrintUnits;
    case ExtendedIndex;
}

enum StringOutput
{
    case Guess;
    case Ascii;
    case Hex;
}

}
