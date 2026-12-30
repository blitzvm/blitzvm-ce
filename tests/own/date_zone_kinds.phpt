--TEST--
Date: the three kinds of time zone
--FILE--
<?php
foreach (['2022-06-15 12:00 +0530','2022-06-15 12:00 CEST','2022-06-15 12:00 Europe/Paris','2022-06-15 12:00 UTC', '2022-06-15 12:00 GMT','2022-06-15 12:00 EST','2022-06-15 12:00 z', '2022-06-15 12:00 -0300', '2022-06-15T12:00:00Z', '2022-06-15 12:00 Z', '2022-06-15 12:00 cest'] as $s) {
 $d = new DateTime($s);
 echo $s, " => ", $d->format('c|T|e|I|P|p|O|Z|U'), " ", $d->getTimezone()->getName(), " ", $d->getTimezone()->getOffset($d), " ", $d->getOffset(), " ", serialize($d), "\n";
}
foreach (['CEST','cest','EST','UTC','utc','GMT','Z','+05:30','-0800','+5', 'Europe/paris','europe/PARIS', 'foo', '', '+99:00', 'EDT', 'PDT','BST'] as $z) {
 try { $t = new DateTimeZone($z); echo "[$z] "; echo serialize($t), "\n"; } catch (Throwable $e) { echo "[$z] ", get_class($e), ": ", $e->getMessage(), "\n"; }
}
--EXPECT--
2022-06-15 12:00 +0530 => 2022-06-15T12:00:00+05:30|GMT+0530|+05:30|0|+05:30|+05:30|+0530|19800|1655274600 +05:30 19800 19800 O:8:"DateTime":3:{s:4:"date";s:26:"2022-06-15 12:00:00.000000";s:13:"timezone_type";i:1;s:8:"timezone";s:6:"+05:30";}
2022-06-15 12:00 CEST => 2022-06-15T12:00:00+02:00|CEST|CEST|1|+02:00|+02:00|+0200|7200|1655287200 CEST 7200 7200 O:8:"DateTime":3:{s:4:"date";s:26:"2022-06-15 12:00:00.000000";s:13:"timezone_type";i:2;s:8:"timezone";s:4:"CEST";}
2022-06-15 12:00 Europe/Paris => 2022-06-15T12:00:00+02:00|CEST|Europe/Paris|1|+02:00|+02:00|+0200|7200|1655287200 Europe/Paris 7200 7200 O:8:"DateTime":3:{s:4:"date";s:26:"2022-06-15 12:00:00.000000";s:13:"timezone_type";i:3;s:8:"timezone";s:12:"Europe/Paris";}
2022-06-15 12:00 UTC => 2022-06-15T12:00:00+00:00|UTC|UTC|0|+00:00|Z|+0000|0|1655294400 UTC 0 0 O:8:"DateTime":3:{s:4:"date";s:26:"2022-06-15 12:00:00.000000";s:13:"timezone_type";i:3;s:8:"timezone";s:3:"UTC";}
2022-06-15 12:00 GMT => 2022-06-15T12:00:00+00:00|GMT|GMT|0|+00:00|+00:00|+0000|0|1655294400 GMT 0 0 O:8:"DateTime":3:{s:4:"date";s:26:"2022-06-15 12:00:00.000000";s:13:"timezone_type";i:2;s:8:"timezone";s:3:"GMT";}
2022-06-15 12:00 EST => 2022-06-15T12:00:00-05:00|EST|EST|0|-05:00|-05:00|-0500|-18000|1655312400 EST -18000 -18000 O:8:"DateTime":3:{s:4:"date";s:26:"2022-06-15 12:00:00.000000";s:13:"timezone_type";i:2;s:8:"timezone";s:3:"EST";}
2022-06-15 12:00 z => 2022-06-15T12:00:00+00:00|Z|Z|0|+00:00|Z|+0000|0|1655294400 Z 0 0 O:8:"DateTime":3:{s:4:"date";s:26:"2022-06-15 12:00:00.000000";s:13:"timezone_type";i:2;s:8:"timezone";s:1:"Z";}
2022-06-15 12:00 -0300 => 2022-06-15T12:00:00-03:00|GMT-0300|-03:00|0|-03:00|-03:00|-0300|-10800|1655305200 -03:00 -10800 -10800 O:8:"DateTime":3:{s:4:"date";s:26:"2022-06-15 12:00:00.000000";s:13:"timezone_type";i:1;s:8:"timezone";s:6:"-03:00";}
2022-06-15T12:00:00Z => 2022-06-15T12:00:00+00:00|Z|Z|0|+00:00|Z|+0000|0|1655294400 Z 0 0 O:8:"DateTime":3:{s:4:"date";s:26:"2022-06-15 12:00:00.000000";s:13:"timezone_type";i:2;s:8:"timezone";s:1:"Z";}
2022-06-15 12:00 Z => 2022-06-15T12:00:00+00:00|Z|Z|0|+00:00|Z|+0000|0|1655294400 Z 0 0 O:8:"DateTime":3:{s:4:"date";s:26:"2022-06-15 12:00:00.000000";s:13:"timezone_type";i:2;s:8:"timezone";s:1:"Z";}
2022-06-15 12:00 cest => 2022-06-15T12:00:00+02:00|CEST|CEST|1|+02:00|+02:00|+0200|7200|1655287200 CEST 7200 7200 O:8:"DateTime":3:{s:4:"date";s:26:"2022-06-15 12:00:00.000000";s:13:"timezone_type";i:2;s:8:"timezone";s:4:"CEST";}
[CEST] O:12:"DateTimeZone":2:{s:13:"timezone_type";i:2;s:8:"timezone";s:4:"CEST";}
[cest] O:12:"DateTimeZone":2:{s:13:"timezone_type";i:2;s:8:"timezone";s:4:"CEST";}
[EST] O:12:"DateTimeZone":2:{s:13:"timezone_type";i:2;s:8:"timezone";s:3:"EST";}
[UTC] O:12:"DateTimeZone":2:{s:13:"timezone_type";i:3;s:8:"timezone";s:3:"UTC";}
[utc] O:12:"DateTimeZone":2:{s:13:"timezone_type";i:2;s:8:"timezone";s:3:"UTC";}
[GMT] O:12:"DateTimeZone":2:{s:13:"timezone_type";i:2;s:8:"timezone";s:3:"GMT";}
[Z] O:12:"DateTimeZone":2:{s:13:"timezone_type";i:2;s:8:"timezone";s:1:"Z";}
[+05:30] O:12:"DateTimeZone":2:{s:13:"timezone_type";i:1;s:8:"timezone";s:6:"+05:30";}
[-0800] O:12:"DateTimeZone":2:{s:13:"timezone_type";i:1;s:8:"timezone";s:6:"-08:00";}
[+5] O:12:"DateTimeZone":2:{s:13:"timezone_type";i:1;s:8:"timezone";s:6:"+05:00";}
[Europe/paris] O:12:"DateTimeZone":2:{s:13:"timezone_type";i:3;s:8:"timezone";s:12:"Europe/paris";}
[europe/PARIS] O:12:"DateTimeZone":2:{s:13:"timezone_type";i:3;s:8:"timezone";s:12:"europe/PARIS";}
[foo] DateInvalidTimeZoneException: DateTimeZone::__construct(): Unknown or bad timezone (foo)
[] DateInvalidTimeZoneException: DateTimeZone::__construct(): Unknown or bad timezone ()
[+99:00] O:12:"DateTimeZone":2:{s:13:"timezone_type";i:1;s:8:"timezone";s:6:"+99:00";}
[EDT] O:12:"DateTimeZone":2:{s:13:"timezone_type";i:2;s:8:"timezone";s:3:"EDT";}
[PDT] O:12:"DateTimeZone":2:{s:13:"timezone_type";i:2;s:8:"timezone";s:3:"PDT";}
[BST] O:12:"DateTimeZone":2:{s:13:"timezone_type";i:2;s:8:"timezone";s:3:"BST";}
