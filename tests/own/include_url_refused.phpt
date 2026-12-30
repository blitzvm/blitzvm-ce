--TEST--
With allow_url_include off, include and require refuse a URL, also one a php://filter reads
--INI--
allow_url_include=0
allow_url_fopen=1
--FILE--
<?php
class W {
    public $context;
    private $data = '<?php echo "ran\n";';
    function stream_open($path, $mode, $options, &$opened) { return true; }
    function stream_read($n) { $r = substr($this->data, 0, $n); $this->data = substr($this->data, $n); return $r; }
    function stream_eof() { return $this->data === ''; }
    function stream_stat() { return []; }
    function stream_set_option($o, $a, $b) { return false; }
}
stream_wrapper_register('remote', 'W', STREAM_IS_URL);
set_error_handler(function ($level, $message) { echo $message, "\n"; return true; });
foreach ([
    'data:,<?php echo "ran\n";',
    'php://filter/resource=data:,<?php echo "ran\n";',
    'php://filter/string.rot13/resource=data:,<?cuc rpub 1;',
    'http://127.0.0.1:1/x.php',
    'php://filter/resource=http://127.0.0.1:1/x.php',
    'remote://x',
    'php://filter/resource=remote://x',
] as $path) {
    var_dump(include $path);
}
restore_error_handler();
require 'php://filter/resource=data:,<?php echo "ran\n";';
echo "not reached\n";
?>
--EXPECTF--
include(): data:// wrapper is disabled in the server configuration by allow_url_include=0
include(): Failed to open stream: no suitable wrapper could be found
include(): Failed opening 'data:,<?php echo "ran\n";' for inclusion (include_path='%s')
bool(false)
include(): Failed to open stream: operation failed
include(): Failed opening 'php://filter/resource=data:,<?php echo "ran\n";' for inclusion (include_path='%s')
bool(false)
include(): Failed to open stream: operation failed
include(): Failed opening 'php://filter/string.rot13/resource=data:,<?cuc rpub 1;' for inclusion (include_path='%s')
bool(false)
include(): http:// wrapper is disabled in the server configuration by allow_url_include=0
include(): Failed to open stream: no suitable wrapper could be found
include(): Failed opening 'http://127.0.0.1:1/x.php' for inclusion (include_path='%s')
bool(false)
include(): Failed to open stream: operation failed
include(): Failed opening 'php://filter/resource=http://127.0.0.1:1/x.php' for inclusion (include_path='%s')
bool(false)
include(): remote:// wrapper is disabled in the server configuration by allow_url_include=0
include(): Failed to open stream: no suitable wrapper could be found
include(): Failed opening 'remote://x' for inclusion (include_path='%s')
bool(false)
include(): Failed to open stream: operation failed
include(): Failed opening 'php://filter/resource=remote://x' for inclusion (include_path='%s')
bool(false)

Warning: require(): Failed to open stream: operation failed in %s on line %d

Fatal error: Uncaught Error: Failed opening required 'php://filter/resource=data:,<?php echo "ran\n";' (include_path='%s') in %s:%d
Stack trace:
#0 {main}
  thrown in %s on line %d
