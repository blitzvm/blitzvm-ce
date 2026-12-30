--TEST--
ldap: arguments with a NUL byte are refused where PHP refuses them
--SKIPIF--
<?php if (!extension_loaded('ldap')) die('skip ldap extension not available'); ?>
--FILE--
<?php
// No server is needed: the arguments are looked at before anything is sent.
$ldap = ldap_connect('ldap://127.0.0.1:1');
$bad = "cn=a\0b";

function refused(Closure $call): void {
    try {
        $call();
        echo "accepted\n";
    } catch (ValueError $e) {
        echo $e->getMessage(), "\n";
    }
}

refused(fn() => ldap_bind($ldap, $bad, 'secret'));
refused(fn() => ldap_bind($ldap, 'cn=a', $bad));
refused(fn() => ldap_bind_ext($ldap, $bad));
refused(fn() => ldap_sasl_bind($ldap, $bad));
refused(fn() => ldap_search($ldap, 'dc=x', '(a=b)', [$bad]));
refused(fn() => ldap_search([$ldap], $bad, '(a=b)'));
refused(fn() => ldap_list([$ldap], 'dc=x', $bad));
refused(fn() => ldap_read([$ldap], [$bad], '(a=b)'));
refused(fn() => ldap_add($ldap, $bad, ['a' => 'b']));
refused(fn() => ldap_add($ldap, 'dc=x', [$bad => 'b']));
refused(fn() => ldap_modify_batch($ldap, $bad, [['attrib' => 'a', 'modtype' => LDAP_MODIFY_BATCH_REMOVE_ALL]]));
refused(fn() => ldap_delete($ldap, $bad));
refused(fn() => ldap_rename($ldap, 'cn=a', $bad, '', true));
refused(fn() => ldap_compare($ldap, $bad, 'a', 'b'));
refused(fn() => ldap_compare($ldap, 'cn=a', $bad, 'b'));
refused(fn() => ldap_explode_dn($bad, 0));
refused(fn() => ldap_dn2ufn($bad));
refused(fn() => ldap_exop($ldap, $bad));

// The base and filter of a search on one link are not looked at by PHP.
var_dump(@ldap_search($ldap, $bad, '(a=b)'));
?>
--EXPECT--
ldap_bind(): Argument #2 ($dn) must not contain any null bytes
ldap_bind(): Argument #3 ($password) must not contain any null bytes
ldap_bind_ext(): Argument #2 ($dn) must not contain any null bytes
ldap_sasl_bind(): Argument #2 ($dn) must not contain any null bytes
ldap_search(): Argument #4 ($attributes) must not contain strings with any null bytes
ldap_search(): Argument #2 ($base) must not contain null bytes
ldap_list(): Argument #3 ($filter) must not contain null bytes
ldap_read(): Argument #2 ($base) must not contain null bytes
ldap_add(): Argument #2 ($dn) must not contain any null bytes
ldap_add(): Argument #3 ($entry) key must not contain any null bytes
ldap_modify_batch(): Argument #2 ($dn) must not contain any null bytes
ldap_delete(): Argument #2 ($dn) must not contain any null bytes
ldap_rename(): Argument #3 ($new_rdn) must not contain any null bytes
ldap_compare(): Argument #2 ($dn) must not contain any null bytes
ldap_compare(): Argument #3 ($attribute) must not contain any null bytes
ldap_explode_dn(): Argument #1 ($dn) must not contain any null bytes
ldap_dn2ufn(): Argument #1 ($dn) must not contain any null bytes
ldap_exop(): Argument #2 ($request_oid) must not contain any null bytes
bool(false)
