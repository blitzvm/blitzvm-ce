--TEST--
Loose equality, also of large numeric strings
--FILE--
<?php
// Every form of == and != over the values where php's string rules matter (zendi_smart_str_equal).
class S { function __construct(public $s) {} function __toString() { return $this->s; } }
$vals = ['abc', 'abd', 'ab', '', '0', '1', '01', '1.0', '1e0', ' 1', '1 ', 'a', '1a', "\xC3\xA9", "\u{a0}1", '-1', '+1', '.5', '0.5',
    ':', '9', 'null', 0, 1, -1, 0.5, 1.0, NAN, null, true, false, [], [1], ['1'], new S('abc'), new S('1'), INF, '1e1000'];
$out = '';
foreach ($vals as $i => $a) {
    foreach ($vals as $j => $b) {
        if (is_object($a) && !is_object($b) && (is_int($b) || is_float($b)) || is_object($b) && !is_object($a) && (is_int($a) || is_float($a))) {
            continue;
        }
        $eq = $a == $b;
        $ne = $a != $b;
        $je = 'n';
        if ($a == $b) {
            $je = 'y';
        }
        $jn = 'n';
        if ($a != $b) {
            $jn = 'y';
        }
        $out .= ($eq ? 1 : 0) . ($ne ? 1 : 0) . $je . $jn . ' ';
    }
    $c = [$a == 'abc', $a != 'abc', $a == '1', $a != '1', $a == '', $a != '', 'a' == $a, 'a' != $a, $a == ':', $a == null, $a != null, $a == true];
    $j = '';
    if ($a == 'abc') $j .= 'A';
    if ($a != 'abc') $j .= 'B';
    if ($a == '1') $j .= 'C';
    if ($a != '1') $j .= 'D';
    if ('' == $a) $j .= 'E';
    if ('' != $a) $j .= 'F';
    $out .= implode('', array_map('intval', $c)) . $j . "\n";
}
echo $out;
$r = 'abc';
$x = &$r;
var_dump($x == 'abc', $x != 'abc', $x == $r, 'abc' == $x);
$arr = ['k' => 'abc'];
$y = &$arr['k'];
var_dump($arr['k'] == 'abc', $arr['k'] != 'abd');

// Numeric strings too large for an int or a double: the bytes decide when rounding would make them equal.
$big = ['9223372036854775807', '9223372036854775808', '9223372036854775809', '9223372036854775808.0', '-9223372036854775808',
    '-9223372036854775809', '-9223372036854775810', '18446744073709551616', '18446744073709551617', '1e1000', '1e1001', '-1e1000', '+inf', ' 1e3', '1000'];
foreach ($big as $a) {
    foreach ($big as $b) {
        echo (int) ($a == $b), $a <=> $b, ' ';
    }
    echo (int) ($a == INF), (int) ($a == 9223372036854775807), (int) ($a == -INF), (int) in_array($a, ['9223372036854775809', '1e1001']), "\n";
}
--EXPECT--
10yn 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 100101010011ADF
01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 010101010011BDF
01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 010101010011BDF
01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 01ny 010110010100BDE
01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 01ny 010101010010BDF
01ny 01ny 01ny 01ny 01ny 10yn 10yn 10yn 10yn 10yn 10yn 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 10yn 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 011001010011BCF
01ny 01ny 01ny 01ny 01ny 10yn 10yn 10yn 10yn 10yn 10yn 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 10yn 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 011001010011BCF
01ny 01ny 01ny 01ny 01ny 10yn 10yn 10yn 10yn 10yn 10yn 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 10yn 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 011001010011BCF
01ny 01ny 01ny 01ny 01ny 10yn 10yn 10yn 10yn 10yn 10yn 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 10yn 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 011001010011BCF
01ny 01ny 01ny 01ny 01ny 10yn 10yn 10yn 10yn 10yn 10yn 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 10yn 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 011001010011BCF
01ny 01ny 01ny 01ny 01ny 10yn 10yn 10yn 10yn 10yn 10yn 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 10yn 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 011001010011BCF
01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 010101100011BDF
01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 010101010011BDF
01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 010101010011BDF
01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 010101010011BDF
01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 010101010011BDF
01ny 01ny 01ny 01ny 01ny 10yn 10yn 10yn 10yn 10yn 10yn 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 10yn 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 011001010011BCF
01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 10yn 10yn 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 010101010011BDF
01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 10yn 10yn 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 010101010011BDF
01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 010101011011BDF
01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 010101010011BDF
01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 010101010011BDF
01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 10yn 01ny 10yn 01ny 01ny 01ny 01ny 01ny 010101010100BDF
01ny 01ny 01ny 01ny 01ny 10yn 10yn 10yn 10yn 10yn 10yn 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 10yn 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 011001010011BCF
01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 010101010011BDF
01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 10yn 10yn 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 010101010011BDF
01ny 01ny 01ny 01ny 01ny 10yn 10yn 10yn 10yn 10yn 10yn 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 10yn 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 011001010011BCF
01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 010101010011BDF
01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 10yn 01ny 10yn 10yn 01ny 01ny 01ny 01ny 01ny 01ny 010110010100BDE
10yn 10yn 10yn 01ny 01ny 10yn 10yn 10yn 10yn 10yn 10yn 10yn 10yn 10yn 10yn 10yn 10yn 10yn 10yn 10yn 10yn 10yn 01ny 10yn 10yn 10yn 10yn 10yn 01ny 10yn 01ny 01ny 10yn 10yn 10yn 10yn 10yn 10yn 101001101011ACF
01ny 01ny 01ny 10yn 10yn 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 10yn 01ny 10yn 10yn 01ny 01ny 01ny 01ny 01ny 01ny 010110010100BDE
01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 10yn 10yn 01ny 01ny 01ny 01ny 01ny 01ny 010101010100BDF
01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 10yn 10yn 01ny 01ny 01ny 01ny 010101010011BDF
01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 10yn 10yn 01ny 01ny 01ny 01ny 010101010011BDF
10yn 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 10yn 01ny 01ny 100101010011ADF
01ny 01ny 01ny 01ny 01ny 10yn 10yn 10yn 10yn 10yn 10yn 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 10yn 01ny 011001010011BCF
01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 10yn 10yn 010101010011BDF
01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 01ny 10yn 01ny 01ny 01ny 01ny 01ny 01ny 10yn 10yn 010101010011BDF
bool(true)
bool(false)
bool(true)
bool(true)
bool(true)
bool(true)
10 0-1 0-1 10 01 01 01 0-1 0-1 0-1 0-1 01 01 01 01 0100
01 10 0-1 10 01 01 01 0-1 0-1 0-1 0-1 01 01 01 01 0100
01 01 10 10 01 01 01 0-1 0-1 0-1 0-1 01 01 01 01 0101
10 10 10 10 01 01 01 0-1 0-1 0-1 0-1 01 01 01 01 0101
0-1 0-1 0-1 0-1 10 01 01 0-1 0-1 0-1 0-1 01 01 0-1 0-1 0000
0-1 0-1 0-1 0-1 0-1 10 0-1 0-1 0-1 0-1 0-1 01 01 0-1 0-1 0000
0-1 0-1 0-1 0-1 0-1 01 10 0-1 0-1 0-1 0-1 01 01 0-1 0-1 0000
01 01 01 01 01 01 01 10 0-1 0-1 0-1 01 01 01 01 0000
01 01 01 01 01 01 01 01 10 0-1 0-1 01 01 01 01 0000
01 01 01 01 01 01 01 01 01 10 0-1 01 01 01 01 1000
01 01 01 01 01 01 01 01 01 01 10 01 01 01 01 1001
0-1 0-1 0-1 0-1 0-1 0-1 0-1 0-1 0-1 0-1 0-1 10 01 0-1 0-1 0010
0-1 0-1 0-1 0-1 0-1 0-1 0-1 0-1 0-1 0-1 0-1 0-1 10 01 0-1 0000
0-1 0-1 0-1 0-1 01 01 01 0-1 0-1 0-1 0-1 01 0-1 10 10 0000
0-1 0-1 0-1 0-1 01 01 01 0-1 0-1 0-1 0-1 01 01 10 10 0000

