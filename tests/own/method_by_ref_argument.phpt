--TEST--
The error for a value given to a by-reference parameter of a built-in method names the parameter
--EXTENSIONS--
pdo_sqlite
--FILE--
<?php
$statement = (new PDO('sqlite::memory:'))->prepare('SELECT ?');
try {
    $statement->bindParam(1, 'b');
} catch (Error $e) {
    echo $e->getMessage(), "\n";
}
?>
--EXPECT--
PDOStatement::bindParam(): Argument #2 ($var) could not be passed by reference
