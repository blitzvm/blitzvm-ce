--TEST--
sockets: a TCP pair over loopback, select, options, messages and streams
--EXTENSIONS--
sockets
--FILE--
<?php
$server = socket_create_listen(0);
socket_getsockname($server, $address, $port);
$client = socket_create(AF_INET, SOCK_STREAM, SOL_TCP);
var_dump(socket_connect($client, '127.0.0.1', $port));
$peer = socket_accept($server);

var_dump(socket_write($client, "one\ntwo"));
$read = ['peer' => $peer];
$write = $except = null;
var_dump(socket_select($read, $write, $except, 5), array_keys($read));
var_dump(socket_read($peer, 100, PHP_NORMAL_READ), socket_read($peer, 100));

socket_set_nonblock($peer);
var_dump(socket_read($peer, 1), socket_last_error($peer) === SOCKET_EAGAIN);
var_dump(socket_set_option($peer, SOL_SOCKET, SO_RCVTIMEO, ['sec' => 2, 'usec' => 0]));
var_dump(socket_get_option($peer, SOL_SOCKET, SO_RCVTIMEO)['sec']);

socket_create_pair(AF_UNIX, SOCK_STREAM, 0, $pair);
var_dump(socket_sendmsg($pair[0], ['iov' => ['ab', 'cd']]));
$message = ['buffer_size' => 10, 'controllen' => socket_cmsg_space(SOL_SOCKET, SCM_RIGHTS, 1)];
socket_recvmsg($pair[1], $message);
var_dump($message['iov']);

$stream = socket_export_stream($client);
var_dump(fwrite($stream, 'x'), socket_read($peer, 1));
socket_close($client);
var_dump($stream);
try {
    socket_write($client, 'x');
} catch (Error $e) {
    echo $e->getMessage(), "\n";
}
var_dump(socket_connect($server, '127.0.0.1', 1));
var_dump(extension_loaded('sockets'), $client == $peer);
?>
--EXPECTF--
bool(true)
int(7)
int(1)
array(1) {
  [0]=>
  string(4) "peer"
}
string(4) "one
"
string(3) "two"
bool(false)
bool(true)
bool(true)
int(2)
int(4)
array(1) {
  [0]=>
  string(4) "abcd"
}
int(1)
string(1) "x"
resource(%d) of type (Unknown)
socket_write(): Argument #1 ($socket) has already been closed

Warning: socket_connect(): unable to connect [%d]: %s in %s on line %d
bool(false)
bool(true)
bool(false)
