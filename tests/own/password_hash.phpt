--TEST--
password_hash() with bcrypt and argon2
--FILE--
<?php
foreach ([PASSWORD_BCRYPT, PASSWORD_ARGON2ID] as $algo) {
    $hash = password_hash('secret', $algo, ['cost' => 4, 'memory_cost' => 64, 'time_cost' => 1]);
    echo password_get_info($hash)['algoName'], ' ';
    var_dump(password_verify('secret', $hash), password_verify('other', $hash));
}
--EXPECT--
bcrypt bool(true)
bool(false)
argon2id bool(true)
bool(false)
