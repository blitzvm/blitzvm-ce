# blitz-uri

Binds uriparser (RFC 3986) and lexbor's URL parser (WHATWG) for PHP's `uri`
extension.

`vendor/` holds the copies php-src bundles, taken from the tag `php-8.6.1`
(`ext/uri/uriparser` and the parts of `ext/lexbor` the URL parser needs). Do
not edit them by hand. To renew them, run from any folder:

    sh crates/uri/vendor.sh path/to/php-src

and name the new tag here and in the script.

This is the only copy of lexbor in the program: whatever else comes to use it
(an HTML parser for `ext/dom`, say) builds on this one, adding its modules to
`vendor.sh` and `build.rs`.
