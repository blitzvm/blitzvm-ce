--TEST--
HTML escaping, decoding and translation tables
--FILE--
<?php
set_error_handler(function ($level, $message) { echo $message, "\n"; });
$s = "<a href='x'>&amp; \"é\" © ≂̸ fj";
var_dump(htmlspecialchars($s));
var_dump(htmlspecialchars($s, ENT_NOQUOTES | ENT_IGNORE, 'UTF-8', false));
var_dump(htmlentities($s, ENT_QUOTES | ENT_HTML5 | ENT_SUBSTITUTE));
var_dump(bin2hex(htmlentities("caf\xe9 \x80", ENT_COMPAT, 'ISO-8859-1')), bin2hex(html_entity_decode('&euro;&eacute;', ENT_QUOTES, 'cp1252')));
var_dump(htmlspecialchars_decode('&lt;p&gt; &quot;a&#039;&apos; &eacute;'));
var_dump(html_entity_decode('&hearts; &apos; &#x41; &nGt; &bogus;', ENT_QUOTES | ENT_HTML5));
var_dump(htmlspecialchars('x', ENT_QUOTES, 'nope'));
var_dump(get_html_translation_table());
var_dump(count(get_html_translation_table(HTML_ENTITIES)), count(get_html_translation_table(HTML_ENTITIES, ENT_QUOTES | ENT_HTML5)));
--EXPECT--
string(64) "&lt;a href=&#039;x&#039;&gt;&amp;amp; &quot;é&quot; © ≂̸ fj"
string(40) "&lt;a href='x'&gt;&amp; "é" © ≂̸ fj"
string(93) "&lt;a href&equals;&apos;x&apos;&gt;&amp;amp&semi; &quot;&eacute;&quot; &copy; &nesim; &fjlig;"
string(26) "636166266561637574653b2080"
string(4) "80e9"
string(22) "<p> "a'&apos; &eacute;"
string(22) "♥ ' A ≫⃒ &bogus;"
htmlspecialchars(): Charset "nope" is not supported, assuming UTF-8
string(1) "x"
array(5) {
  ["""]=>
  string(6) "&quot;"
  ["&"]=>
  string(5) "&amp;"
  ["'"]=>
  string(6) "&#039;"
  ["<"]=>
  string(4) "&lt;"
  [">"]=>
  string(4) "&gt;"
}
int(253)
int(1511)
