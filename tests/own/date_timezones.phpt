--TEST--
Date: named time zones and daylight saving
--FILE--
<?php
// Non-UTC timezones: default zone, DateTimeZone objects, DST arithmetic. Fixed timestamps only.
date_default_timezone_set('America/New_York');
echo date_default_timezone_get(), "\n";
foreach ([1772951400, 1772955000, 1783000000, 1767225600] as $ts) {
    echo date('Y-m-d H:i:s T e P O Z I U', $ts), "\n";
}
echo mktime(12, 0, 0, 7, 1, 2026), ' ', mktime(1, 30, 0, 3, 8, 2026), "\n";
echo strtotime('2026-07-01 12:00:00'), ' ', strtotime('2026-03-08 03:00:00'), ' ', strtotime('2026-12-06 10:00:00 UTC'), "\n";
echo strtotime('+1 day', 1772951400), ' ', strtotime('tomorrow', 1772951400), ' ', strtotime('midnight', 1783000000), "\n";

$ny = new DateTimeZone('America/New_York');
$d = new DateTimeImmutable('2026-03-08 01:30:00', $ny);
echo $d->format('c T e I U'), ' ', $d->getOffset(), "\n";
$plus = $d->add(new DateInterval('PT2H'));
echo $plus->format('c T I'), ' ', $plus->getOffset(), "\n";
echo $d->modify('+2 hours')->format('c T'), "\n";
echo $d->modify('+1 day')->format('c T'), "\n";
echo $d->modify('midnight')->format('c T'), "\n";
echo $d->sub(new DateInterval('P1D'))->format('c T'), "\n";
$diff = $plus->diff($d);
echo $diff->days, ' ', $diff->h, ' ', $diff->invert, "\n";
$dd = $d->add(new DateInterval('P1D'))->diff($d);
echo $dd->days, ' ', $dd->d, ' ', $dd->h, "\n";

date_default_timezone_set('UTC');
$u = new DateTimeImmutable('2026-07-04 12:00:00', new DateTimeZone('Europe/Paris'));
echo $u->format('Y-m-d H:i:s T P e U'), "\n";
$la = $u->setTimezone(new DateTimeZone('America/Los_Angeles'));
echo $la->format('Y-m-d H:i:s T P e U'), ' ', $la->getOffset(), ' ', $la->getTimezone()->getName(), "\n";
$tokyo = $u->setTimezone(new DateTimeZone('Asia/Tokyo'));
echo $tokyo->format('r'), "\n";
$off = new DateTimeImmutable('2026-07-04 12:00:00', new DateTimeZone('+05:30'));
echo $off->format('c e P U'), "\n";
$z = new DateTimeImmutable('2026-07-04T12:00:00+02:00', $ny);
echo $z->format('c e'), ' ', $z->getTimezone()->getName(), "\n";
$at = new DateTimeImmutable('@1783000000');
echo $at->format('c e'), "\n";
echo $at->setTimezone($ny)->format('c T'), "\n";

$m = new DateTime('2026-11-01 00:30:00', $ny);
$m->modify('+1 hour');
echo $m->format('c T'), "\n";
$m->modify('+1 hour');
echo $m->format('c T'), "\n";
$m->setTimezone(new DateTimeZone('Asia/Kolkata'));
echo $m->format('c T'), "\n";
$m->setTime(8, 15)->setDate(2027, 2, 3);
echo $m->format('c T U'), "\n";
$m->add(new DateInterval('P1M'));
echo $m->format('c'), "\n";
$m->sub(new DateInterval('PT30M'));
echo $m->format('c'), "\n";
echo (new DateTime('2026-01-15 09:00:00', new DateTimeZone('Australia/Sydney')))->format('c T I'), "\n";
try {
    new DateTimeZone('Mars/Olympus');
} catch (Exception $e) {
    echo get_class($e), "\n";
}
--EXPECT--
America/New_York
2026-03-08 01:30:00 EST America/New_York -05:00 -0500 -18000 0 1772951400
2026-03-08 03:30:00 EDT America/New_York -04:00 -0400 -14400 1 1772955000
2026-07-02 09:46:40 EDT America/New_York -04:00 -0400 -14400 1 1783000000
2025-12-31 19:00:00 EST America/New_York -05:00 -0500 -18000 0 1767225600
1782921600 1772951400
1782921600 1772953200 1796551200
1773034200 1773028800 1782964800
2026-03-08T01:30:00-05:00 EST America/New_York 0 1772951400 -18000
2026-03-08T04:30:00-04:00 EDT 1 -14400
2026-03-08T03:30:00-04:00 EDT
2026-03-09T01:30:00-04:00 EDT
2026-03-08T00:00:00-05:00 EST
2026-03-07T01:30:00-05:00 EST
0 2 1
1 1 0
2026-07-04 12:00:00 CEST +02:00 Europe/Paris 1783159200
2026-07-04 03:00:00 PDT -07:00 America/Los_Angeles 1783159200 -25200 America/Los_Angeles
Sat, 04 Jul 2026 19:00:00 +0900
2026-07-04T12:00:00+05:30 +05:30 +05:30 1783146600
2026-07-04T12:00:00+02:00 +02:00 +02:00
2026-07-02T13:46:40+00:00 +00:00
2026-07-02T09:46:40-04:00 EDT
2026-11-01T01:30:00-04:00 EDT
2026-11-01T02:30:00-05:00 EST
2026-11-01T13:00:00+05:30 IST
2027-02-03T08:15:00+05:30 IST 1801622700
2027-03-03T08:15:00+05:30
2027-03-03T07:45:00+05:30
2026-01-15T09:00:00+11:00 AEDT 1
DateInvalidTimeZoneException
