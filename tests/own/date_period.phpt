--TEST--
Date: periods
--FILE--
<?php
date_default_timezone_set('UTC');
$p = new DatePeriod(new DateTimeImmutable('2024-01-30'), new DateInterval('P1D'), new DateTimeImmutable('2024-02-03'));
foreach ($p as $k => $d) { echo $k, ' ', $d->format('Y-m-d'), ' ', get_class($d), "\n"; }
$p = new DatePeriod(new DateTime('2024-01-01'), new DateInterval('P1W'), 3, DatePeriod::EXCLUDE_START_DATE);
foreach ($p as $k => $d) { echo $k, ' ', $d->format('Y-m-d'), ' ', get_class($d), "\n"; }
var_dump($p->getRecurrences(), $p->getEndDate(), $p->getStartDate()->format('c'), $p->getDateInterval()->d);
$p = new DatePeriod(new DateTimeImmutable('2024-01-01'), new DateInterval('PT12H'), new DateTimeImmutable('2024-01-02'), DatePeriod::INCLUDE_END_DATE);
echo count(iterator_to_array($p)), "\n";
$p = DatePeriod::createFromISO8601String('R2/2024-03-01T00:00:00Z/P1M');
foreach ($p as $d) { echo $d->format('Y-m-d'), "\n"; }
class MyPeriod extends DatePeriod {}
var_dump((new MyPeriod(new DateTime('2024-01-01'), new DateInterval('P1D'), 1)) instanceof IteratorAggregate);
try { new DatePeriod(new DateTime('2024-01-01'), new DateInterval('P1D'), 0); } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; }
--EXPECT--
0 2024-01-30 DateTimeImmutable
1 2024-01-31 DateTimeImmutable
2 2024-02-01 DateTimeImmutable
3 2024-02-02 DateTimeImmutable
0 2024-01-08 DateTime
1 2024-01-15 DateTime
2 2024-01-22 DateTime
int(3)
NULL
string(25) "2024-01-01T00:00:00+00:00"
int(7)
3
2024-03-01
2024-04-01
2024-05-01
bool(true)
DateMalformedPeriodStringException: DatePeriod::__construct(): Recurrence count must be greater or equal to 1 and lower than 2147483640
