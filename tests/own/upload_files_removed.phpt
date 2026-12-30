--TEST--
The temporary files of uploads are removed however the request ends
--SKIPIF--
<?php if (!getenv('TEST_PHP_CGI_EXECUTABLE')) die('skip php-cgi not available'); ?>
--FILE--
<?php
$dir = __DIR__ . '/upload_files_removed';
@mkdir("$dir/up", 0700, true);

function request(string $dir, int $files, string $memory, string $code): void
{
    $body = '';
    for ($i = 0; $i < $files; $i++) {
        $body .= "--B\r\nContent-Disposition: form-data; name=\"u[k$i]\"; filename=\"f\"\r\n\r\nx\r\n";
    }
    file_put_contents("$dir/body", "$body--B--\r\n");
    file_put_contents("$dir/script.php", "<?php $code");
    $command = [getenv('TEST_PHP_CGI_EXECUTABLE'), '-C', '-n'];
    foreach (["memory_limit=$memory", "upload_tmp_dir=$dir/up", 'max_file_uploads=100000',
        'max_multipart_body_parts=100000', 'html_errors=0', 'max_execution_time=1'] as $setting) {
        array_push($command, '-d', $setting);
    }
    $env = ['REDIRECT_STATUS' => '1', 'REQUEST_METHOD' => 'POST', 'SCRIPT_FILENAME' => "$dir/script.php",
        'CONTENT_TYPE' => 'multipart/form-data; boundary=B', 'CONTENT_LENGTH' => (string) filesize("$dir/body")];
    $process = proc_open($command, [0 => ['file', "$dir/body", 'r'], 1 => ['pipe', 'w']], $pipes, $dir, $env);
    $output = stream_get_contents($pipes[1]);
    proc_close($process);
    preg_match('/seen \d+|Allowed memory size|Maximum execution time/', $output, $said);
    echo $said[0] ?? $output, ', left: ', count(glob("$dir/up/*")), "\n";
}

$count = 'echo "seen ", count(glob(ini_get("upload_tmp_dir") . "/*")), "\n";';
request($dir, 3, '128M', $count);
request($dir, 3, '128M', "$count exit(1);");
request($dir, 3, '128M', 'function f() { f(); } throw new Exception("seen 0");');
request($dir, 20000, '8M', $count);
request($dir, 3, '8M', 'str_repeat("x", 20000000);');
request($dir, 3, '128M', 'for (;;) {}');
?>
--CLEAN--
<?php
$dir = __DIR__ . '/upload_files_removed';
array_map('unlink', glob("$dir/up/*"));
@rmdir("$dir/up");
array_map('unlink', glob("$dir/*"));
@rmdir($dir);
?>
--EXPECT--
seen 3, left: 0
seen 3, left: 0
seen 0, left: 0
Allowed memory size, left: 0
Allowed memory size, left: 0
Maximum execution time, left: 0
