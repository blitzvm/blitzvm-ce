--TEST--
Date: setters and how dates are shown
--FILE--
<?php
date_default_timezone_set('Europe/Paris');
$d = new DateTimeImmutable('2024-01-31 10:00:00.250');
echo $d->format('Y-m-d H:i:s.u e T P'), "\n";
echo $d->modify('+1 month')->format('c u'), "\n";
echo $d->modify('last day of next month noon')->format('c'), "\n";
echo $d->setTimezone(new DateTimeZone('America/New_York'))->format('c e T'), "\n";
echo $d->setTimezone(new DateTimeZone('-03:30'))->format('c e T'), "\n";
echo $d->add(new DateInterval('P1M2DT3H'))->format('c u'), "\n";
echo $d->sub(new DateInterval('PT36H'))->format('c'), "\n";
$x = new DateTime('2020-02-29');
var_dump($x->diff(new DateTime('2024-03-01 12:30:45.5')));
echo serialize($d), "\n";
$u = unserialize(serialize($d)); echo $u->format('c u'), "\n";
var_export($d); echo "\n";
$c = clone $x; $c->setDate(2021, 14, 35)->setTime(25, 61, 61); echo $c->format('c'), "|", $x->format('c'), "\n";
var_dump(DateTime::createFromFormat('d/m/Y H:i', '15/08/2022 14:30'));
var_dump(DateTime::createFromFormat('d/m/Y', 'zz'), DateTime::getLastErrors()['error_count']);
try { new DateTime('nonsense'); } catch (Exception $e) { echo get_class($e), $e->getMessage(), "\n"; }
$p = new DatePeriod(new DateTime('2024-01-01'), new DateInterval('P1D'), 2);
foreach ($p as $k => $v) echo $k, $v->format(' Y-m-d'), "\n";
var_dump($d == $d, $d instanceof DateTimeInterface, $x instanceof DateTimeImmutable);
echo json_encode(DateTimeZone::listIdentifiers(DateTimeZone::EUROPE) > []), "\n";
echo (new DateTime('@86400'))->format('c e'), "\n";
echo DateTime::createFromFormat('U.u', '1700000000.123456')->format('c u e'), "\n";
echo (new DateTimeZone('Europe/Paris'))->getOffset(new DateTime('2022-07-01')), "\n";
$s = new DateTime('2022-06-15 12:00 CEST'); echo $s->setTime(10,75)->format('c T'), $s->modify('+1 day')->format(' c T'), "\n";
print_r(unserialize(serialize(new DateTimeZone('CEST'))));
--EXPECT--
2024-01-31 10:00:00.250000 Europe/Paris CET +01:00
2024-03-02T10:00:00+01:00 250000
2024-02-29T12:00:00+01:00
2024-01-31T04:00:00-05:00 America/New_York EST
2024-01-31T05:30:00-03:30 -03:30 GMT-0330
2024-03-04T13:00:00+01:00 250000
2024-01-29T22:00:00+01:00
object(DateInterval)#4 (10) {
  ["y"]=>
  int(4)
  ["m"]=>
  int(0)
  ["d"]=>
  int(1)
  ["h"]=>
  int(12)
  ["i"]=>
  int(30)
  ["s"]=>
  int(45)
  ["f"]=>
  float(0.5)
  ["invert"]=>
  int(0)
  ["days"]=>
  int(1462)
  ["from_string"]=>
  bool(false)
}
O:17:"DateTimeImmutable":3:{s:4:"date";s:26:"2024-01-31 10:00:00.250000";s:13:"timezone_type";i:3;s:8:"timezone";s:12:"Europe/Paris";}
2024-01-31T10:00:00+01:00 250000
\DateTimeImmutable::__set_state(array(
   'date' => '2024-01-31 10:00:00.250000',
   'timezone_type' => 3,
   'timezone' => 'Europe/Paris',
))
2022-03-08T02:02:01+01:00|2020-02-29T00:00:00+01:00
object(DateTime)#5 (3) {
  ["date"]=>
  string(26) "2022-08-15 14:30:00.000000"
  ["timezone_type"]=>
  int(3)
  ["timezone"]=>
  string(12) "Europe/Paris"
}
bool(false)
int(3)
DateMalformedStringExceptionFailed to parse time string (nonsense) at position 0 (n): The timezone could not be found in the database
0 2024-01-01
1 2024-01-02
2 2024-01-03
bool(true)
bool(true)
bool(false)
true
1970-01-02T00:00:00+00:00 +00:00
2023-11-14T22:13:20+00:00 123456 +00:00
7200
2022-06-15T11:15:00+02:00 CEST 2022-06-16T11:15:00+02:00 CEST
DateTimeZone Object
(
    [timezone_type] => 2
    [timezone] => CEST
)
