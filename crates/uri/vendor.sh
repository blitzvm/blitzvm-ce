#!/bin/sh
# Renews vendor/ from a php-src checkout: sh vendor.sh path/to/php-src
# The files are php-src's (tag php-8.6.1), with the patches PHP keeps applied
# there. Do not edit them by hand: change this script or the tag and run it.
set -eu
src=$(cd "$1/ext" && pwd)
cd "$(dirname "$0")"

rm -rf vendor
mkdir -p vendor/uriparser vendor/lexbor/lexbor/ports
cp -R "$src/uri/uriparser/COPYING.BSD-3-Clause" "$src/uri/uriparser/include" "$src/uri/uriparser/src" vendor/uriparser/
cp "$src/lexbor/LICENSE" "$src/lexbor/NOTICE" vendor/lexbor/
# Only the modules the URL parser needs.
for module in core encoding punycode unicode url ports/posix; do
    cp -R "$src/lexbor/lexbor/$module" "vendor/lexbor/lexbor/$module"
done
