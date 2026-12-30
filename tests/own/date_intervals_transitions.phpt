--TEST--
Date: intervals across transitions
--FILE--
<?php
$z = new DateTimeZone('Europe/London');
echo count($z->getTransitions(1700000000, 1800000000)), "\n";
print_r(array_slice($z->getTransitions(1700000000, 1800000000), 0, 2));
$d = new DateTime('2024-01-31 10:00');
echo $d->add(DateInterval::createFromDateString('last day of next month'))->format('c'), "\n";
echo (new DateTime('2024-01-31'))->add(DateInterval::createFromDateString('next weekday'))->format('c'), "\n";
echo (new DateTime('2024-03-15'))->add(DateInterval::createFromDateString('monday next week'))->format('c'), "\n";
try { (new DateTime('2024-03-15'))->sub(DateInterval::createFromDateString('next monday')); } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; }
--EXPECT--
7
Array
(
    [0] => Array
        (
            [ts] => 1700000000
            [time] => 2023-11-14T22:13:20+00:00
            [offset] => 0
            [isdst] => 
            [abbr] => GMT
        )

    [1] => Array
        (
            [ts] => 1711846800
            [time] => 2024-03-31T01:00:00+00:00
            [offset] => 3600
            [isdst] => 1
            [abbr] => BST
        )

)
2024-03-02T10:00:00+00:00
2024-02-01T00:00:00+00:00
2024-03-18T00:00:00+00:00
DateInvalidOperationException: DateTime::sub(): Only non-special relative time specifications are supported for subtraction
