<?php
class XSLTProcessor
{
    public bool $doXInclude = false;
    public bool $cloneDocument = false;
    public int $maxTemplateDepth = 3000 {
        set {
            if ($value < 0) {
                throw new ValueError($this::class . '::$maxTemplateDepth must be greater than or equal to 0');
            }
            $this->maxTemplateDepth = $value;
        }
    }
    public int $maxTemplateVars = 15000 {
        set {
            if ($value < 0) {
                throw new ValueError($this::class . '::$maxTemplateVars must be greater than or equal to 0');
            }
            $this->maxTemplateVars = $value;
        }
    }

    public function importStylesheet(object $stylesheet): bool {}
    public function transformToDoc(object $document, ?string $returnClass = null): object|false {}
    public function transformToUri(object $document, string $uri): int {}
    public function transformToXml(object $document): string|null|false {}
    public function setParameter(string $namespace, array|string $name, ?string $value = null): bool {}
    public function getParameter(string $namespace, string $name): string|false {}
    public function removeParameter(string $namespace, string $name): bool {}
    public function hasExsltSupport(): bool {}
    public function registerPHPFunctions(array|string|null $functions = null): void {}
    public function registerPHPFunctionNS(string $namespaceURI, string $name, callable $callable): void {}
    public function setProfiling(?string $filename): true {}
    public function setSecurityPrefs(int $preferences): int {}
    public function getSecurityPrefs(): int {}
}
