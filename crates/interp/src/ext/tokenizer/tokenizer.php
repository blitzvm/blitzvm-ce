<?php
// PhpToken, as in php-src 8.6 ext/tokenizer.

class PhpToken implements Stringable
{
    public int $id;
    public string $text;
    public int $line;
    public int $pos;

    /** @return static[] */
    public static function tokenize(string $code, int $flags = 0): array
    {
        $tokens = [];
        $pos = 0;
        $line = 1;
        foreach (__token_get_all($code, $flags) as $token) {
            if (is_array($token)) {
                [$id, $text, $line] = $token;
            } else {
                $id = ord($token[-1]);
                $text = $token;
            }
            $tokens[] = new static($id, $text, $line, $pos);
            $pos += strlen($text);
            $line += substr_count($text, "\n");
        }
        return $tokens;
    }

    final public function __construct(int $id, string $text, int $line = -1, int $pos = -1)
    {
        $this->id = $id;
        $this->text = $text;
        $this->line = $line;
        $this->pos = $pos;
    }

    public function is($kind): bool
    {
        if (is_int($kind)) {
            return $this->id === $kind;
        }
        if (is_string($kind)) {
            return $this->text === $kind;
        }
        if (is_array($kind)) {
            foreach ($kind as $one) {
                if (!is_int($one) && !is_string($one)) {
                    throw new TypeError('PhpToken::is(): Argument #1 ($kind) must only have elements of type string|int, ' . get_debug_type($one) . ' given');
                }
                if (is_int($one) ? $this->id === $one : $this->text === $one) {
                    return true;
                }
            }
            return false;
        }
        throw new TypeError('PhpToken::is(): Argument #1 ($kind) must be of type string|int|array, ' . get_debug_type($kind) . ' given');
    }

    public function isIgnorable(): bool
    {
        return in_array($this->id, [T_WHITESPACE, T_COMMENT, T_DOC_COMMENT, T_OPEN_TAG], true);
    }

    public function getTokenName(): ?string
    {
        if ($this->id < 256) {
            return chr($this->id);
        }
        $name = token_name($this->id);
        return $name === 'UNKNOWN' ? null : $name;
    }

    public function __toString(): string
    {
        return $this->text;
    }
}
