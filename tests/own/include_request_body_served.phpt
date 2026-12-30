--TEST--
A request body sent to the server is read by php://input and not included
--SKIPIF--
<?php if (!function_exists('proc_open')) die('skip proc_open needed'); ?>
--FILE--
<?php
$dir = __DIR__ . '/include_request_body_served.dir';
@mkdir($dir);
file_put_contents("$dir/index.php", '<?php echo strlen(file_get_contents("php://input")), " "; var_dump(@include "php://input"); include $_GET["p"];');
$probe = stream_socket_server('tcp://127.0.0.1:0');
$address = stream_socket_get_name($probe, false);
fclose($probe);
$command = [PHP_BINARY, '-n', '-d', 'display_errors=1', '-S', $address, '-t', $dir];
$server = proc_open($command, [1 => ['file', '/dev/null', 'w'], 2 => ['file', '/dev/null', 'w']], $pipes);
for ($i = 0; $i < 200 && !($up = @fsockopen($address)); $i++) usleep(20000);
fclose($up);
foreach (['php://input', 'php://filter/resource=php://input'] as $path) {
    $body = '<?php echo "the body ran";';
    $context = stream_context_create(['http' => ['method' => 'POST', 'header' => 'Content-Type: text/plain', 'content' => $body]]);
    $answer = file_get_contents("http://$address/?p=" . urlencode($path), false, $context);
    var_dump(str_starts_with($answer, strlen($body) . ' bool(false)'), str_contains($answer, 'the body ran'));
}
proc_terminate($server);
proc_close($server);
?>
--CLEAN--
<?php
$dir = __DIR__ . '/include_request_body_served.dir';
@unlink("$dir/index.php");
@rmdir($dir);
?>
--EXPECT--
bool(true)
bool(false)
bool(true)
bool(false)
