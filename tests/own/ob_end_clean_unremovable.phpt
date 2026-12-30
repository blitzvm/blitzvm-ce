--TEST--
ob_end_clean() of a buffer that may not be removed says it cannot be discarded
--FILE--
<?php
function cb($s) { return $s; }
ob_start('cb', 0, false);
set_error_handler(function ($n, $m) { echo "$m\n"; return true; });
ob_end_clean();
?>
--EXPECT--
ob_end_clean(): Failed to discard buffer of cb (0)
