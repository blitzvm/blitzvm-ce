--TEST--
With allow_url_include off, what a request or another process sends is not included
--INI--
allow_url_include=0
display_errors=1
--STDIN--
<?php echo "standard input ran";
--FILE--
<?php
$forms = [
    'php://input',
    'PHP://INPUT',
    'php://stdin',
    'php://fd/0',
    'php://filter/read=string.rot13/resource=php://input',
    'php://filter/resource=php://stdin',
    'php://filter/resource=php://fd/0',
    'data:,<?php echo "data ran";',
    'data://text/plain,<?php echo "data ran";',
    'php://filter/resource=data:,<?php echo "data ran";',
    'http://127.0.0.1:1/x.php',
    'php://filter/resource=http://127.0.0.1:1/x.php',
];
set_error_handler(function ($level, $message) { echo "\n", $message; return true; });
foreach ($forms as $form) {
    echo "== $form: ";
    var_dump(include $form);
}
foreach (['include_once', 'require'] as $word) {
    echo "== $word\n";
    if ($word === 'require') require 'php://input'; else var_dump(include_once 'php://input');
}
echo "not reached\n";
?>
--EXPECTF--
%A== php://input: %AFailed to open stream: operation failed%Abool(false)
== PHP://INPUT: %Abool(false)
== php://stdin: %Abool(false)
== php://fd/0: %Abool(false)
== php://filter/read=string.rot13/resource=php://input: %Abool(false)
== php://filter/resource=php://stdin: %Abool(false)
== php://filter/resource=php://fd/0: %Abool(false)
== data:,<?php echo "data ran";: %Abool(false)
== data://text/plain,<?php echo "data ran";: %Abool(false)
== php://filter/resource=data:,<?php echo "data ran";: %Abool(false)
== http://127.0.0.1:1/x.php: %Abool(false)
== php://filter/resource=http://127.0.0.1:1/x.php: %Abool(false)
== include_once
%Abool(false)
== require
%AFailed to open stream: operation failed%AFailed opening required 'php://input'%A
