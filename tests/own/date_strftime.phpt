--TEST--
Date: strftime
--FILE--
<?php
error_reporting(E_ALL & ~E_DEPRECATED);
date_default_timezone_set("UTC");
$ts = mktime(14, 30, 45, 5, 6, 2024); // Monday 2024-05-06
$formats = [
    "%a", "%A", "%b", "%B", "%c", "%C", "%d", "%D", "%e", "%F", "%g", "%G",
    "%h", "%H", "%I", "%j", "%k", "%l", "%m", "%M", "%n", "%p", "%P", "%r",
    "%R", "%S", "%s", "%t", "%T", "%u", "%U", "%V", "%w", "%W", "%x", "%X",
    "%y", "%Y", "%z", "%Z", "%%", "%Q",
];
foreach ($formats as $f) {
    echo $f, "=", strftime($f, $ts), "\n";
}
echo strftime("mix %Y-%m-%d %H:%M:%S %j %U %W %V %G", $ts), "\n";
echo strftime("%-d|%_d|%0e|%^a|%Oy", $ts), "\n";
echo strftime("", $ts), "|\n";
echo strftime("%U %W %V %G %g", mktime(0, 0, 0, 1, 1, 2023)), "\n";
echo strftime("%U %W %V %G %g", mktime(0, 0, 0, 12, 31, 2023)), "\n";
date_default_timezone_set("Europe/Berlin");
echo strftime("%Z|%z|%H:%M|%c", $ts), "\n";
date_default_timezone_set("UTC");
echo strftime("%Y-%m-%d %H:%M:%S %Z %z", 0), "\n";
echo strftime("%s", 1500000000), "\n";
date_default_timezone_set("Europe/Berlin");
echo strftime("%s", 1500000000), "\n";
date_default_timezone_set("America/New_York");
echo strftime("%s", 1500000000), "\n";
date_default_timezone_set("Asia/Kolkata");
echo strftime("%s", 1500000000), "\n";
date_default_timezone_set("UTC");
--EXPECT--
%a=Mon
%A=Monday
%b=May
%B=May
%c=Mon May  6 14:30:45 2024
%C=20
%d=06
%D=05/06/24
%e= 6
%F=2024-05-06
%g=24
%G=2024
%h=May
%H=14
%I=02
%j=127
%k=14
%l= 2
%m=05
%M=30
%n=

%p=PM
%P=pm
%r=02:30:45 PM
%R=14:30
%S=45
%s=1715005845
%t=	
%T=14:30:45
%u=1
%U=18
%V=19
%w=1
%W=19
%x=05/06/24
%X=14:30:45
%y=24
%Y=2024
%z=+0000
%Z=UTC
%%=%
%Q=%Q
mix 2024-05-06 14:30:45 127 18 19 19 2024
6| 6|06|MON|24
|
01 00 52 2022 22
53 52 52 2023 23
CEST|+0200|16:30|Mon May  6 16:30:45 2024
1970-01-01 00:00:00 UTC +0000
1500000000
1500003600
1499982000
1500019800
