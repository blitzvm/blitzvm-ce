--TEST--
Uri\WhatWg\Url parses, resolves against a base and prints as PHP's
--FILE--
<?php
use Uri\WhatWg\Url;
$cases = ['http://localhost', 'HTTP://User:Pa%20ss@Example.COM:80/a/./b/../c?x=1 2#frag ment', 'https://example.com:8443', 'mailto:a@b.com', '/blog', 'blog', '', '//foo/bar', '?q', '#h', 'http://[::1]:8080/x', 'http://192.168.0.1/', 'http://0x7f.1/', 'file:///etc/passwd', 'http://münchen.de/ü?ü#ü', 'foo://Host/Path', 'http://a b/', 'http://:80', 'https://example.com/a|b{c}', 'tel:+1-555', 'ws://x?', 'http://x/#', 'http://@x/', 'http://u@x/', 'http://:p@x/', 'data:text/plain,hi', 'c:\\x\\y', 'http:\\\\x\\y', '  http://trim.me/  ', 'http://ex.com:65536/', 'http://xn--mnchen-3ya.de/', '1http://x', 'sc://ñ/x', 'non-spec:/.//p'];
$base = new Url('http://localhost/dir/page?b=1');
function show(?Url $u) { if (!$u) return 'null'; return json_encode([$u->getScheme(), $u->getUsername(), $u->getPassword(), $u->getAsciiHost(), $u->getUnicodeHost(), $u->getPort(), $u->getPath(), $u->getQuery(), $u->getFragment(), $u->toAsciiString(), $u->toUnicodeString()], JSON_UNESCAPED_UNICODE|JSON_UNESCAPED_SLASHES); }
foreach ($cases as $c) {
    echo json_encode($c), "\n  ", show(Url::parse($c)), "\n  ", show(Url::parse($c, $base)), "\n";
    try { new Url($c); } catch (\Uri\InvalidUriException $e) { echo '  ', get_class($e), ': ', $e->getMessage(), "\n"; }
}
var_dump($base);
print_r(Url::parse('https://a:b@c.d:9/e?f#g'));
echo "\n";
echo serialize($base), "\n";
var_dump(unserialize(serialize($base))->equals($base), $base->resolve('../x')->toAsciiString(), $base instanceof Stringable);
var_dump((new Url('http://x/#a'))->equals(new Url('http://x/#b')), (new Url('http://x/#a'))->equals(new Url('http://x/#b'), \Uri\UriComparisonMode::IncludeFragment));
?>
--EXPECT--
"http:\/\/localhost"
  ["http",null,null,"localhost","localhost",null,"/",null,null,"http://localhost/","http://localhost/"]
  ["http",null,null,"localhost","localhost",null,"/",null,null,"http://localhost/","http://localhost/"]
"HTTP:\/\/User:Pa%20ss@Example.COM:80\/a\/.\/b\/..\/c?x=1 2#frag ment"
  ["http","User","Pa%20ss","example.com","example.com",null,"/a/c","x=1%202","frag%20ment","http://User:Pa%20ss@example.com/a/c?x=1%202#frag%20ment","http://User:Pa%20ss@example.com/a/c?x=1%202#frag%20ment"]
  ["http","User","Pa%20ss","example.com","example.com",null,"/a/c","x=1%202","frag%20ment","http://User:Pa%20ss@example.com/a/c?x=1%202#frag%20ment","http://User:Pa%20ss@example.com/a/c?x=1%202#frag%20ment"]
"https:\/\/example.com:8443"
  ["https",null,null,"example.com","example.com",8443,"/",null,null,"https://example.com:8443/","https://example.com:8443/"]
  ["https",null,null,"example.com","example.com",8443,"/",null,null,"https://example.com:8443/","https://example.com:8443/"]
"mailto:a@b.com"
  ["mailto",null,null,null,null,null,"a@b.com",null,null,"mailto:a@b.com","mailto:a@b.com"]
  ["mailto",null,null,null,null,null,"a@b.com",null,null,"mailto:a@b.com","mailto:a@b.com"]
"\/blog"
  null
  ["http",null,null,"localhost","localhost",null,"/blog",null,null,"http://localhost/blog","http://localhost/blog"]
  Uri\WhatWg\InvalidUrlException: The specified URI is malformed (MissingSchemeNonRelativeUrl)
"blog"
  null
  ["http",null,null,"localhost","localhost",null,"/dir/blog",null,null,"http://localhost/dir/blog","http://localhost/dir/blog"]
  Uri\WhatWg\InvalidUrlException: The specified URI is malformed (MissingSchemeNonRelativeUrl)
""
  null
  ["http",null,null,"localhost","localhost",null,"/dir/page","b=1",null,"http://localhost/dir/page?b=1","http://localhost/dir/page?b=1"]
  Uri\WhatWg\InvalidUrlException: The specified URI is malformed (MissingSchemeNonRelativeUrl)
"\/\/foo\/bar"
  null
  ["http",null,null,"foo","foo",null,"/bar",null,null,"http://foo/bar","http://foo/bar"]
  Uri\WhatWg\InvalidUrlException: The specified URI is malformed (MissingSchemeNonRelativeUrl)
"?q"
  null
  ["http",null,null,"localhost","localhost",null,"/dir/page","q",null,"http://localhost/dir/page?q","http://localhost/dir/page?q"]
  Uri\WhatWg\InvalidUrlException: The specified URI is malformed (MissingSchemeNonRelativeUrl)
"#h"
  null
  ["http",null,null,"localhost","localhost",null,"/dir/page","b=1","h","http://localhost/dir/page?b=1#h","http://localhost/dir/page?b=1#h"]
  Uri\WhatWg\InvalidUrlException: The specified URI is malformed (MissingSchemeNonRelativeUrl)
"http:\/\/[::1]:8080\/x"
  ["http",null,null,"[::1]","[::1]",8080,"/x",null,null,"http://[::1]:8080/x","http://[::1]:8080/x"]
  ["http",null,null,"[::1]","[::1]",8080,"/x",null,null,"http://[::1]:8080/x","http://[::1]:8080/x"]
"http:\/\/192.168.0.1\/"
  ["http",null,null,"192.168.0.1","192.168.0.1",null,"/",null,null,"http://192.168.0.1/","http://192.168.0.1/"]
  ["http",null,null,"192.168.0.1","192.168.0.1",null,"/",null,null,"http://192.168.0.1/","http://192.168.0.1/"]
"http:\/\/0x7f.1\/"
  ["http",null,null,"127.0.0.1","127.0.0.1",null,"/",null,null,"http://127.0.0.1/","http://127.0.0.1/"]
  ["http",null,null,"127.0.0.1","127.0.0.1",null,"/",null,null,"http://127.0.0.1/","http://127.0.0.1/"]
"file:\/\/\/etc\/passwd"
  ["file",null,null,"","",null,"/etc/passwd",null,null,"file:///etc/passwd","file:///etc/passwd"]
  ["file",null,null,"","",null,"/etc/passwd",null,null,"file:///etc/passwd","file:///etc/passwd"]
"http:\/\/m\u00fcnchen.de\/\u00fc?\u00fc#\u00fc"
  ["http",null,null,"xn--mnchen-3ya.de","münchen.de",null,"/%C3%BC","%C3%BC","%C3%BC","http://xn--mnchen-3ya.de/%C3%BC?%C3%BC#%C3%BC","http://münchen.de/%C3%BC?%C3%BC#%C3%BC"]
  ["http",null,null,"xn--mnchen-3ya.de","münchen.de",null,"/%C3%BC","%C3%BC","%C3%BC","http://xn--mnchen-3ya.de/%C3%BC?%C3%BC#%C3%BC","http://münchen.de/%C3%BC?%C3%BC#%C3%BC"]
"foo:\/\/Host\/Path"
  ["foo",null,null,"Host","host",null,"/Path",null,null,"foo://Host/Path","foo://host/Path"]
  ["foo",null,null,"Host","host",null,"/Path",null,null,"foo://Host/Path","foo://host/Path"]
"http:\/\/a b\/"
  null
  null
  Uri\WhatWg\InvalidUrlException: The specified URI is malformed (DomainInvalidCodePoint)
"http:\/\/:80"
  null
  null
  Uri\WhatWg\InvalidUrlException: The specified URI is malformed (HostMissing)
"https:\/\/example.com\/a|b{c}"
  ["https",null,null,"example.com","example.com",null,"/a|b%7Bc%7D",null,null,"https://example.com/a|b%7Bc%7D","https://example.com/a|b%7Bc%7D"]
  ["https",null,null,"example.com","example.com",null,"/a|b%7Bc%7D",null,null,"https://example.com/a|b%7Bc%7D","https://example.com/a|b%7Bc%7D"]
"tel:+1-555"
  ["tel",null,null,null,null,null,"+1-555",null,null,"tel:+1-555","tel:+1-555"]
  ["tel",null,null,null,null,null,"+1-555",null,null,"tel:+1-555","tel:+1-555"]
"ws:\/\/x?"
  ["ws",null,null,"x","x",null,"/","",null,"ws://x/?","ws://x/?"]
  ["ws",null,null,"x","x",null,"/","",null,"ws://x/?","ws://x/?"]
"http:\/\/x\/#"
  ["http",null,null,"x","x",null,"/",null,"","http://x/#","http://x/#"]
  ["http",null,null,"x","x",null,"/",null,"","http://x/#","http://x/#"]
"http:\/\/@x\/"
  ["http",null,null,"x","x",null,"/",null,null,"http://x/","http://x/"]
  ["http",null,null,"x","x",null,"/",null,null,"http://x/","http://x/"]
"http:\/\/u@x\/"
  ["http","u","","x","x",null,"/",null,null,"http://u@x/","http://u@x/"]
  ["http","u","","x","x",null,"/",null,null,"http://u@x/","http://u@x/"]
"http:\/\/:p@x\/"
  ["http","","p","x","x",null,"/",null,null,"http://:p@x/","http://:p@x/"]
  ["http","","p","x","x",null,"/",null,null,"http://:p@x/","http://:p@x/"]
"data:text\/plain,hi"
  ["data",null,null,null,null,null,"text/plain,hi",null,null,"data:text/plain,hi","data:text/plain,hi"]
  ["data",null,null,null,null,null,"text/plain,hi",null,null,"data:text/plain,hi","data:text/plain,hi"]
"c:\\x\\y"
  ["c",null,null,null,null,null,"\\x\\y",null,null,"c:\\x\\y","c:\\x\\y"]
  ["c",null,null,null,null,null,"\\x\\y",null,null,"c:\\x\\y","c:\\x\\y"]
"http:\\\\x\\y"
  ["http",null,null,"x","x",null,"/y",null,null,"http://x/y","http://x/y"]
  ["http",null,null,"x","x",null,"/y",null,null,"http://x/y","http://x/y"]
"  http:\/\/trim.me\/  "
  ["http",null,null,"trim.me","trim.me",null,"/",null,null,"http://trim.me/","http://trim.me/"]
  ["http",null,null,"trim.me","trim.me",null,"/",null,null,"http://trim.me/","http://trim.me/"]
"http:\/\/ex.com:65536\/"
  null
  null
  Uri\WhatWg\InvalidUrlException: The specified URI is malformed (PortOutOfRange)
"http:\/\/xn--mnchen-3ya.de\/"
  ["http",null,null,"xn--mnchen-3ya.de","münchen.de",null,"/",null,null,"http://xn--mnchen-3ya.de/","http://münchen.de/"]
  ["http",null,null,"xn--mnchen-3ya.de","münchen.de",null,"/",null,null,"http://xn--mnchen-3ya.de/","http://münchen.de/"]
"1http:\/\/x"
  null
  ["http",null,null,"localhost","localhost",null,"/dir/1http://x",null,null,"http://localhost/dir/1http://x","http://localhost/dir/1http://x"]
  Uri\WhatWg\InvalidUrlException: The specified URI is malformed (MissingSchemeNonRelativeUrl)
"sc:\/\/\u00f1\/x"
  ["sc",null,null,"%C3%B1","%c3%b1",null,"/x",null,null,"sc://%C3%B1/x","sc://%c3%b1/x"]
  ["sc",null,null,"%C3%B1","%c3%b1",null,"/x",null,null,"sc://%C3%B1/x","sc://%c3%b1/x"]
"non-spec:\/.\/\/p"
  ["non-spec",null,null,null,null,null,"//p",null,null,"non-spec:/.//p","non-spec:/.//p"]
  ["non-spec",null,null,null,null,null,"//p",null,null,"non-spec:/.//p","non-spec:/.//p"]
object(Uri\WhatWg\Url)#1 (8) {
  ["scheme"]=>
  string(4) "http"
  ["username"]=>
  NULL
  ["password"]=>
  NULL
  ["host"]=>
  string(9) "localhost"
  ["port"]=>
  NULL
  ["path"]=>
  string(9) "/dir/page"
  ["query"]=>
  string(3) "b=1"
  ["fragment"]=>
  NULL
}
Uri\WhatWg\Url Object
(
    [scheme] => https
    [username] => a
    [password] => b
    [host] => c.d
    [port] => 9
    [path] => /e
    [query] => f
    [fragment] => g
)

O:14:"Uri\WhatWg\Url":2:{i:0;a:1:{s:3:"uri";s:29:"http://localhost/dir/page?b=1";}i:1;a:0:{}}
bool(true)
string(18) "http://localhost/x"
bool(false)
bool(true)
bool(false)