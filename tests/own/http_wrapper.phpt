--TEST--
The http wrapper: redirect, chunked body, notifications, meta data, get_headers
--SKIPIF--
<?php if (!function_exists('pcntl_fork')) die('skip pcntl needed'); ?>
--FILE--
<?php
$server = stream_socket_server('tcp://127.0.0.1:0');
$uri = 'http://' . stream_socket_get_name($server, false) . '/dir/page';
$answers = [
    "HTTP/1.0 302 Found\r\nLocation: next\r\n\r\n",
    "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nTransfer-Encoding: chunked\r\nX-A: 1\r\nX-A: 2\r\n\r\n5\r\nhello\r\n0\r\n\r\n",
    "HTTP/1.0 200 OK\r\nContent-Length: 4\r\n\r\nbody",
    "HTTP/1.0 404 Not Found\r\n\r\ngone",
];
$pid = pcntl_fork();
if (!$pid) {
    foreach ($answers as $answer) {
        $client = stream_socket_accept($server);
        $request = fread($client, 4096);
        fwrite($client, $answer);
        fclose($client);
    }
    exit;
}
$notify = function (...$a) {
    echo implode(' ', [$a[0], $a[1], preg_replace('/\s+/', ' ', (string) $a[2]), $a[3], $a[4] > 0 ? 'some' : 0, $a[5]]), "\n";
};
$context = stream_context_create([], ['notification' => $notify]);
$stream = fopen($uri, 'r', false, $context);
$meta = stream_get_meta_data($stream);
echo $meta['wrapper_type'], ' ', $meta['stream_type'], ' ', $meta['mode'], ' ', var_export($meta['seekable'], true), "\n";
var_dump(count($meta['wrapper_data']), stream_get_contents($stream));
$context = stream_context_create([], ['notification' => $notify]);
var_dump(file_get_contents($uri, false, $context));
var_dump(get_headers($uri, true));
pcntl_waitpid($pid, $status);
?>
--EXPECT--
2 0  0 0 0
6 0 next 0 0 0
2 0  0 0 0
4 0 text/plain 0 0 0
7 0  0 0 0
7 0  0 some 0
7 0  0 0 0
7 0  0 some 0
http tcp_socket/ssl r false
int(6)
string(5) "hello"
2 0  0 0 0
5 0 Content-Length: 4 0 0 4
7 0  0 0 4
7 0  0 some 4
8 0  0 some 4
string(4) "body"
array(1) {
  [0]=>
  string(22) "HTTP/1.0 404 Not Found"
}
