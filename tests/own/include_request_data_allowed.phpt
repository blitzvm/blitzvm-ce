--TEST--
With allow_url_include on, include reads php://input, php://stdin, php://fd and data:
--INI--
allow_url_include=1
display_errors=1
--STDIN--
<?php echo "standard input ran ";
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
    'data:,<?php echo "data ran ";',
    'data://text/plain,<?php echo "data ran ";',
    'php://filter/read=string.tolower/resource=data:,<?php echo "DATA RAN ";',
];
foreach ($forms as $form) {
    echo "== $form: ";
    var_dump(@include $form);
}
var_dump(error_get_last() === null);
?>
--EXPECTF--
Deprecated: Directive 'allow_url_include' is deprecated in Unknown on line 0
== php://input: int(1)
== PHP://INPUT: int(1)
== php://stdin: standard input ran int(1)
== php://fd/0: int(1)
== php://filter/read=string.rot13/resource=php://input: int(1)
== php://filter/resource=php://stdin: int(1)
== php://filter/resource=php://fd/0: int(1)
== data:,<?php echo "data ran ";: data ran int(1)
== data://text/plain,<?php echo "data ran ";: data ran int(1)
== php://filter/read=string.tolower/resource=data:,<?php echo "DATA RAN ";: data ran int(1)
bool(false)
