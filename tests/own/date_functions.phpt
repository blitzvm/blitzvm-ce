--TEST--
date(), mktime(), strtotime() and the default time zone
--FILE--
<?php
$t=1700000000;
echo date('D, d M Y H:i:s T P U e I L N jS z W t B c r y n G g A a u v p X x o', $t), "\n";
echo gmdate('Y-m-d H:i:s T e O Z', 0), "\n";
var_dump(mktime(0,0,0,13,1,2023), gmmktime(1,2,3,4,5,2024), checkdate(2,29,2024), checkdate(2,29,2023), idate('Y',$t), idate('y',$t));
foreach(['2024-03-05','2024-03-05 13:45:10','2024-03-05T13:45:10Z','2024-03-05T13:45:10+02:00','@86400','now','today','tomorrow','yesterday noon','+1 day','-2 weeks','next monday','last friday','monday','first day of next month','last day of february','March 5, 2024','5 March 2024','03/05/2024','05-03-2024','05.03.2024','+1 week 2 days','3 days ago','next month midnight','13:00','1 year','garbage','','+01:00','20240305','thursday next week'] as $s) { $r=strtotime($s, $t); echo var_export($s,true),' ', $r===false?'false':gmdate('Y-m-d H:i:s',$r), "\n"; }
var_dump(date_default_timezone_set('Europe/Paris'));
echo date('Y-m-d H:i T P I', $t), ' ', date('H:i T P', 1720000000), ' ', mktime(12,0,0,7,1,2024), ' ', strtotime('2024-03-31 02:30'), "\n";
var_dump(date_default_timezone_set('Nope/Zone'));
echo date_default_timezone_get(), "\n";
--EXPECTF--
Tue, 14 Nov 2023 22:13:20 UTC +00:00 1700000000 UTC 0 0 2 14th 317 46 30 967 2023-11-14T22:13:20+00:00 Tue, 14 Nov 2023 22:13:20 +0000 23 11 22 10 PM pm 000000 000 Z +2023 2023 2023
1970-01-01 00:00:00 GMT UTC +0000 0
int(1704067200)
int(1712278923)
bool(true)
bool(false)
int(2023)
int(23)
'2024-03-05' 2024-03-05 00:00:00
'2024-03-05 13:45:10' 2024-03-05 13:45:10
'2024-03-05T13:45:10Z' 2024-03-05 13:45:10
'2024-03-05T13:45:10+02:00' 2024-03-05 11:45:10
'@86400' 1970-01-02 00:00:00
'now' 2023-11-14 22:13:20
'today' 2023-11-14 00:00:00
'tomorrow' 2023-11-15 00:00:00
'yesterday noon' 2023-11-13 12:00:00
'+1 day' 2023-11-15 22:13:20
'-2 weeks' 2023-10-31 22:13:20
'next monday' 2023-11-20 00:00:00
'last friday' 2023-11-10 00:00:00
'monday' 2023-11-20 00:00:00
'first day of next month' 2023-12-01 22:13:20
'last day of february' 2023-02-28 00:00:00
'March 5, 2024' 2024-03-05 00:00:00
'5 March 2024' 2024-03-05 00:00:00
'03/05/2024' 2024-03-05 00:00:00
'05-03-2024' 2024-03-05 00:00:00
'05.03.2024' 2024-03-05 00:00:00
'+1 week 2 days' 2023-11-23 22:13:20
'3 days ago' 2023-11-11 22:13:20
'next month midnight' 2023-12-14 00:00:00
'13:00' 2023-11-14 13:00:00
'1 year' 2024-11-14 22:13:20
'garbage' false
'' false
'+01:00' 2023-11-14 21:13:20
'20240305' 2024-03-05 00:00:00
'thursday next week' 2023-11-23 00:00:00
bool(true)
2023-11-14 23:13 CET +01:00 0 11:46 CEST +02:00 1719828000 1711848600

Notice: date_default_timezone_set(): Timezone ID 'Nope/Zone' is invalid in %s on line 9
bool(false)
Europe/Paris
