--TEST--
An unbuffered result reads its rows as they are fetched and keeps the connection until then
--SKIPIF--
<?php
if (!getenv('MYSQL_TEST_HOST')) die('skip set MYSQL_TEST_HOST and friends to a test server');
?>
--FILE--
<?php
mysqli_report(MYSQLI_REPORT_OFF);
$m = new mysqli(getenv('MYSQL_TEST_HOST'), getenv('MYSQL_TEST_USER'), getenv('MYSQL_TEST_PASSWD'),
    getenv('MYSQL_TEST_DB') ?: 'test', (int)getenv('MYSQL_TEST_PORT') ?: 3306);
function peak() { preg_match('/VmHWM:\s+(\d+)/', file_get_contents('/proc/self/status'), $m); return (int)$m[1]; }
$m->query("CREATE TEMPORARY TABLE big (id INT PRIMARY KEY, t VARCHAR(200))");
$m->query("INSERT INTO big SELECT seq, REPEAT('x', 200) FROM seq_1_to_200000");
$before = peak();
$r = $m->query("SELECT * FROM big", MYSQLI_USE_RESULT);
$n = 0;
while ($row = $r->fetch_assoc()) {
    if (++$n === 1) {
        var_dump($m->query("SELECT 1"), $m->errno, $m->error);
    }
}
var_dump($n, $r->num_rows, peak() - $before < 10000);
$r->free();
var_dump($m->query("SELECT 2")->fetch_row()[0]);
$r = $m->query("SELECT * FROM big", MYSQLI_USE_RESULT);
var_dump($r->fetch_row()[0], $m->real_query("SELECT 3"), $m->errno);
unset($r);
var_dump($m->query("SELECT 4")->fetch_row()[0]);
?>
--EXPECT--
bool(false)
int(2014)
string(52) "Commands out of sync; you can't run this command now"
int(200000)
int(200000)
bool(true)
string(1) "2"
string(1) "1"
bool(false)
int(2014)
string(1) "4"
