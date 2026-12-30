--TEST--
A period or an interval lists what a subclass or a script added before its own properties
--INI--
date.timezone=UTC
--FILE--
<?php
class Period extends DatePeriod { public int $prop = 3; }
$period = new Period(new DateTime('2020-01-01'), new DateInterval('P1D'), 1);
echo implode(' ', array_keys(get_object_vars($period))), "\n";

#[AllowDynamicProperties]
class Interval extends DateInterval { public int $prop = 3; }
$interval = new Interval('P1D');
$interval->added = 4;
echo implode(' ', array_keys((array) $interval)), "\n";
echo implode(' ', array_keys(get_object_vars($interval))), "\n";

$words = DateInterval::createFromDateString('1 day');
echo implode(' ', array_keys(get_object_vars($words))), "\n";
?>
--EXPECT--
prop start current end interval recurrences include_start_date include_end_date
prop added y m d h i s f invert days from_string
prop added y m d h i s f invert days from_string
from_string date_string
