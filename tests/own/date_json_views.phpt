--TEST--
Date: dates as JSON
--FILE--
<?php
echo json_encode(new DateTime('2020-01-02 03:04:05', new DateTimeZone('Europe/Berlin'))), "\n";
echo json_encode(new DateTimeZone('+02:00')), "\n";
echo json_encode(new DateInterval('P1DT2H')), "\n";
echo json_encode(DateInterval::createFromDateString('next weekday')), "\n";
echo json_encode(new DatePeriod(new DateTime('2020-01-01'), new DateInterval('P1D'), 1)), "\n";
var_dump(count(get_object_vars(new DateInterval('P1D'))));
--EXPECT--
{"date":"2020-01-02 03:04:05.000000","timezone_type":3,"timezone":"Europe\/Berlin"}
{"timezone_type":1,"timezone":"+02:00"}
{"y":0,"m":0,"d":1,"h":2,"i":0,"s":0,"f":0,"invert":0,"days":false,"from_string":false}
{"from_string":true,"date_string":"next weekday"}
{"start":{"date":"2020-01-01 00:00:00.000000","timezone_type":3,"timezone":"UTC"},"current":null,"end":null,"interval":{"y":0,"m":0,"d":1,"h":0,"i":0,"s":0,"f":0,"invert":0,"days":false,"from_string":false},"recurrences":2,"include_start_date":true,"include_end_date":false}
int(10)
