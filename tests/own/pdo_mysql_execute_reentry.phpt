--TEST--
pdo_mysql: execute() again from the __toString() of a bound object
--EXTENSIONS--
pdo_mysql
--SKIPIF--
<?php if (!getenv('PDO_MYSQL_TEST_DSN')) die('skip no server: PDO_MYSQL_TEST_DSN is not set'); ?>
--FILE--
<?php
$db = new PDO(
    getenv('PDO_MYSQL_TEST_DSN'),
    getenv('PDO_MYSQL_TEST_USER') ?: null,
    getenv('PDO_MYSQL_TEST_PASS') ?: null
);
$db->setAttribute(PDO::ATTR_EMULATE_PREPARES, true);
$s = $db->prepare('SELECT ? AS v');
class Again {
    private bool $done = false;
    public function __construct(private PDOStatement $s) {}
    public function __toString(): string {
        if (!$this->done) {
            $this->done = true;
            $this->s->execute(['inner']);
            echo $this->s->fetchColumn(), "\n";
        }
        return 'outer';
    }
}
// A value of this type is made text when the statement is run, not when bound.
$s->bindValue(1, new Again($s), PDO::PARAM_LOB);
$s->execute();
echo $s->fetchColumn(), "\n";
?>
--EXPECT--
inner
outer
