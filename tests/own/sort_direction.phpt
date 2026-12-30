--TEST--
The SortDirection enum
--FILE--
<?php
var_dump(SortDirection::Descending, (new ReflectionEnum(SortDirection::class))->getExtensionName());
--EXPECT--
enum(SortDirection::Descending)
string(8) "standard"
