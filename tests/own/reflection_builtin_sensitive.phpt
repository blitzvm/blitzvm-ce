--TEST--
A built-in function's secret parameter has the SensitiveParameter attribute
--FILE--
<?php
foreach ((new ReflectionFunction('password_hash'))->getParameters() as $parameter) {
    echo $parameter->getName(), ':';
    foreach ($parameter->getAttributes() as $attribute) {
        echo ' ', $attribute->getName(), ' ', get_class($attribute->newInstance());
    }
    echo "\n";
}
?>
--EXPECT--
password: SensitiveParameter SensitiveParameter
algo:
options:
