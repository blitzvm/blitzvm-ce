--TEST--
get_cfg_var(), connection state, the script's file and gethostbynamel()
--INI--
precision=9
--FILE--
<?php
var_dump(get_cfg_var('precision'), get_cfg_var('nope'), ignore_user_abort(true), ignore_user_abort(), connection_status());
var_dump(getmyinode() === fileinode(__FILE__), getlastmod() === filemtime(__FILE__), gethostbynamel('localhost')[0]);
--EXPECT--
string(1) "9"
bool(false)
int(0)
int(1)
int(0)
bool(true)
bool(true)
string(9) "127.0.0.1"
