<?php
function total(array $values, $limit = 10) {
    $sum = 0;
    for ($i = 0; $i < $limit; $i++) {
        if ($values[$i] > 0 && $i != 3) {
            $sum += $values[$i];
        }
    }
    return $sum;
}

echo total([1, 2, 3]) ?: "none", PHP_EOL;
