<?php
// The classes of the gd extension. What the objects hold lives in Rust.

final class GdImage {
    public function __construct() { throw new Error('You cannot initialize a GdImage object except through helper functions'); }
    public function __clone() { throw new Error('Trying to clone an uncloneable object of class GdImage'); }
}

final class GdFont {
    public function __construct() { throw new Error('You cannot initialize a GdFont object except through helper functions'); }
    public function __clone() { throw new Error('Trying to clone an uncloneable object of class GdFont'); }
}
