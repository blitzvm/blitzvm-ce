--TEST--
php-cgi takes no options from a query string without "=", and no script from a web server's arguments
--SKIPIF--
<?php if (!getenv('TEST_PHP_CGI_EXECUTABLE')) die('skip php-cgi is not there'); ?>
--FILE--
<?php
$base = __DIR__ . '/cgi_query_string_options';
$script = "$base.script.php";
$prepend = "$base.prepend.php";
$secret = "$base.secret.env";
file_put_contents($script, '<?php echo "script\n";');
file_put_contents($prepend, '<?php echo "prepended\n";');
file_put_contents($secret, "secret\n");

foreach (['SERVER_SOFTWARE', 'SERVER_NAME', 'GATEWAY_INTERFACE'] as $name) {
    putenv($name);
}

/* What php-cgi answers to a query string and the arguments a server made of
 * it. */
function show(string $label, string $query, array $arguments, ?Closure $read = null): void {
    putenv("QUERY_STRING=$query");
    $words = implode(' ', array_map('escapeshellarg', $arguments));
    $read ??= function (string $answer): string {
        return explode("\r\n\r\n", $answer, 2)[1] ?? $answer;
    };
    $program = getenv('TEST_PHP_CGI_EXECUTABLE_ESCAPED');
    echo "$label: ", json_encode($read((string) shell_exec("$program $words 2>/dev/null"))), "\n";
}

putenv('REDIRECT_STATUS=1');
putenv('REQUEST_METHOD=GET');
putenv("SCRIPT_FILENAME=$script");
putenv("PATH_TRANSLATED=$script");

$setting = "auto_prepend_file=$prepend";
$encoded = "auto_prepend_file%3d$prepend";
show('-d', "-d+$encoded", ['-d', $setting]);
show('space before -d', " -d+$encoded", ['-d', $setting]);
show('%20 before -d', "%20-d+$encoded", ['-d', $setting]);
show('+ before -d', "+-d+$encoded", ['-d', $setting]);
show('-s', '-s', ['-s']);
show('-r', '-r+echo+1%3b', ['-r', 'echo 1;']);
show('-v', '-v', ['-v']);
show('a path', $secret, [$secret]);

echo "with = in the query string\n";
show('-d', "-d+$setting", ['-d', $setting]);
show('-v', 'a=b', ['-v']);
show('a path', 'a=b', [$secret]);
show('-f', 'a=b', ['-f', $secret]);

echo "cgi.force_redirect\n";
$alert = function (string $answer): array {
    return [explode("\r\n", $answer)[0], str_contains($answer, 'Security Alert!'), str_contains($answer, "\nscript")];
};
putenv('REDIRECT_STATUS');
show('without REDIRECT_STATUS', '', [], $alert);
show('turned off by the query string', '-d+cgi.force_redirect%3d0', ['-d', 'cgi.force_redirect=0'], $alert);
show('turned off', '', ['-d', 'cgi.force_redirect=0']);
putenv('OTHER_STATUS=200');
show('another variable', '', ['-d', 'cgi.redirect_status_env=OTHER_STATUS']);
putenv('OTHER_STATUS');

echo "by hand\n";
putenv('REQUEST_METHOD');
show('a path', '', [$secret]);
?>
--CLEAN--
<?php
foreach (['script.php', 'prepend.php', 'secret.env'] as $file) {
    @unlink(__DIR__ . "/cgi_query_string_options.$file");
}
?>
--EXPECT--
-d: "script\n"
space before -d: "script\n"
%20 before -d: "script\n"
+ before -d: "script\n"
-s: "script\n"
-r: "script\n"
-v: "script\n"
a path: "script\n"
with = in the query string
-d: "prepended\nscript\n"
-v: "script\n"
a path: "script\n"
-f: "script\n"
cgi.force_redirect
without REDIRECT_STATUS: ["Status: 400 Bad Request",true,false]
turned off by the query string: ["Status: 400 Bad Request",true,false]
turned off: "script\n"
another variable: "script\n"
by hand
a path: "secret\n"
