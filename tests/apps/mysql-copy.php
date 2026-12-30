<?php
// Usage: mysql-copy.php empty|save|restore, with the MYSQL_* environment:
// empties the database, or copies it to or from MYSQL_DATABASE_copy.
$database = getenv('MYSQL_DATABASE');
$copy = $database . '_copy';
$server = new mysqli(getenv('MYSQL_HOST'), getenv('MYSQL_USER'), getenv('MYSQL_PASSWORD'), null, (int) getenv('MYSQL_PORT'));
$server->query("SET sql_mode=''");
$renew = function (string $name) use ($server) {
    $server->query("DROP DATABASE IF EXISTS `$name`");
    $server->query("CREATE DATABASE `$name`");
};
if ($argv[1] === 'empty') {
    $renew($database);
    exit;
}
[$from, $to] = $argv[1] === 'save' ? [$database, $copy] : [$copy, $database];
$renew($to);
foreach ($server->query("SHOW TABLES FROM `$from`")->fetch_all() as [$table]) {
    $server->query("CREATE TABLE `$to`.`$table` LIKE `$from`.`$table`");
    $server->query("INSERT INTO `$to`.`$table` SELECT * FROM `$from`.`$table`");
}
