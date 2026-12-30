--TEST--
Hash functions, HashContext and their errors
--FILE--
<?php
foreach (hash_algos() as $a) echo "$a ", hash($a, 'The quick brown fox'), "\n";
echo md5('a'), " ", sha1('a'), " ", crc32('a'), "\n";
echo hash_hmac('sha256', 'data', 'key'), "\n";
echo hash_pbkdf2('sha256', 'password', 'salt', 100, 40), "\n";
echo bin2hex(hash_hkdf('sha1', 'key', 30, 'info', 'salt')), "\n";
$c = hash_init('md5');
hash_update($c, 'ab');
$d = clone $c;
hash_update($c, 'c');
echo hash_final($c), " ", hash_final($d), "\n";
try { hash_update($c, 'x'); } catch (TypeError $e) { echo $e->getMessage(), "\n"; }
foreach ([fn() => hash('nope', ''), fn() => hash_hmac('crc32', '', ''), fn() => hash_equals(1, '1')] as $f) {
    try { $f(); } catch (Error $e) { echo get_class($e), ": ", $e->getMessage(), "\n"; }
}
var_dump(hash_equals('abc', 'abc'), strlen(uniqid()), strlen(uniqid('', true)));
--EXPECT--
md2 ea0db54a7590419c56c4ee9f6a41ebd5
md4 d4559d26c7203ec400e382fd1c8a6092
md5 a2004f37730b9445670a738fa0fc9ee5
sha1 c519c1a06cdbeb2bc499e22137fb48683858b345
sha224 146129bd31db775c819f4c28929cc5ac7130d4bac470e97134857c1a
sha256 5cac4f980fedc3d3f1f99b4be3472c9b30d56523e632d151237ec9309048bda9
sha384 2e45933dd1a1e6a6928a732d58abeb180c225e5e7b99c64eb6f233a7b99ee4635c17f44ca544cf620cf4289deb4c08cf
sha512/224 d3f7845efd77de7aceb0e3049be18ce8e99e5607cd79a07323a19cea
sha512/256 d99dd5e1f7302ded09f1557974a2d53b3d001a2071c9ac24150a66c7c992d8f6
sha512 015e6d23e760f612cca616c54f110cb12dd54213f1e046c7607081372402eff4936b379296ed549236020afb37bd3e728a044a4243754f095498c98bc24f77e0
sha3-224 c0144010bf2c56c005a2cb6b26cc7d2cce38a9ce8038babf0867cf6d
sha3-256 6a982a1fd2b2b33bf284768bd0e3df2a67ee3d412ae6f3df8248b268755751d4
sha3-384 c82f7d2460b9dc489e9dea134c694de251b64e4b6862f7b8742fbce9d121e8e9b8bbc44972c1543f2fc885a398c191bc
sha3-512 ca5ce3b1097b2cc9b6d63e234b9db237537b0c2bbedb746ca6df1ef7d06ec50b72745167ba4f171b77367bd66272d5d0d8af02e5df14bf0f2dbddfcb11a788e3
ripemd128 51c426ea6aaa8c6716b275b2a76d7ca0
ripemd160 aa1dd8137a60bbfb149657beca550f4c7321060d
ripemd256 907ddce668e4cfa07f87f3a67e084deac2dc0d883d4518d46699ae5a3571ff9b
ripemd320 b218d0b0605815782cd635ffb9b5dfca655c7e9049b0390f144b1c84ff01f69e26d9feb64b500392
whirlpool 317edc3c5172ea5987902aa9c4f1defedf4d5aa59209bdf7574cc6da0039852c24b8da70ecb07997ff83e86d32d2851215d3dcbd6bb9736bdef21c349d483e6d
tiger128,3 e6d0f0984744b4f5d1e472abea5a86c4
tiger160,3 e6d0f0984744b4f5d1e472abea5a86c40a850147
tiger192,3 e6d0f0984744b4f5d1e472abea5a86c40a850147628aa398
tiger128,4 9def585e85fdd2c6c63ae97d75ec2984
tiger160,4 9def585e85fdd2c6c63ae97d75ec2984dfda944c
tiger192,4 9def585e85fdd2c6c63ae97d75ec2984dfda944cfc2d94cd
snefru d3f1805b471e909a9dc79ec366db03fa1c51b6cef32b78c3e334fd44e43d199f
snefru256 d3f1805b471e909a9dc79ec366db03fa1c51b6cef32b78c3e334fd44e43d199f
gost 36019236080ccd57b489b4864982a71f4c09de624be703e647be3fc7bed53241
gost-crypto 4ffab0480add23e6018a46fc7f6696298ef714a9a97f6353e3d2925a177542bd
adler32 452e0714
crc32 4c1c7a15
crc32b b74574de
crc32c 537e5cf4
fnv132 cb423604
fnv1a32 ae4d67e2
fnv164 54b3b0bed86ce184
fnv1a64 2374316b9b449782
joaat 43cf4eff
murmur3a 60a2c22d
murmur3c 22b291f7a35dd0df051704eacff851ea
murmur3f 85a60ea92caa4a2afde55440169b939e
xxh32 aa69eefe
xxh64 c9b4e7b3c328d9e0
xxh3 f8b92649fd8122b4
xxh128 b2c100c26f5d723ab7859350537dfedc
haval128,3 5ff2ea30e4233897cda759d52d0ee8c2
haval160,3 f3272d6154418677a89915e271cd35c06e6b0d05
haval192,3 b8d6ba16a0bcc167c98a90ca70ffb52f88f28745f2df4200
haval224,3 dfba4d225d84980cd163f565d96d76102a9848a39b25d7e0ac7c42ba
haval256,3 ab9e5c8247b8828f6d5f5503b0f1bdff5c5d1379f9f7aaff7d6e91834ed219e5
haval128,4 c61f8253cfb385042b6c07f10ae24c50
haval160,4 1a17c12819b06306b8161f1a26c01796c0dda4f6
haval192,4 5d8497fd528fd85a13661b2b615d69094cdfd34a03dab523
haval224,4 0e56f276812682fece946b27c3f12dfcd10a106e383c69bb6fbe906e
haval256,4 d4d1736c6285977b345038edcfe61bd50b5537609dd2e0362f862f2cfd101602
haval128,5 fd5f38eb61bef771bd85d0b98c2c5004
haval160,5 ed00525d5b38213fc3c938779537c12be7091c4e
haval192,5 751c261410f002ed97156348213cfca6df62610fce07ea46
haval224,5 628e6929edc450ef733fae17768916135dce666545bf4a1a36e79bdd
haval256,5 9cf64cab3408d8beb892e88320d1abc4cfa7cbca7347d3e18984c70335587905
0cc175b9c0f1b6a831c399e269772661 86f7e437faa5a7fce15d1ddcb9eaeaea377667b8 3904355907
5031fe3d989c6d1537a013fa6e739da23463fdaec3b70137d828e36ace221bd0
07e6997180cf7f12904f04100d405d34888fdf62
a0bc90fe7a3fef57087f96ceeaccea0241f6e00a3fe35a789ced78dfbc7c
900150983cd24fb0d6963f7d28e17f72 187ef4436122d1cc2f40dc2b92f0eba0
hash_update(): Argument #1 ($context) must be a valid, non-finalized HashContext
ValueError: hash(): Argument #1 ($algo) must be a valid hashing algorithm
ValueError: hash_hmac(): Argument #1 ($algo) must be a valid cryptographic hashing algorithm
TypeError: hash_equals(): Argument #1 ($known_string) must be of type string, int given
bool(true)
int(13)
int(23)
