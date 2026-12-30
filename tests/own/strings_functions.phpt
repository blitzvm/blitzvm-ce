--TEST--
printf, search, replace, trim and split functions
--FILE--
<?php
function t($c){ try { $r=$c(); echo var_export($r,true),"\n"; } catch(\Throwable $e){ echo get_class($e),": ",$e->getMessage(),"\n"; } }
printf("[%5s][%-5s][%05d][%+d][%'*8.3f][%.2e][%g][%g][%G][%x][%X][%o][%b][%c][%%][%10.4f][%-10d]|\n","ab","cd",-42,5,3.14159,12345.678,0.00001,1000000.0,1e-20,255,255,8,5,65,-3.5,7);
printf("[%2\$s %1\$s][%05s][%-05d][%05.1f][%+05d][%.10g][%.15F][%h][%.*f][%*d]\n","a","b",-1.5,4,1/3,0.1,-1.5,2,1.005,6,42);
t(fn()=>sprintf("%z",1)); t(fn()=>sprintf("%")); t(fn()=>sprintf("%s %s",1)); t(fn()=>vsprintf("%s %s",[1])); t(fn()=>sprintf("%'",1));
t(fn()=>number_format(1234567.891)); t(fn()=>number_format(1234567.891,2)); t(fn()=>number_format(-0.4)); t(fn()=>number_format(1.005,2,',','.')); t(fn()=>number_format(1234.5678,-2)); t(fn()=>number_format(5,3,'.',''));
t(fn()=>ucwords("hello  world-foo\tbar")); t(fn()=>strip_tags('<b>a</b> <!-- x --> <?php echo 1 ?> 1 < 2 <a href="x>y">l</a><br/>')); t(fn()=>strip_tags('<b>a</b><i>b</i><br/>','<i><br>')); t(fn()=>strip_tags('<b>a</b><i>b</i>',['b']));
t(fn()=>str_word_count("Mr. O'Neil isn't-here 4u",2)); t(fn()=>count_chars("abba",3)); t(fn()=>str_increment("Zz")); t(fn()=>str_decrement("a00")); t(fn()=>str_decrement("a"));
t(fn()=>strrpos("abcabc","b",-3)); t(fn()=>strrpos("abcabc","bc",-1)); t(fn()=>strripos("ABCabc","A",1)); t(fn()=>strpos("abc","c",4)); t(fn()=>substr("abc",1,-5)); t(fn()=>substr_count("aaaa","aa")); t(fn()=>strspn("42 is","1234567890")); t(fn()=>strcspn("abcd","cd",-2,1));
t(fn()=>str_replace(['a','b'],['b','c'],"ab",$n)); t(fn()=>str_ireplace("A",'x',['k'=>"aAb",5=>"c"])); t(fn()=>substr_replace("Hello","J",0,1)); t(fn()=>substr_replace(["abc","def"],["1","2"],1,1)); t(fn()=>strtr("Hi all, I said hello",["Hi"=>"Hello","Hello"=>"Hi"])); t(fn()=>strtr("abc","ab","xy"));
t(fn()=>explode(",","a,b,c",-1)); t(fn()=>explode(",","a,b,c",2)); t(fn()=>implode(",",[1,2.5,true,null])); t(fn()=>str_split("abcd",3));
$x=strtok("  a,b c"," ,"); while($x!==false){echo "<$x>"; $x=strtok(" ,");} echo "\n";
--EXPECT--
[   ab][cd   ][-0042][+5][***3.142][1.23e+4][1.0e-5][1.0e+6][1.0E-20][ff][FF][10][101][A][%][   -3.5000][7         ]|
[b a][0000a][0    ][-01.5][+0004][0.3333333333][0.100000000000000][-1.5][1.00][    42]
ValueError: Unknown format specifier "z"
ArgumentCountError: 2 arguments are required, 1 given
ArgumentCountError: 3 arguments are required, 2 given
ValueError: The arguments array must contain 2 items, 1 given
ValueError: Missing padding character
'1,234,568'
'1,234,567.89'
'0'
'1,01'
'1,200'
'5.000'
'Hello  World-foo	Bar'
'a   1 < 2 l'
'a<i>b</i><br/>'
'<b>a</b>b'
array (
  0 => 'Mr',
  4 => 'O\'Neil',
  11 => 'isn\'t-here',
  23 => 'u',
)
'ab'
'AAa'
'99'
ValueError: str_decrement(): Argument #1 ($string) "a" is out of decrement range
1
4
3
ValueError: strpos(): Argument #3 ($offset) must be contained in argument #1 ($haystack)
''
2
2
0
'cc'
array (
  'k' => 'xxb',
  5 => 'c',
)
'Jello'
array (
  0 => 'a1c',
  1 => 'd2f',
)
'Hello all, I said hello'
'xyc'
array (
  0 => 'a',
  1 => 'b',
)
array (
  0 => 'a',
  1 => 'b,c',
)
'1,2.5,1,'
array (
  0 => 'abc',
  1 => 'd',
)
<a><b><c>