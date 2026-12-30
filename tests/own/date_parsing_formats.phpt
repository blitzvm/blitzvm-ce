--TEST--
Date: parsing from a format
--FILE--
<?php

date_default_timezone_set('UTC');

// 1. Basic formats
var_dump(date_parse_from_format('Y-m-d H:i:s', '2024-05-15 14:30:45'));
var_dump(date_parse_from_format('d.m.Y H:i:s.u', '15.05.2024 14:30:45.123456'));
var_dump(date_parse_from_format('j/n/y G:i:s.v', '5/3/24 9:05:07.789'));

// 2. Resets: ! (reset all) and | (reset unset)
var_dump(date_parse_from_format('!Y-m-d', '2024-01-02'));
var_dump(date_parse_from_format('Y-m-d|', '2024-01-02'));
var_dump(date_parse_from_format('!H:i:s', '12:34:56'));

// 3. Modifiers: + (allow extra characters)
var_dump(date_parse_from_format('+Y-m-d', '2024-01-02 extra stuff'));
var_dump(date_parse_from_format('Y-m-d', '2024-01-02 extra stuff')); // trailing error without +

// 4. Escaping
var_dump(date_parse_from_format('\Y\e\a\r: Y', 'Year: 2024'));

// 5. Wildcards and separators: ? (random char), # (any separator), * (skip to separator)
var_dump(date_parse_from_format('Y?m?d', '2024X05Y15'));
var_dump(date_parse_from_format('Y#m#d', '2024/05-15'));
var_dump(date_parse_from_format('Y*d', '2024 random words here -15'));

// 6. Textual months and days
var_dump(date_parse_from_format('D, d M Y', 'Wed, 15 May 2024'));
var_dump(date_parse_from_format('l, d F Y', 'Wednesday, 15 May 2024'));

// 7. 12-hour format and meridians
var_dump(date_parse_from_format('g:i:s a', '2:30:15 pm'));
var_dump(date_parse_from_format('h:i:s A', '12:00:00 AM'));
var_dump(date_parse_from_format('h:i:s a', '12:00:00 pm'));
var_dump(date_parse_from_format('h a', '13 pm')); // error: hour > 12

// 8. Day of year (z) and Day suffix (S)
var_dump(date_parse_from_format('Y-z', '2024-135'));
var_dump(date_parse_from_format('jS \o\f F Y', '15th of May 2024'));

// 9. Epoch seconds (U)
var_dump(date_parse_from_format('U', '1715774400'));
var_dump(date_parse_from_format('U u', '1715774400 123456'));

// 10. Timezones: offset, abbr, identifier
var_dump(date_parse_from_format('Y-m-d H:i:s P', '2024-05-15 14:30:00 +02:00'));
var_dump(date_parse_from_format('Y-m-d H:i:s O', '2024-05-15 14:30:00 -0400'));
var_dump(date_parse_from_format('Y-m-d H:i:s T', '2024-05-15 14:30:00 CEST'));
var_dump(date_parse_from_format('Y-m-d H:i:s e', '2024-05-15 14:30:00 Europe/Berlin'));

// 11. Expanded years (x, X)
var_dump(date_parse_from_format('X-m-d', '+2024-05-15'));
var_dump(date_parse_from_format('x-m-d', '-0044-03-15'));

// 12. Error cases
var_dump(date_parse_from_format('Y-m-d', '2024-05')); // not enough data
var_dump(date_parse_from_format('Y-m-d', '2024/05/15')); // format separator does not match
var_dump(date_parse_from_format('a H', 'pm 14')); // meridian before hour
var_dump(date_parse_from_format('Y-m-d H:i:s', '2024-02-30 25:61:61')); // invalid date and time warnings
--EXPECT--
array(12) {
  ["year"]=>
  int(2024)
  ["month"]=>
  int(5)
  ["day"]=>
  int(15)
  ["hour"]=>
  int(14)
  ["minute"]=>
  int(30)
  ["second"]=>
  int(45)
  ["fraction"]=>
  float(0)
  ["warning_count"]=>
  int(0)
  ["warnings"]=>
  array(0) {
  }
  ["error_count"]=>
  int(0)
  ["errors"]=>
  array(0) {
  }
  ["is_localtime"]=>
  bool(false)
}
array(12) {
  ["year"]=>
  int(2024)
  ["month"]=>
  int(5)
  ["day"]=>
  int(15)
  ["hour"]=>
  int(14)
  ["minute"]=>
  int(30)
  ["second"]=>
  int(45)
  ["fraction"]=>
  float(0.123456)
  ["warning_count"]=>
  int(0)
  ["warnings"]=>
  array(0) {
  }
  ["error_count"]=>
  int(0)
  ["errors"]=>
  array(0) {
  }
  ["is_localtime"]=>
  bool(false)
}
array(12) {
  ["year"]=>
  int(2024)
  ["month"]=>
  int(3)
  ["day"]=>
  int(5)
  ["hour"]=>
  int(9)
  ["minute"]=>
  int(5)
  ["second"]=>
  int(7)
  ["fraction"]=>
  float(0.789)
  ["warning_count"]=>
  int(0)
  ["warnings"]=>
  array(0) {
  }
  ["error_count"]=>
  int(0)
  ["errors"]=>
  array(0) {
  }
  ["is_localtime"]=>
  bool(false)
}
array(12) {
  ["year"]=>
  int(2024)
  ["month"]=>
  int(1)
  ["day"]=>
  int(2)
  ["hour"]=>
  int(0)
  ["minute"]=>
  int(0)
  ["second"]=>
  int(0)
  ["fraction"]=>
  float(0)
  ["warning_count"]=>
  int(0)
  ["warnings"]=>
  array(0) {
  }
  ["error_count"]=>
  int(0)
  ["errors"]=>
  array(0) {
  }
  ["is_localtime"]=>
  bool(false)
}
array(12) {
  ["year"]=>
  int(2024)
  ["month"]=>
  int(1)
  ["day"]=>
  int(2)
  ["hour"]=>
  int(0)
  ["minute"]=>
  int(0)
  ["second"]=>
  int(0)
  ["fraction"]=>
  float(0)
  ["warning_count"]=>
  int(0)
  ["warnings"]=>
  array(0) {
  }
  ["error_count"]=>
  int(0)
  ["errors"]=>
  array(0) {
  }
  ["is_localtime"]=>
  bool(false)
}
array(12) {
  ["year"]=>
  int(1970)
  ["month"]=>
  int(1)
  ["day"]=>
  int(1)
  ["hour"]=>
  int(12)
  ["minute"]=>
  int(34)
  ["second"]=>
  int(56)
  ["fraction"]=>
  float(0)
  ["warning_count"]=>
  int(0)
  ["warnings"]=>
  array(0) {
  }
  ["error_count"]=>
  int(0)
  ["errors"]=>
  array(0) {
  }
  ["is_localtime"]=>
  bool(false)
}
array(12) {
  ["year"]=>
  int(2024)
  ["month"]=>
  int(1)
  ["day"]=>
  int(2)
  ["hour"]=>
  bool(false)
  ["minute"]=>
  bool(false)
  ["second"]=>
  bool(false)
  ["fraction"]=>
  bool(false)
  ["warning_count"]=>
  int(1)
  ["warnings"]=>
  array(1) {
    [10]=>
    string(13) "Trailing data"
  }
  ["error_count"]=>
  int(0)
  ["errors"]=>
  array(0) {
  }
  ["is_localtime"]=>
  bool(false)
}
array(12) {
  ["year"]=>
  int(2024)
  ["month"]=>
  int(1)
  ["day"]=>
  int(2)
  ["hour"]=>
  bool(false)
  ["minute"]=>
  bool(false)
  ["second"]=>
  bool(false)
  ["fraction"]=>
  bool(false)
  ["warning_count"]=>
  int(0)
  ["warnings"]=>
  array(0) {
  }
  ["error_count"]=>
  int(1)
  ["errors"]=>
  array(1) {
    [10]=>
    string(13) "Trailing data"
  }
  ["is_localtime"]=>
  bool(false)
}
array(12) {
  ["year"]=>
  int(2024)
  ["month"]=>
  bool(false)
  ["day"]=>
  bool(false)
  ["hour"]=>
  bool(false)
  ["minute"]=>
  bool(false)
  ["second"]=>
  bool(false)
  ["fraction"]=>
  bool(false)
  ["warning_count"]=>
  int(0)
  ["warnings"]=>
  array(0) {
  }
  ["error_count"]=>
  int(0)
  ["errors"]=>
  array(0) {
  }
  ["is_localtime"]=>
  bool(false)
}
array(12) {
  ["year"]=>
  int(2024)
  ["month"]=>
  int(5)
  ["day"]=>
  int(15)
  ["hour"]=>
  bool(false)
  ["minute"]=>
  bool(false)
  ["second"]=>
  bool(false)
  ["fraction"]=>
  bool(false)
  ["warning_count"]=>
  int(0)
  ["warnings"]=>
  array(0) {
  }
  ["error_count"]=>
  int(0)
  ["errors"]=>
  array(0) {
  }
  ["is_localtime"]=>
  bool(false)
}
array(12) {
  ["year"]=>
  int(2024)
  ["month"]=>
  int(5)
  ["day"]=>
  int(15)
  ["hour"]=>
  bool(false)
  ["minute"]=>
  bool(false)
  ["second"]=>
  bool(false)
  ["fraction"]=>
  bool(false)
  ["warning_count"]=>
  int(0)
  ["warnings"]=>
  array(0) {
  }
  ["error_count"]=>
  int(0)
  ["errors"]=>
  array(0) {
  }
  ["is_localtime"]=>
  bool(false)
}
array(12) {
  ["year"]=>
  int(2024)
  ["month"]=>
  bool(false)
  ["day"]=>
  int(15)
  ["hour"]=>
  bool(false)
  ["minute"]=>
  bool(false)
  ["second"]=>
  bool(false)
  ["fraction"]=>
  bool(false)
  ["warning_count"]=>
  int(0)
  ["warnings"]=>
  array(0) {
  }
  ["error_count"]=>
  int(1)
  ["errors"]=>
  array(1) {
    [11]=>
    string(22) "Unexpected data found."
  }
  ["is_localtime"]=>
  bool(false)
}
array(13) {
  ["year"]=>
  int(2024)
  ["month"]=>
  int(5)
  ["day"]=>
  int(15)
  ["hour"]=>
  bool(false)
  ["minute"]=>
  bool(false)
  ["second"]=>
  bool(false)
  ["fraction"]=>
  bool(false)
  ["warning_count"]=>
  int(0)
  ["warnings"]=>
  array(0) {
  }
  ["error_count"]=>
  int(0)
  ["errors"]=>
  array(0) {
  }
  ["is_localtime"]=>
  bool(false)
  ["relative"]=>
  array(7) {
    ["year"]=>
    int(0)
    ["month"]=>
    int(0)
    ["day"]=>
    int(0)
    ["hour"]=>
    int(0)
    ["minute"]=>
    int(0)
    ["second"]=>
    int(0)
    ["weekday"]=>
    int(3)
  }
}
array(13) {
  ["year"]=>
  int(2024)
  ["month"]=>
  int(5)
  ["day"]=>
  int(15)
  ["hour"]=>
  bool(false)
  ["minute"]=>
  bool(false)
  ["second"]=>
  bool(false)
  ["fraction"]=>
  bool(false)
  ["warning_count"]=>
  int(0)
  ["warnings"]=>
  array(0) {
  }
  ["error_count"]=>
  int(0)
  ["errors"]=>
  array(0) {
  }
  ["is_localtime"]=>
  bool(false)
  ["relative"]=>
  array(7) {
    ["year"]=>
    int(0)
    ["month"]=>
    int(0)
    ["day"]=>
    int(0)
    ["hour"]=>
    int(0)
    ["minute"]=>
    int(0)
    ["second"]=>
    int(0)
    ["weekday"]=>
    int(3)
  }
}
array(12) {
  ["year"]=>
  bool(false)
  ["month"]=>
  bool(false)
  ["day"]=>
  bool(false)
  ["hour"]=>
  int(14)
  ["minute"]=>
  int(30)
  ["second"]=>
  int(15)
  ["fraction"]=>
  float(0)
  ["warning_count"]=>
  int(0)
  ["warnings"]=>
  array(0) {
  }
  ["error_count"]=>
  int(0)
  ["errors"]=>
  array(0) {
  }
  ["is_localtime"]=>
  bool(false)
}
array(12) {
  ["year"]=>
  bool(false)
  ["month"]=>
  bool(false)
  ["day"]=>
  bool(false)
  ["hour"]=>
  int(0)
  ["minute"]=>
  int(0)
  ["second"]=>
  int(0)
  ["fraction"]=>
  float(0)
  ["warning_count"]=>
  int(0)
  ["warnings"]=>
  array(0) {
  }
  ["error_count"]=>
  int(0)
  ["errors"]=>
  array(0) {
  }
  ["is_localtime"]=>
  bool(false)
}
array(12) {
  ["year"]=>
  bool(false)
  ["month"]=>
  bool(false)
  ["day"]=>
  bool(false)
  ["hour"]=>
  int(12)
  ["minute"]=>
  int(0)
  ["second"]=>
  int(0)
  ["fraction"]=>
  float(0)
  ["warning_count"]=>
  int(0)
  ["warnings"]=>
  array(0) {
  }
  ["error_count"]=>
  int(0)
  ["errors"]=>
  array(0) {
  }
  ["is_localtime"]=>
  bool(false)
}
array(12) {
  ["year"]=>
  bool(false)
  ["month"]=>
  bool(false)
  ["day"]=>
  bool(false)
  ["hour"]=>
  int(25)
  ["minute"]=>
  int(0)
  ["second"]=>
  int(0)
  ["fraction"]=>
  float(0)
  ["warning_count"]=>
  int(1)
  ["warnings"]=>
  array(1) {
    [5]=>
    string(27) "The parsed time was invalid"
  }
  ["error_count"]=>
  int(1)
  ["errors"]=>
  array(1) {
    [0]=>
    string(29) "Hour cannot be higher than 12"
  }
  ["is_localtime"]=>
  bool(false)
}
array(12) {
  ["year"]=>
  int(2024)
  ["month"]=>
  int(5)
  ["day"]=>
  int(15)
  ["hour"]=>
  bool(false)
  ["minute"]=>
  bool(false)
  ["second"]=>
  bool(false)
  ["fraction"]=>
  bool(false)
  ["warning_count"]=>
  int(0)
  ["warnings"]=>
  array(0) {
  }
  ["error_count"]=>
  int(0)
  ["errors"]=>
  array(0) {
  }
  ["is_localtime"]=>
  bool(false)
}
array(12) {
  ["year"]=>
  int(2024)
  ["month"]=>
  int(5)
  ["day"]=>
  int(15)
  ["hour"]=>
  bool(false)
  ["minute"]=>
  bool(false)
  ["second"]=>
  bool(false)
  ["fraction"]=>
  bool(false)
  ["warning_count"]=>
  int(0)
  ["warnings"]=>
  array(0) {
  }
  ["error_count"]=>
  int(0)
  ["errors"]=>
  array(0) {
  }
  ["is_localtime"]=>
  bool(false)
}
array(15) {
  ["year"]=>
  int(2024)
  ["month"]=>
  int(5)
  ["day"]=>
  int(15)
  ["hour"]=>
  int(12)
  ["minute"]=>
  int(0)
  ["second"]=>
  int(0)
  ["fraction"]=>
  float(0)
  ["warning_count"]=>
  int(0)
  ["warnings"]=>
  array(0) {
  }
  ["error_count"]=>
  int(0)
  ["errors"]=>
  array(0) {
  }
  ["is_localtime"]=>
  bool(true)
  ["zone_type"]=>
  int(1)
  ["zone"]=>
  int(0)
  ["is_dst"]=>
  bool(false)
}
array(15) {
  ["year"]=>
  int(2024)
  ["month"]=>
  int(5)
  ["day"]=>
  int(15)
  ["hour"]=>
  int(12)
  ["minute"]=>
  int(0)
  ["second"]=>
  int(0)
  ["fraction"]=>
  float(0.123456)
  ["warning_count"]=>
  int(0)
  ["warnings"]=>
  array(0) {
  }
  ["error_count"]=>
  int(0)
  ["errors"]=>
  array(0) {
  }
  ["is_localtime"]=>
  bool(true)
  ["zone_type"]=>
  int(1)
  ["zone"]=>
  int(0)
  ["is_dst"]=>
  bool(false)
}
array(15) {
  ["year"]=>
  int(2024)
  ["month"]=>
  int(5)
  ["day"]=>
  int(15)
  ["hour"]=>
  int(14)
  ["minute"]=>
  int(30)
  ["second"]=>
  int(0)
  ["fraction"]=>
  float(0)
  ["warning_count"]=>
  int(0)
  ["warnings"]=>
  array(0) {
  }
  ["error_count"]=>
  int(0)
  ["errors"]=>
  array(0) {
  }
  ["is_localtime"]=>
  bool(true)
  ["zone_type"]=>
  int(1)
  ["zone"]=>
  int(7200)
  ["is_dst"]=>
  bool(false)
}
array(15) {
  ["year"]=>
  int(2024)
  ["month"]=>
  int(5)
  ["day"]=>
  int(15)
  ["hour"]=>
  int(14)
  ["minute"]=>
  int(30)
  ["second"]=>
  int(0)
  ["fraction"]=>
  float(0)
  ["warning_count"]=>
  int(0)
  ["warnings"]=>
  array(0) {
  }
  ["error_count"]=>
  int(0)
  ["errors"]=>
  array(0) {
  }
  ["is_localtime"]=>
  bool(true)
  ["zone_type"]=>
  int(1)
  ["zone"]=>
  int(-14400)
  ["is_dst"]=>
  bool(false)
}
array(16) {
  ["year"]=>
  int(2024)
  ["month"]=>
  int(5)
  ["day"]=>
  int(15)
  ["hour"]=>
  int(14)
  ["minute"]=>
  int(30)
  ["second"]=>
  int(0)
  ["fraction"]=>
  float(0)
  ["warning_count"]=>
  int(0)
  ["warnings"]=>
  array(0) {
  }
  ["error_count"]=>
  int(0)
  ["errors"]=>
  array(0) {
  }
  ["is_localtime"]=>
  bool(true)
  ["zone_type"]=>
  int(2)
  ["zone"]=>
  int(3600)
  ["is_dst"]=>
  bool(true)
  ["tz_abbr"]=>
  string(4) "CEST"
}
array(14) {
  ["year"]=>
  int(2024)
  ["month"]=>
  int(5)
  ["day"]=>
  int(15)
  ["hour"]=>
  int(14)
  ["minute"]=>
  int(30)
  ["second"]=>
  int(0)
  ["fraction"]=>
  float(0)
  ["warning_count"]=>
  int(0)
  ["warnings"]=>
  array(0) {
  }
  ["error_count"]=>
  int(0)
  ["errors"]=>
  array(0) {
  }
  ["is_localtime"]=>
  bool(true)
  ["zone_type"]=>
  int(3)
  ["tz_id"]=>
  string(13) "Europe/Berlin"
}
array(12) {
  ["year"]=>
  int(2024)
  ["month"]=>
  int(5)
  ["day"]=>
  int(15)
  ["hour"]=>
  bool(false)
  ["minute"]=>
  bool(false)
  ["second"]=>
  bool(false)
  ["fraction"]=>
  bool(false)
  ["warning_count"]=>
  int(0)
  ["warnings"]=>
  array(0) {
  }
  ["error_count"]=>
  int(0)
  ["errors"]=>
  array(0) {
  }
  ["is_localtime"]=>
  bool(false)
}
array(12) {
  ["year"]=>
  int(-44)
  ["month"]=>
  int(3)
  ["day"]=>
  int(15)
  ["hour"]=>
  bool(false)
  ["minute"]=>
  bool(false)
  ["second"]=>
  bool(false)
  ["fraction"]=>
  bool(false)
  ["warning_count"]=>
  int(0)
  ["warnings"]=>
  array(0) {
  }
  ["error_count"]=>
  int(0)
  ["errors"]=>
  array(0) {
  }
  ["is_localtime"]=>
  bool(false)
}
array(12) {
  ["year"]=>
  int(2024)
  ["month"]=>
  int(5)
  ["day"]=>
  bool(false)
  ["hour"]=>
  bool(false)
  ["minute"]=>
  bool(false)
  ["second"]=>
  bool(false)
  ["fraction"]=>
  bool(false)
  ["warning_count"]=>
  int(0)
  ["warnings"]=>
  array(0) {
  }
  ["error_count"]=>
  int(1)
  ["errors"]=>
  array(1) {
    [7]=>
    string(43) "Not enough data available to satisfy format"
  }
  ["is_localtime"]=>
  bool(false)
}
array(12) {
  ["year"]=>
  int(2024)
  ["month"]=>
  int(5)
  ["day"]=>
  int(15)
  ["hour"]=>
  bool(false)
  ["minute"]=>
  bool(false)
  ["second"]=>
  bool(false)
  ["fraction"]=>
  bool(false)
  ["warning_count"]=>
  int(0)
  ["warnings"]=>
  array(0) {
  }
  ["error_count"]=>
  int(4)
  ["errors"]=>
  array(2) {
    [4]=>
    string(22) "Unexpected data found."
    [7]=>
    string(22) "Unexpected data found."
  }
  ["is_localtime"]=>
  bool(false)
}
array(12) {
  ["year"]=>
  bool(false)
  ["month"]=>
  bool(false)
  ["day"]=>
  bool(false)
  ["hour"]=>
  int(14)
  ["minute"]=>
  int(0)
  ["second"]=>
  int(0)
  ["fraction"]=>
  float(0)
  ["warning_count"]=>
  int(0)
  ["warnings"]=>
  array(0) {
  }
  ["error_count"]=>
  int(1)
  ["errors"]=>
  array(1) {
    [0]=>
    string(51) "Meridian can only come after an hour has been found"
  }
  ["is_localtime"]=>
  bool(false)
}
array(12) {
  ["year"]=>
  int(2024)
  ["month"]=>
  int(2)
  ["day"]=>
  int(30)
  ["hour"]=>
  int(25)
  ["minute"]=>
  int(61)
  ["second"]=>
  int(61)
  ["fraction"]=>
  float(0)
  ["warning_count"]=>
  int(2)
  ["warnings"]=>
  array(1) {
    [19]=>
    string(27) "The parsed date was invalid"
  }
  ["error_count"]=>
  int(0)
  ["errors"]=>
  array(0) {
  }
  ["is_localtime"]=>
  bool(false)
}
