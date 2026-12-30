--TEST--
highlight_string() colours a piece of PHP
--FILE--
<?php
echo highlight_string('<?php echo "a $b & c" . strlen("<") . 1; // done', true), "\n";
--EXPECT--
<pre><code style="color: #000000"><span style="color: #0000BB">&lt;?php </span><span style="color: #007700">echo </span><span style="color: #DD0000">"a </span><span style="color: #0000BB">$b</span><span style="color: #DD0000"> &amp; c" </span><span style="color: #007700">. </span><span style="color: #0000BB">strlen</span><span style="color: #007700">(</span><span style="color: #DD0000">"&lt;"</span><span style="color: #007700">) . </span><span style="color: #0000BB">1</span><span style="color: #007700">; </span><span style="color: #FF8000">// done</span></code></pre>
