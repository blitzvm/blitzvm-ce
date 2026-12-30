--TEST--
A class registered as a stream wrapper serves files, stat, include and directories
--FILE--
<?php
class Memory {
    public static $files = [];
    public $context;
    private $path;
    private $at = 0;
    function stream_open($path, $mode) {
        $this->path = $path;
        if ($mode[0] == 'w') self::$files[$path] = '';
        return isset(self::$files[$path]);
    }
    function stream_read($length) {
        $data = substr(self::$files[$this->path], $this->at, $length);
        $this->at += strlen($data);
        return $data;
    }
    function stream_write($data) {
        self::$files[$this->path] .= $data;
        return strlen($data);
    }
    function stream_eof() { return $this->at >= strlen(self::$files[$this->path]); }
    function stream_stat() { return ['size' => strlen(self::$files[$this->path])]; }
    function stream_flush() { return true; }
    function stream_set_option() { return false; }
    function url_stat($path) {
        return isset(self::$files[$path]) ? ['mode' => 0100644, 'size' => strlen(self::$files[$path])] : false;
    }
    function unlink($path) { unset(self::$files[$path]); return true; }
    function dir_opendir() { $this->at = 0; return true; }
    function dir_readdir() { return array_keys(self::$files)[$this->at++] ?? false; }
    function dir_closedir() {}
}
var_dump(stream_wrapper_register('mem', Memory::class));
var_dump(file_put_contents('mem://a.php', "<?php return __FILE__;\n"));
var_dump(file('mem://a.php'));
var_dump(include 'mem://a.php');
var_dump(is_file('mem://a.php'), filesize('mem://a.php'), scandir('mem://'));
var_dump(unlink('mem://a.php'), file_exists('mem://a.php'));
var_dump(fopen('mem://a.php', 'r'));
--EXPECTF--
bool(true)
int(23)
array(1) {
  [0]=>
  string(23) "<?php return __FILE__;
"
}
string(11) "mem://a.php"
bool(true)
int(23)
array(1) {
  [0]=>
  string(11) "mem://a.php"
}
bool(true)
bool(false)

Warning: fopen(): Failed to open stream: "Memory::stream_open" call failed in %s on line %d
bool(false)
