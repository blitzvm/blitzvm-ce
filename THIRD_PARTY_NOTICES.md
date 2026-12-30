# Third party notices

Files that closely translate code or tables from other projects are listed
here with their source file, authors and licence.

## Quantities of settings (PHP 8.6)

File: `crates/interp/src/quantity.rs`.

Source: `Zend/zend_ini.c` (`zend_ini_parse_quantity`) in php-src.
Authors: Andi Gutmans, Zeev Suraski and others.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php below.

## Cache of resolved paths (PHP 8.6)

File: `crates/interp/src/ext/standard/file/realpath_cache.rs`.

Source: `Zend/zend_virtual_cwd.c` in php-src.
Authors: Andi Gutmans, Sascha Schumann, Pierre Joye.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php below.

## Compile-time checks (PHP 8.6)

Files: `crates/interp/src/compile/*.rs` except `mod.rs` and `walk.rs` (the rules
and texts of the errors PHP reports while compiling) and
`crates/interp/src/class/override_attribute.rs`.

Source: `Zend/zend_compile.c`, `Zend/zend_API.c` (magic method signatures),
`Zend/zend_attributes.c` and `Zend/zend_inheritance.c` in php-src.
Authors: Andi Gutmans, Zeev Suraski, Nikita Popov and others.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php below.

## Scanner, parser and compiler rules (PHP 8.6)

Files: `crates/syntax/src/escapes.rs` (`zend_scan_escape_string`),
`crates/syntax/src/diagnose/scan.rs` and `diagnose/scan/{nesting,strings}.rs`
(the scanner's error cases), `crates/syntax/src/diagnose/token_name.rs`
(`zend_yytnamerr`), `crates/syntax/src/lower/modifiers.rs` (modifier rules).

Source: `Zend/zend_language_scanner.l`, `Zend/zend_language_parser.y` and
`Zend/zend_compile.c` in php-src.
Authors: Andi Gutmans, Zeev Suraski, Nikita Popov and others.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php below.

## Images (PHP 8.6)

Files: `crates/interp/src/ext/standard/image.rs` and `image/iptc.rs`.

Source: `ext/standard/image.c` and `ext/standard/iptc.c` in php-src.
Authors: Rasmus Lerdorf, Marcus Boerger, Thies C. Arntzen and others.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php below.

## crypt (PHP 8.6)

Files: `crates/interp/src/ext/standard/crypt/*.rs` (which salts each scheme
takes).

Source: `ext/standard/crypt.c` and the `crypt_*.c` files in php-src (the key
schedule of `blowfish.rs` follows `crypt_blowfish.c`, public domain).
Authors: Pierre Joye, Solar Designer and others.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php below.

## highlight_string, debug_zval_dump, spl_autoload (PHP 8.6)

Files: `crates/interp/src/ext/standard/highlight.rs`, `debug_dump.rs` and
`crates/interp/src/ext/spl/autoload.php`.

Source: `Zend/zend_highlight.c`, `ext/standard/var.c` and `ext/spl/php_spl.c`
in php-src. Authors: Zeev Suraski, Andi Gutmans, Marcus Boerger and others.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php below.

## phpcredits (PHP 8.6)

File: `crates/interp/src/ext/standard/credits.rs`.

Source: `ext/standard/credits.c`, `credits_sapi.h` and `credits_ext.h` in
php-src. Authors: Rasmus Lerdorf and Zeev Suraski.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php below.

## phpinfo (PHP 8.6)

File: `crates/interp/src/ext/standard/info.rs`.

Source: `ext/standard/info.c` in php-src and the extensions'
`PHP_MINFO_FUNCTION`s. Authors: Rasmus Lerdorf, Zeev Suraski and Colin
Viebrock.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php below.

## SPL serialized payloads (PHP 8.6)

Files: the `unserialize` methods in `crates/interp/src/ext/spl/array.php`,
`object_storage.php` and `lists.php`.

Source: `ext/spl/spl_array.c`, `spl_observer.c` and `spl_dllist.c` in php-src.
Authors: Marcus Boerger, Etienne Kneuss and others.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php below.

## get_browser (PHP 8.6)

File: `crates/interp/src/ext/standard/browscap.rs`.

Source: `ext/standard/browscap.c` in php-src. Author: Zeev Suraski.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php below.

## Stream filters (PHP 8.6)

Files: `crates/interp/src/ext/standard/file/filter.rs`, `convert.rs` and
`filter.php`.

Source: `main/streams/filter.c`, `ext/standard/filters.c` and
`user_filters.c` in php-src. Authors: Wez Furlong, Moriyoshi Koizumi, Sara
Golemon and others.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php below.

## User stream wrappers (PHP 8.6)

Files: `crates/interp/src/ext/standard/file/userstream.rs` and
`wrappers.rs`.

Source: `main/streams/userspace.c` and `streams.c` in php-src (the calls a
wrapper class gets, their order, the buffering and the messages).
Authors: Wez Furlong, Sara Golemon and others.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php below.

## Stream errors (PHP 8.6)

`crates/interp/src/ext/standard/file/errors.rs` and `errors.php` follow
`main/streams/stream_errors.c` and its stub, by Jakub Zelenka, under the
Modified BSD License (BSD-3-Clause).

## Lazy objects (PHP 8.6)

Files: `crates/interp/src/class/lazy.rs` and
`crates/interp/src/ext/reflection/lazy.rs`; the order in which
`class/property.rs` initializes a lazy object follows PHP's property handlers.

Source: `Zend/zend_lazy_objects.c`, `Zend/zend_object_handlers.c` and
`ext/reflection/php_reflection.c` in php-src.
Authors: Arnaud Le Blanc and others.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php below.

## pcre extension (PHP 8.6)

Files: `crates/interp/src/ext/pcre/*.rs`.

Source: `ext/pcre/php_pcre.c` in php-src.
Authors: Andrei Zmievski and others.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php below.

The PCRE2 library (BSD-3-Clause, Philip Hazel, University of Cambridge) is
linked through the `pcre2-sys` crate.

## json extension (PHP 8.6)

Files: `crates/interp/src/ext/json/*.rs`.

Source: `ext/json/json.c`, `json_encoder.c`, `json_scanner.re` and
`json_parser.y` in php-src.
Authors: Omar Kilani, Jakub Zelenka and others.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php below.

## PHP stub files (PHP 8.6)

Files: `crates/interp/src/stubs/arginfo.tsv` and `defaults.tsv`: the names,
parameter types and default values of built-in functions, generated from the
`*.stub.php` files of php-src, and `tentative.tsv`, the methods whose return
type those files mark as tentative. Licence and copyright as below for
run-tests.php (Modified BSD License, The PHP Group and Contributors).

## SPL iterators (PHP 8.6)

Files: `crates/interp/src/ext/spl/{iterators,iterators_more,regex}.php` (the
order of the inner iterator calls and the messages), and the sift loops of
`crates/interp/src/ext/spl/heap.php`.

Source: `ext/spl/spl_iterators.c` and `ext/spl/spl_heap.c` in php-src.
Authors: Marcus Boerger, Etienne Kneuss and others.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php below.

## SPL doubly linked list (PHP 8.6)

Files: `crates/interp/src/ext/spl/linked_list.rs` and the list classes in
`lists.php` (the elements, the walks over them and the messages).

Source: `ext/spl/spl_dllist.c` in php-src. Author: Etienne Kneuss.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php below.

## SPL file classes and phar archives (PHP 8.6)

Files: `crates/interp/src/ext/spl/{directory,file_object}.php` (the behaviour
of the file name, iteration and line reading methods) and
`crates/interp/src/ext/phar/` (the archive formats, signatures, the
`phar://` wrapper and the classes).

Source: `ext/spl/spl_directory.c` in php-src and the files of `ext/phar`.
Authors: Marcus Boerger, Gregory Beaver and others of The PHP Group and
Contributors.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php below.

## filter extension (PHP 8.6)

Files: `crates/interp/src/ext/filter/*.rs`.

Source: `ext/filter/{filter,logical_filters,sanitizing_filters}.c` in php-src.
Authors: Rasmus Lerdorf, Derick Rethans, Pierre-A. Joye, Ilia Alshanetsky and
others of The PHP Group and Contributors. The two email expressions are
Copyright (c) Michael Rushton 2009-2010, who permits redistribution with this
notice.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php below.

## json, pcre and file functions (PHP 8.6)

Files: `crates/interp/src/ext/json/`, `crates/interp/src/ext/pcre/`, and in
`crates/interp/src/ext/standard/file/` `csv.rs` (`php_fputcsv`) and `open.rs`
(the data: URL rules).

Source: `ext/json/{json_scanner.re,json_parser.y,json_encoder.c,json.c}`,
`ext/pcre/php_pcre.c`, `ext/standard/file.c` and `main/streams/memory.c` in
php-src.
Authors: Omar Kilani, Jakub Zelenka, Andrei Zmievski, Sara Golemon and others
of The PHP Group and Contributors.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php below.

## Reflection (PHP 8.6)

Files: `crates/interp/src/ext/reflection/to_string.php` (the `__toString`
formats), `export.rs` (constant expressions back to source text) and
`{attribute,class,constant,enum,function,other,parameter,property,type}.php`
(behaviour, checks and messages of the Reflection classes).

Source: `ext/reflection/php_reflection.c` and `Zend/zend_ast.c` in php-src.
Authors: Marcus Boerger, Timm Friebe, George Schlossnagle, Andrei Zmievski,
Johannes Schlueter, Bob Weinand, Dmitry Stogov and others.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php below.

## Array and math functions (PHP 8.6)

Files: `crates/interp/src/ext/standard/arrays/{compare,count,functional,keys,multisort,natural,pointer,random,range,search,setops,slice,sort,stack,zend_sort}.rs`
and `crates/interp/src/ext/standard/math/{base,basic,minmax,round,sum,rounding_mode}.*`.

Source: `ext/standard/array.c`, `math.c`, `strnatcmp.c`,
`Zend/zend_sort.c` in php-src.
Authors: Andi Gutmans, Zeev Suraski, Rasmus Lerdorf, Andrei Zmievski, Stig
Venaas, Jason Greene, Jim Winstead, Stig Sæther Bakken, Thies C. Arntzen, Saki
Takamachi, Pedro Melo, Sterling Hughes, Xinchen Hui, Go Kudo, Sammy Kaye
Powers, Tim Düsterhus and others.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php below.

### Natural order comparison (`arrays/natural.rs` and `strings/basic/natural.rs`, altered from the original)

```
strnatcmp.c -- Perform 'natural order' comparisons of strings in C.
Copyright (C) 2000 by Martin Pool <mbp@humbug.org.au>

This software is provided 'as-is', without any express or implied
warranty.  In no event will the authors be held liable for any damages
arising from the use of this software.

Permission is granted to anyone to use this software for any purpose,
including commercial applications, and to alter it and redistribute it
freely, subject to the following restrictions:

1. The origin of this software must not be misrepresented; you must not
   claim that you wrote the original software. If you use this software
   in a product, an acknowledgment in the product documentation would be
   appreciated but is not required.
2. Altered source versions must be plainly marked as such, and must not be
   misrepresented as being the original software.
3. This notice may not be removed or altered from any source distribution.
```

## Random numbers (PHP 8.6)

Files: `crates/interp/src/ext/random/`.

Source: `ext/random/` (`random.c`, `randomizer.c`, `gammasection.c` and the
`engine_*.c` files) and the shuffling and picking of `ext/standard/array.c`
and `string.c` in php-src.
Authors: Rasmus Lerdorf, Zeev Suraski, Pedro Melo, Sterling Hughes, Andi
Gutmans, Andrei Zmievski, Stig Venaas, Go Kudo, Sammy Kaye Powers, Tim
Düsterhus and others; the γ-section algorithm is Frédéric Goualard's.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php below.

### Mersenne Twister (`ext/random/mt19937.rs`)

```
The following mt19937 algorithms are based on a C++ class MTRand by
Richard J. Wagner. For more information see the web page at
http://www.math.sci.hiroshima-u.ac.jp/~m-mat/MT/VERSIONS/C-LANG/MersenneTwister.h

Mersenne Twister random number generator -- a C++ class MTRand
Based on code by Makoto Matsumoto, Takuji Nishimura, and Shawn Cokus
Richard J. Wagner  v1.0  15 May 2003  rjwagner@writeme.com

The Mersenne Twister is an algorithm for generating random numbers.  It
was designed with consideration of the flaws in various other generators.
The period, 2^19937-1, and the order of equidistribution, 623 dimensions,
are far greater.  The generator is also fast; it avoids multiplication and
division, and it benefits from caches and pipelines.  For more information
see the inventors' web page at http://www.math.sci.hiroshima-u.ac.jp/~m-mat/MT/emt.html

Reference
M. Matsumoto and T. Nishimura, "Mersenne Twister: A 623-Dimensionally
Equidistributed Uniform Pseudo-Random Number Generator", ACM Transactions on
Modeling and Computer Simulation, Vol. 8, No. 1, January 1998, pp 3-30.

Copyright (C) 1997 - 2002, Makoto Matsumoto and Takuji Nishimura,
Copyright (C) 2000 - 2003, Richard J. Wagner
All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions
are met:

1. Redistributions of source code must retain the above copyright
   notice, this list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright
   notice, this list of conditions and the following disclaimer in the
   documentation and/or other materials provided with the distribution.

3. The names of its contributors may not be used to endorse or promote
   products derived from this software without specific prior written
   permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL THE COPYRIGHT OWNER OR
CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF
LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING
NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS
SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

### libc++ quicksort (`arrays/zend_sort.rs`)

```
Copyright (c) 2009-2012 by the contributors listed at
http://llvm.org/svn/llvm-project/libcxx/trunk/CREDITS.TXT

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to
deal in the Software without restriction, including without limitation the
rights to use, copy, modify, merge, publish, distribute, sublicense, and/or
sell copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING
FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS
IN THE SOFTWARE.
```

## run-tests.php (PHP 8.6)

Files: `crates/phpt/src/{phpt_file,expect,ini,interpreter,run_test,test_env,scheduler}.rs`
(the section rules, the EXPECTF placeholder table, the default INI settings,
the environment and the order in which a test is run).

Source: `run-tests.php` in php-src.
Authors: Ilia Alshanetsky, Preston L. Bannister, Marcus Boerger, Derick
Rethans, Sander Roobol, Andrea Faulds (based on work by Stig Bakken and
Rasmus Lerdorf).
Licence: Modified BSD License (BSD-3-Clause).

```
Copyright © 1999–2026, The PHP Group and Contributors.
Copyright © 1999–2026, Zend Technologies Ltd., a subsidiary company of Perforce Software, Inc.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this
   list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright notice,
   this list of conditions and the following disclaimer in the documentation
   and/or other materials provided with the distribution.

3. Neither the name of the copyright holder nor the names of its
   contributors may be used to endorse or promote products derived from
   this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS"
AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE
FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR
SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER
CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY,
OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

## serialize, CSV, pack, sscanf, version and similarity functions (PHP 8.6)

Files under `crates/interp/src/ext/standard/`: `serialize.rs` and `serialize/`,
`strings/{csv,pack,similarity,sscanf,version}.rs` and
`strings/{pack,similarity,sscanf}/`.

Source: `ext/standard/{var.c,var_unserializer.re,file.c,pack.c,scanf.c,versioning.c,string.c,levenshtein.c,soundex.c,metaphone.c}`
in php-src.
Authors: The PHP Group and Contributors, among them Sascha Schumann, Chris
Schneider, Clayton Collie, Stig Sæther Bakken, Hartmut Holzgraefe, Bjørn Borud
and Thies C. Arntzen. Metaphone is based on CPAN's Text-Metaphone by Michael G.
Schwern.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php above.

`strings/sscanf.rs` and `strings/sscanf/` follow code that php-src took from
Tcl 8.3.0, which carries this notice:

```
This software is copyrighted by the Regents of the University of
California, Sun Microsystems, Inc., Scriptics Corporation,
and other parties.  The following terms apply to all files associated
with the software unless explicitly disclaimed in individual files.

The authors hereby grant permission to use, copy, modify, distribute,
and license this software and its documentation for any purpose, provided
that existing copyright notices are retained in all copies and that this
notice is included verbatim in any distributions. No written agreement,
license, or royalty fee is required for any of the authorized uses.
Modifications to this software may be copyrighted by their authors
and need not follow the licensing terms described here, provided that
the new terms are clearly indicated on the first page of each file where
they apply.

IN NO EVENT SHALL THE AUTHORS OR DISTRIBUTORS BE LIABLE TO ANY PARTY
FOR DIRECT, INDIRECT, SPECIAL, INCIDENTAL, OR CONSEQUENTIAL DAMAGES
ARISING OUT OF THE USE OF THIS SOFTWARE, ITS DOCUMENTATION, OR ANY
DERIVATIVES THEREOF, EVEN IF THE AUTHORS HAVE BEEN ADVISED OF THE
POSSIBILITY OF SUCH DAMAGE.

THE AUTHORS AND DISTRIBUTORS SPECIFICALLY DISCLAIM ANY WARRANTIES,
INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE, AND NON-INFRINGEMENT.  THIS SOFTWARE
IS PROVIDED ON AN "AS IS" BASIS, AND THE AUTHORS AND DISTRIBUTORS HAVE
NO OBLIGATION TO PROVIDE MAINTENANCE, SUPPORT, UPDATES, ENHANCEMENTS, OR
MODIFICATIONS.

GOVERNMENT USE: If you are acquiring this software on behalf of the
U.S. government, the Government shall have only "Restricted Rights"
in the software and related documentation as defined in the Federal
Acquisition Regulations (FARs) in Clause 52.227.19 (c) (2).  If you
are acquiring the software on behalf of the Department of Defense, the
software shall be classified as "Commercial Computer Software" and the
Government shall have only "Restricted Rights" as defined in Clause
252.227-7013 (c) (1) of DFARs.  Notwithstanding the foregoing, the
authors grant the U.S. Government and others acting in its behalf
permission to use and distribute the software in accordance with the
terms specified in this license.
```

## strip_tags, hebrev, printf and number_format (PHP 8.6)

Files under `crates/interp/src/ext/standard/strings/`: `basic/tags.rs`,
`basic/hebrew.rs`, `format/printf.rs` and `format/number.rs`.

Source in php-src: `ext/standard/{string.c,formatted_print.c,math.c}`.
Authors: The PHP Group and Contributors, among them Rasmus Lerdorf, Stig Sæther
Bakken, Zeev Suraski and Jim Winstead.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php above.

## HTML entity, coding, URL and hash functions (PHP 8.6)

Files under `crates/interp/src/ext/standard/strings/`: `html.rs`, `html/`,
`encoding.rs`, `encoding/`, `hashing.rs` and `hashing/`.

Source in php-src: `ext/standard/{html.c,html_tables/,base64.c,url.c,http.c,quot_print.c,uuencode.c,uniqid.c,string.c}`,
`ext/hash/{hash.c,hash_haval.c,hash_snefru.c,hash_tiger.c}` with their table
headers, and `main/php_variables.c`.
Authors: The PHP Group and Contributors, among them Rasmus Lerdorf, Jaakko
Hyvatti, Wez Furlong, Gustavo Lopes, Jim Winstead, Sara Golemon, Michael
Wallner, Ilia Alshanetsky, Zeev Suraski and Moriyoshi Koizumi.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php above.

The charset tables in `html/charset_tables.rs` come from the mapping files in
`ext/standard/html_tables/mappings`, Copyright (c) Unicode, Inc., which grants
the right to freely use the information in them in the creation of products
supporting the Unicode Standard.

MurmurHash3 (`hashing/checksums.rs`) is Austin Appleby's public domain algorithm.

## uriparser and lexbor

Files under `crates/uri/vendor/`, copied from php-src (`ext/uri/uriparser` and
`ext/lexbor`, with the patches PHP keeps there) and compiled by the
`blitz-uri` crate for the `uri` extension.

uriparser (`vendor/uriparser`): Copyright (C) 2007, Weijia Song, Sebastian
Pipping and others. BSD-3-Clause; the licence text is in
`vendor/uriparser/COPYING.BSD-3-Clause`.

lexbor (`vendor/lexbor`, the core, encoding, punycode, unicode, url and
ports/posix modules): Copyright 2018-2020 Alexander Borisov. Apache License
2.0; the licence and the notice are in `vendor/lexbor/LICENSE` and
`vendor/lexbor/NOTICE`.

## uri extension (PHP 8.6)

Files: `crates/interp/src/ext/uri/` and `crates/uri/shim/`.

Source: `ext/uri/php_uri.c`, `php_uri_common.c`, `uri_parser_rfc3986.c`,
`uri_parser_whatwg.c` and `php_uri.stub.php` in php-src.
Authors: Máté Kocsis, Tim Düsterhus and others.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php below.

## timelib (date and time library)

Files under `crates/interp/src/ext/date/timelib/`.

Ports of, and tables taken from, timelib as bundled with PHP 8.6
(`ext/date/lib`): `parse_date.re`, `parse_iso_intervals.re`, `tm2unixtime.c`,
`unixtime2tm.c`, `interval.c`, `dow.c`, `astro.c`, `timezonemap.h` and
`fallbackmap.h`. The astronomical algorithms in `astro.c` are from
"sunriset.c" by Paul Schlyter, released to the public domain.

The MIT License (MIT)

Copyright (c) 2015-2026 Derick Rethans
Copyright (c) 2017-2019,2021 MongoDB, Inc.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
THE SOFTWARE.

## Date extension (PHP 8.6)

Files under `crates/interp/src/ext/date/` outside `timelib/`.

Source in php-src: `ext/date/{php_date.c,php_date.stub.php,time_duration.c,time.stub.php}`.
Author: Derick Rethans.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php above.

## mbstring extension (PHP 8.6)

Files: `crates/interp/src/ext/mbstring/*.rs` (behaviour and messages; MIME
headers, encoding detection) and
`crates/interp/src/ext/mbstring/common_codepoints.txt` (copied).

Source: `ext/mbstring/mbstring.c`, `ext/mbstring/mb_gpc.c` and
`ext/mbstring/common_codepoints.txt` in php-src; the finding of a script's
encoding in `mod.rs` follows `Zend/zend_language_scanner.l`. The East Asian
sets of `code_page.rs` are those of the `encoding_rs` crate (the WHATWG
Encoding Standard), with the differences in `code_page_tables.rs` printed from
what PHP does.
Authors: Tsukada Takuya, Rui Hirokawa and others.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php above.

## iconv extension (PHP 8.6)

Files: `crates/interp/src/ext/iconv/*.rs`.

Source: `ext/iconv/iconv.c` in php-src.
Authors: Rui Hirokawa, Stig Bakken, Moriyoshi Koizumi.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php above.

## tokenizer extension (PHP 8.6)

Files: `crates/interp/src/ext/tokenizer/`.

Source: `Zend/zend_language_scanner.l`, `Zend/zend_highlight.c` (strip) and
`ext/tokenizer` in php-src.
Authors: Marcus Boerger, Nuno Lopes, Scott MacVicar, Andi Gutmans, Zeev Suraski,
Andrei Zmievski and others.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php above.

## http and https streams (PHP 8.6)

File: `crates/interp/src/ext/standard/file/http.rs`.

Source: `ext/standard/http_fopen_wrapper.c` in php-src.
Authors: Rasmus Lerdorf, Jim Winstead, Hartmut Holzgraefe, Wez Furlong, Sara
Golemon and others.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php above.

## ftp and ftps streams, get_meta_tags (PHP 8.6)

Files: `ftp.rs` and `meta_tags.rs` in `crates/interp/src/ext/standard/file`.

Source: `ext/standard/ftp_fopen_wrapper.c` and `ext/standard/file.c` in php-src.
Authors: Rasmus Lerdorf, Jim Winstead, Hartmut Holzgraefe, Sara Golemon and
others of The PHP Group and Contributors.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php above.

## Socket streams (PHP 8.6)

Files: `socket.rs`, `crypto.rs`, `select.rs` and `transport.rs` in
`crates/interp/src/ext/standard/file`.

Source: `main/streams/xp_socket.c`, `main/streams/transports.c`,
`main/network.c`, `ext/standard/fsock.c`, `ext/standard/streamsfuncs.c` and
`ext/openssl/xp_ssl.c` in php-src.
Authors: Wez Furlong, Sara Golemon, Hartmut Holzgraefe, Streams and Network
developers of the PHP project and others.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php above.

## Io\Poll

The classes and the waiting in `crates/interp/src/ext/standard/poll.rs` and
`poll.php`.

Source: `ext/standard/io_poll.c` and `main/poll` in php-src.
Authors: Jakub Zelenka and The PHP Group and Contributors.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php above.

## libxml2

The crate `crates/libxml` binds libxml2, which is linked dynamically from the
system and not distributed with this program. Licence: MIT.

## libxml, dom, xml and xmlwriter extensions (PHP 8.6)

Files: `crates/interp/src/ext/{libxml,dom,xml,xmlwriter}` and `crates/libxml`.

Behaviour, messages and the class declarations follow `ext/libxml`, `ext/dom`,
`ext/xml` and `ext/xmlwriter` in php-src. The parser setup and callbacks in
`crates/libxml/src/sax.rs` follow `ext/xml/compat.c`, and the error messages in
`ext/xml/errors.rs` are taken from it.
Authors: Christian Stocker, Rob Richards, Marcus Boerger, Sterling Hughes, Niels
Dossche, Pierre-Alain Joye and others.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php above.

## PDO and pdo_sqlite extensions (PHP 8.6)

Files: `crates/interp/src/ext/pdo/*.rs`, `crates/interp/src/ext/pdo/pdo.php` and
`crates/interp/src/ext/pdo_sqlite/*`.

Source: `ext/pdo/pdo.c`, `pdo_dbh.c`, `pdo_stmt.c`, `pdo_sqlstate.c` and
`ext/pdo_sqlite/pdo_sqlite.c`, `sqlite_driver.c`, `sqlite_statement.c` in
php-src.
Authors: Wez Furlong, Marcus Boerger, Sterling Hughes, Scott MacVicar, Sara
Golemon and others.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php above.

The SQLite library (public domain) is built in by the `libsqlite3-sys` crate
(MIT).

## MySQL: mysqlnd and pdo_mysql (PHP 8.6)

Files: `crates/interp/src/ext/mysqlnd/{charset,codec,infile}.rs`,
`crates/interp/src/ext/pdo_mysql/*` and `crates/interp/src/ext/pdo/sql_parser.rs`.

Source: `ext/mysqlnd/mysqlnd_charset.c`, `mysqlnd_loaddata.c`, `mysqlnd_ps_codec.c`,
`mysqlnd_wireprotocol.c`, `ext/pdo_mysql/mysql_driver.c`,
`mysql_statement.c`, `mysql_sql_parser.re` and `ext/pdo/pdo_sql_parser.re`
in php-src.
Authors: Andrey Hristov, Ulf Wendel, Georg Richter, George Schlossnagle, Wez
Furlong, Johannes Schlüter, Matteo Beccati and others.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php above.

## mysqli extension (PHP 8.6)

Files: `crates/interp/src/ext/mysqli/*`.

Source: `ext/mysqli/mysqli.c`, `mysqli_api.c`, `mysqli_nonapi.c`, `mysqli_prop.c`,
`mysqli_exception.c`, `mysqli_warning.c`, `mysqli_driver.c` and
`mysqli.stub.php` in php-src.
Authors: Zak Greant, Georg Richter, Andrey Hristov, Ulf Wendel and others.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php above.

## openssl extension (PHP 8.6)

Files: `crates/interp/src/ext/openssl/*`, `crates/interp/src/ext/standard/file/tls.rs`,
`tls_session.rs` and `crypto.rs` there, `crates/openssl/src/session.rs`
and the openssl constants in `crates/interp/src/stubs/constants.tsv`.

Source: `ext/openssl/openssl.c`, `openssl_backend_common.c`, `openssl_backend_v3.c`
and `xp_ssl.c` in php-src.
Authors: Stig Venaas, Wez Furlong, Sascha Kettler, Scott MacVicar, Eliot Lear,
Jakub Zelenka and others.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php above.

## SimpleXML extension (PHP 8.6)

Files: `crates/interp/src/ext/simplexml/*`.

Source: `ext/simplexml/simplexml.c` and `simplexml.stub.php` in php-src.
Authors: Sterling Hughes, Marcus Boerger, Rob Richards and others.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php above.

## getopt, headers and password hashing (PHP 8.6)

Files: `crates/interp/src/ext/standard/options.rs`, `head.rs`, `password.rs`.

Source: `ext/standard/basic_functions.c`, `ext/standard/head.c`,
`ext/standard/password.c`, `main/getopt.c` and `main/SAPI.c` in php-src.
`crates/interp/src/ext/standard/ini_file.rs` follows
`Zend/zend_ini_scanner.l` and `Zend/zend_ini_parser.y`.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php above.

## Sessions and the URL rewriter (PHP 8.6)

Files: `crates/interp/src/ext/session/`,
`crates/interp/src/ext/standard/url_rewriter.rs`.

Source: `ext/session/session.c`, `ext/session/mod_files.c`,
`ext/session/mod_user.c`, `ext/session/mod_user_class.c` and
`ext/standard/url_scanner_ex.re` in php-src. Licence: Modified BSD License
(BSD-3-Clause); copyright lines and licence text are those given under
run-tests.php above.

## Web requests and the web server (PHP 8.6)

Files: `crates/interp/src/web/input.rs`, `multipart.rs` and `response.rs`,
`crates/server/src/cli_server.rs`, `files.rs`, `http.rs`, `cgi.rs`, the `-S`
address in `crates/cli/src/main.rs`, the program as `php-cgi` in
`crates/cli/src/cgi.rs`, and the generated tables `mime.rs` and
`status.rs`.

Source: `main/SAPI.c`, `main/php_variables.c`, `main/rfc1867.c`,
`main/http_status_codes.h`, `sapi/cli/php_cli_server.c`,
`sapi/cli/mime_type_map.h` and `sapi/cgi/cgi_main.c` in php-src.
Authors: Rasmus Lerdorf, Zeev Suraski, Moriyoshi Koizumi, Jani Taskinen and
others.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php below.

## zlib extension (PHP 8.6)

Files: `crates/interp/src/ext/zlib/*`.
Ported from `ext/zlib/zlib.c`, `zlib_filter.c` and `zlib_fopen_wrapper.c` in
php-src 8.6.1, https://github.com/php/php-src.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php above.

## sqlite3 extension (PHP 8.6)

Files: `crates/interp/src/ext/sqlite3/*`.
Ported from `ext/sqlite3/sqlite3.c` in php-src 8.6.1,
https://github.com/php/php-src.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php above.

## curl extension (PHP 8.6)

Files: `crates/interp/src/ext/curl/*`.
Ported from `ext/curl/interface.c`, `multi.c`, `share.c` and `curl_file.c` in
php-src 8.6.1, https://github.com/php/php-src.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php above. libcurl (curl licence) is linked from
the system.

## bcmath extension (PHP 8.6)

`crates/interp/src/ext/bcmath` follows the argument rules, result scales and
messages of php-src `ext/bcmath/bcmath.c` (BSD-3-Clause, The PHP Group, Saki
Takamachi).

## calendar extension (PHP 8.6)

`crates/interp/src/ext/calendar` is ported from php-src `ext/calendar`
(BSD-3-Clause, The PHP Group, Shane Caraveo, Colin Viebrock, Hartmut
Holzgraefe, Wez Furlong). `days.rs` and `jewish.rs` hold conversions of Scott
E. Lee:

    Copyright 1993-1995, Scott E. Lee, all rights reserved.
    Permission granted to use, copy, modify, distribute and sell so long as
    the above copyright and this permission statement are retained in all
    copies.  THERE IS NO WARRANTY - USE AT YOUR OWN RISK.

## gmp extension (PHP 8.6)

`crates/interp/src/ext/gmp` follows the argument rules and messages of php-src
`ext/gmp/gmp.c` (BSD-3-Clause, The PHP Group, Stanislav Malyshev). Nothing of
libgmp is used; the arithmetic is on `num-bigint`.

## gd extension (PHP 8.6)

Files: `crates/interp/src/ext/gd/*`, `crates/gd/*`.
Ported from `ext/gd/gd.c` and `gd_compat.c` in php-src 8.6.1,
https://github.com/php/php-src.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php above. libgd (the GD licence, a permissive
licence of its own) is linked from the system; the declarations of its
functions and structures follow its `gd.h`.

## intl extension (PHP 8.6)

Files: `crates/interp/src/ext/intl/*`, `crates/intl/*`.
Ported from `ext/intl` in php-src 8.6.1, https://github.com/php/php-src, by
The PHP Group and Contributors.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php above. ICU (the Unicode licence) is linked
from the system; the declarations of its functions and structures follow its
headers.

## sodium extension (PHP 8.6)

Files: `crates/interp/src/ext/sodium/*`.
Ported from `ext/sodium/libsodium.c` and `sodium_pwhash.c` in php-src 8.6.1,
https://github.com/php/php-src, by Frank Denis.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php above. libsodium (ISC) is linked from the
system.

## zip extension (PHP 8.6)

Files: `crates/interp/src/ext/zip/*`.
The class, the streams and the `zip_` functions follow `ext/zip/php_zip.c` and
`ext/zip/zip_stream.c` in php-src 8.6.1, https://github.com/php/php-src.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php above. The archive format, its encryption
and what libzip does with them are written for blitz-core.

## posix extension (PHP 8.6)

Files: `crates/interp/src/ext/posix/*`.
The functions follow `ext/posix/posix.c` in php-src 8.6.1,
https://github.com/php/php-src (Modified BSD License, as above). The calls are
those of the system's C library through the `libc` crate (MIT or Apache-2.0).

## pcntl extension (PHP 8.6)

Files: `crates/interp/src/ext/pcntl/*` and `crates/pcntl`.
The functions follow `ext/pcntl/pcntl.c` and `php_signal.c` in php-src 8.6.1,
https://github.com/php/php-src (Modified BSD License, as above). The calls are
those of the system's C library through the `libc` crate (MIT or Apache-2.0).

## exif extension (PHP 8.6)

`crates/interp/src/ext/exif` is a close port of `ext/exif/exif.c`, including its
tables of tag names (`tags.tsv`). BSD-3-Clause, Copyright (c) The PHP Group and
Contributors.

## sockets extension (PHP 8.6)

`crates/interp/src/ext/sockets` follows `ext/sockets`, including its messages;
`constants.tsv` lists its constants. BSD-3-Clause, Copyright (c) The PHP Group
and Contributors.

## tidy extension (PHP 8.6)

`crates/interp/src/ext/tidy` follows `ext/tidy/tidy.c` of php-src 8.6.1,
including its messages. BSD-3-Clause, Copyright (c) The PHP Group and
Contributors. The numbers in `constants.tsv` are those of the enumerations of
libtidy 5.8.0's `include/tidyenum.h`
(https://github.com/htacg/tidy-html5, the HTML Tidy licence; Copyright (c)
1998-2017 World Wide Web Consortium, MIT, ERCIM and Keio University).
`crates/tidy` declares functions
of the system's libtidy (HTML Tidy, the licence of HTML Tidy, a permissive one
like zlib's), which is loaded when the program runs; nothing of it is included.

## xmlreader extension (PHP 8.6)

Files: `crates/interp/src/ext/xmlreader/*`.
The class follows `ext/xmlreader/php_xmlreader.c` in php-src 8.6.1,
https://github.com/php/php-src (Modified BSD License, as above). The reader is
that of the system's libxml2 (MIT), and the lines shown around a parser error
follow its `error.c`.

## fileinfo extension (PHP 8.6)

Files: `crates/interp/src/ext/fileinfo/mod.rs` and `text.rs`.
The functions follow `ext/fileinfo/fileinfo.c` in php-src 8.6.1,
https://github.com/php/php-src (Modified BSD License, as above). The rules for
text follow `ext/fileinfo/libmagic` (`encoding.c`, `ascmagic.c`), Copyright
(c) Ian F. Darwin 1986-1995 and Christos Zoulas and others, Redistribution and
use permitted under the two-clause licence in the headers of those files.
`cdf.rs` is ported from `cdf.c`, `cdf_time.c` and `readcdf.c` there,
Copyright (c) 2008, 2016 Christos Zoulas, under the same two-clause licence:

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are met:
1. Redistributions of source code must retain the above copyright notice, this
list of conditions and the following disclaimer. 2. Redistributions in binary
form must reproduce the above copyright notice, this list of conditions and the
following disclaimer in the documentation and/or other materials provided with
the distribution.

THIS SOFTWARE IS PROVIDED BY THE NETBSD FOUNDATION, INC. AND CONTRIBUTORS
``AS IS'' AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO,
THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE
ARE DISCLAIMED. IN NO EVENT SHALL THE FOUNDATION OR CONTRIBUTORS BE LIABLE FOR
ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES
(INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES;
LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON
ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS
SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

`text.rs` also follows `is_json.c`, Copyright (c) 2018 Christos Zoulas, and
`is_csv.c`, Copyright (c) 2019 Christos Zoulas, under the same two-clause
licence.

`magic/` is ported from `apprentice.c`, `softmagic.c`, `funcs.c`, `print.c` and
`ascmagic.c` there, Copyright (c) Ian F. Darwin 1986-1995 (maintained by
Christos Zoulas and others) and Copyright (c) Christos Zoulas 2003, under the
licence of those files:

```
Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions
are met:
1. Redistributions of source code must retain the above copyright
   notice immediately at the beginning of the file, without modification,
   this list of conditions, and the following disclaimer.
2. Redistributions in binary form must reproduce the above copyright
   notice, this list of conditions and the following disclaimer in the
   documentation and/or other materials provided with the distribution.

THIS SOFTWARE IS PROVIDED BY THE AUTHOR AND CONTRIBUTORS ``AS IS'' AND
ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE
ARE DISCLAIMED. IN NO EVENT SHALL THE AUTHOR OR CONTRIBUTORS BE LIABLE FOR
ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS
OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION)
HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT
LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY
OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF
SUCH DAMAGE.
```

## The Dom namespace (PHP 8.6)

Files: `crates/interp/src/ext/dom/modern/`. The class declarations
(`modern.php`, from `php_dom.stub.php`) and the serializing, inner and outer
markup, tree and document rules follow `ext/dom` in php-src 8.6.1,
https://github.com/php/php-src (`xml_serializer.c`, `html5_serializer.c`,
`inner_outer_html_mixin.c`, `parentnode/tree.c`, `xml_document.c`,
`html_document.c`, `document.c`, `domimplementation.c`), under the
Modified BSD License (BSD-3-Clause). The CSS selectors (`selectors.rs`) match
what PHP does with the Lexbor selector engine, Copyright Alexander Borisov, Apache-2.0, as adapted for
libxml2 by Nora Dossche (`ext/dom/lexbor/selectors-adapted`).

## dba (PHP 8.6)

Files: `crates/interp/src/ext/dba/*.rs`.

Source: `ext/dba/dba.c`, `ext/dba/dba_flatfile.c`,
`ext/dba/libflatfile/flatfile.c`, `ext/dba/dba_inifile.c`,
`ext/dba/libinifile/inifile.c`, `ext/dba/dba_cdb.c` and `ext/dba/libcdb` in
php-src.
Authors: Sascha Schumann, Marcus Boerger; the cdb format and code are after
D. J. Bernstein's cdb-0.75, which is in the public domain.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php below.

## Command line (PHP 8.6)

Files: `crates/cli/src/options.rs`, `crates/cli/src/main.rs` and
`crates/interp/src/command_line.rs`.

Source: `sapi/cli/php_cli.c` and `main/getopt.c` in php-src.
Authors: Edin Kadribasic, Marcus Boerger, Johannes Schlueter and others.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php below.

## System V IPC (PHP 8.6)

Files: `crates/interp/src/ext/{shmop,sysvshm,sysvmsg,sysvsem}/*.rs` and `ftok`
in `ext/standard/file/fs.rs`.

Source: `ext/shmop/shmop.c`, `ext/sysvshm`, `ext/sysvmsg/sysvmsg.c`,
`ext/sysvsem/sysvsem.c` and `ext/standard/ftok.c` in php-src.
Authors: Slava Poliakov, Ilia Alshanetsky, Christian Cartus, Wez Furlong,
Tom May, Gavin Sherry and others.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php below.

## gettext (PHP 8.6)

File: `crates/interp/src/ext/gettext/mod.rs`.

Source: `ext/gettext/gettext.c` in php-src.
Authors: Alex Plotnick and others.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php below.

## bz2 (PHP 8.6)

Files: `crates/interp/src/ext/bz2/*.rs`.

Source: `ext/bz2/bz2.c` and `bz2_filter.c` in php-src.
Authors: Sterling Hughes, Sara Golemon and others.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php below.

## ftp extension (PHP 8.6)

Files: `crates/interp/src/ext/ftp/*.rs`.

Source: `ext/ftp/ftp.c` and `ext/ftp/php_ftp.c` in php-src.
Authors: Andrew Skalski, Stefan Esser and others.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php below.

## Oniguruma

Built into the program for the `mbregex` feature from the sources in the
`onig_sys` crate (the crate itself: MIT, Copyright (c) 2015 Will Speak,
Ivan Ivashchenko and contributors).
Licence: BSD-2-Clause.

```
Copyright (c) 2002-2021  K.Kosako  <kkosako0@gmail.com>
All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions
are met:
1. Redistributions of source code must retain the above copyright
   notice, this list of conditions and the following disclaimer.
2. Redistributions in binary form must reproduce the above copyright
   notice, this list of conditions and the following disclaimer in the
   documentation and/or other materials provided with the distribution.

THIS SOFTWARE IS PROVIDED BY THE AUTHOR AND CONTRIBUTORS ``AS IS'' AND
ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE
ARE DISCLAIMED.  IN NO EVENT SHALL THE AUTHOR OR CONTRIBUTORS BE LIABLE
FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS
OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION)
HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT
LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY
OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF
SUCH DAMAGE.
```

## mbstring regular expressions (PHP 8.6)

Files: `crates/interp/src/ext/mbstring/regex.rs`.

Source: `ext/mbstring/php_mbregex.c` in php-src.
Authors: Tsukada Takuya and others of The PHP Group and Contributors.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php below.

## pdo_dblib driver (PHP 8.6)

Files: `crates/interp/src/ext/pdo_dblib/`.

Source: `ext/pdo_dblib` and `ext/pdo/pdo_sql_parser.re` in php-src.
Authors: Wez Furlong, Frank M. Kromann, George Schlossnagle and others of The
PHP Group and Contributors.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php below.

The driver calls FreeTDS's DB-Library, `libsybdb`
(<https://www.freetds.org>), which is under the GNU Library General Public
License, version 2 or later (LGPL). No part of it is in this program or its
source: it is only linked dynamically, loaded from the system while the program
runs.

## pdo_pgsql driver (PHP 8.6)

Files: `crates/interp/src/ext/pdo_pgsql/`, the PostgreSQL parts of
`crates/interp/src/ext/pdo/sql_parser.rs`.

Source: `ext/pdo_pgsql` and `ext/pdo` in php-src.
Authors: Edin Kadribasic, Ilia Alshanetsky, George Schlossnagle, Wez Furlong
and others of The PHP Group and Contributors.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php below.

## pdo_firebird driver (PHP 8.6)

Files: `crates/interp/src/ext/pdo_firebird/`.

Source: `ext/pdo_firebird` in php-src.
Authors: Ard Biesheuvel and others of The PHP Group and Contributors.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php below.

The Firebird client library (libfbclient), which the Firebird project releases
under the Initial Developer's Public License
(<https://firebirdsql.org/en/licensing/>), is only linked dynamically: `crates/firebird`
loads the machine's own copy at run time. No part of it is in this program's
source or binary.

## pgsql extension (PHP 8.6)

Files: `crates/interp/src/ext/pgsql/`, and in `crates/pq/src/lib.rs` what
`socket_poll` and `change_password` do without libpq 17.

Source: `ext/pgsql` in php-src.
Authors: Zeev Suraski, Jouni Ahto, Yasuo Ohgaki, Chris Kings-Lynne and others of
The PHP Group and Contributors.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php below.

## ldap extension (PHP 8.6)

Files: `crates/interp/src/ext/ldap/`, and the order of the calls in
`crates/ldap/`.

Source: `ext/ldap` in php-src.
Authors: Amitay Isaacs, Eric Warnke, Jani Taskinen and others of The PHP Group
and Contributors.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php below.

OpenLDAP's libldap (OpenLDAP Public License) is loaded at run time through
`crates/ldap`.

## readline extension (PHP 8.6)

Files: `crates/interp/src/ext/readline/`.

Source: `ext/readline` in php-src.
Authors: Thies C. Arntzen and others of The PHP Group and Contributors; the
interactive shell (`shell.rs`, from `readline_cli.c`) Marcus Boerger and
Johannes Schlueter.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php below.

libedit (BSD-3-Clause) is linked dynamically through `crates/edit`.

## xsl extension (PHP 8.6)

Files: `crates/interp/src/ext/xsl/`, `crates/libxml/src/xslt.rs`.

Source: `ext/xsl` in php-src.
Authors: Christian Stocker, Rob Richards and others of The PHP Group and
Contributors.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php below.

## soap extension (PHP 8.6)

Files: crates/interp/src/ext/soap/
Source: https://github.com/php/php-src, ext/soap
Authors: Brad Lafountain, Shane Caraveo, Dmitry Stogov
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php below.

## enchant extension (PHP 8.6)

Files: `crates/interp/src/ext/enchant/`.
Source: `ext/enchant` in php-src.
Authors: Pierre-Alain Joye, Ilia Alshanetsky.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php below.

## Printing of syntax trees, SPL classes and others (PHP 8.6)

Files, each with its source in php-src:

- `crates/syntax/src/unparse.rs`: `Zend/zend_ast.c` (Dmitry Stogov and others).
- `crates/interp/src/ext/spl/array_object.rs`: `ext/spl/spl_array.c` (Marcus
  Boerger).
- `crates/interp/src/ext/spl/fixed_array.php`: `ext/spl/spl_fixedarray.c`.
- `crates/interp/src/ext/spl/more.php`: `ext/spl/spl_iterators.c` (Marcus
  Boerger, Etienne Kneuss).
- `crates/interp/src/ext/spl/object_storage.php`: `ext/spl/spl_observer.c` (Marcus
  Boerger, Etienne Kneuss).
- `crates/phpt/src/cgi.rs` and `redirect.rs`: `run-tests.php` (authors as under
  run-tests.php).
- `crates/interp/src/class/incomplete.rs`: `ext/standard/incomplete_class.c`.
- `crates/interp/src/ext/mysqlnd/tls.rs`: `ext/mysqlnd/mysqlnd_vio.c` (Andrey
  Hristov, Ulf Wendel) and `mysqlnd_commands.c`.
- `crates/interp/src/stubs/constants.tsv`, `constant-groups.tsv` and
  `deprecated.tsv`: the `*.stub.php` files.

Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php above.

## Further files that follow php-src (PHP 8.6)

Files, each with its source in php-src:

- `crates/interp/src/ext/core/classes.rs`: `Zend/zend_closures.c` (Christian Seiler).
- `crates/interp/src/ext/core/functions.rs`: `ext/standard/array.c`.
- `crates/interp/src/ext/mysqlnd/auth.rs`: `ext/mysqlnd/mysqlnd_auth.c` and `mysqlnd_wireprotocol.c` (Andrey Hristov).
- `crates/interp/src/ext/mysqlnd/mod.rs`: `ext/mysqlnd` (Andrey Hristov).
- `crates/interp/src/ext/mysqlnd/packet.rs`: `ext/mysqlnd/mysqlnd_wireprotocol.c` (Andrey Hristov).
- `crates/interp/src/ext/exif/ifd.rs`: `ext/exif/exif.c`.
- `crates/interp/src/ext/exif/scan.rs`: `ext/exif/exif.c`.
- `crates/interp/src/ext/exif/thumbnail.rs`: `ext/exif/exif.c`.
- `crates/interp/src/ext/exif/text.rs`: `ext/exif/exif.c`.
- `crates/interp/src/ext/exif/info.rs`: `ext/exif/exif.c`.
- `crates/interp/src/ext/ldap/controls.rs`: `ext/ldap/ldap.c`.
- `crates/interp/src/ext/ldap/write.rs`: `ext/ldap/ldap.c`.
- `crates/interp/src/ext/gd/file.rs`: `ext/gd/gd.c`.
- `crates/interp/src/ext/mbstring/kana.rs`: `ext/mbstring/mbstring.c`.
- `crates/interp/src/ext/mbstring/case.rs`: `ext/mbstring/php_unicode.c` (Wez Furlong).
- `crates/interp/src/ext/dom/node.rs`: `ext/dom/node.c`.
- `crates/interp/src/ext/dom/element.rs`: `ext/dom/element.c` and `php_dom.c`.
- `crates/interp/src/ext/standard/strings/trim_pad/wrap.rs`: `ext/standard/string.c`.
- `crates/interp/src/ext/standard/strings/common.rs`: `ext/standard/string.c`.
- `crates/interp/src/ext/standard/strings/basic/words.rs`: `ext/standard/string.c`.
- `crates/interp/src/ext/standard/strings/basic/escape.rs`: `ext/standard/string.c`.
- `crates/interp/src/ext/standard/file/process.rs`: `ext/standard/exec.c`.
- `crates/interp/src/ext/snmp/query.rs`: `ext/snmp/snmp.c`.
- `crates/interp/src/class/inherit.rs`: `Zend/zend_inheritance.c`.
- `crates/interp/src/class/traits.rs`: `Zend/zend_inheritance.c`.
- `crates/interp/src/class/property.rs`: `Zend/zend_object_handlers.c`.
- `crates/interp/src/ext/standard/mail.rs`: `ext/standard/mail.c` (Rasmus Lerdorf).
- `crates/runtime/src/float.rs`: `Zend/zend_strtod.c`, `Zend/zend_smart_str.c`.
- `crates/runtime/src/compare.rs`: `Zend/zend_operators.c`.
- `crates/interp/src/ops.rs`: `Zend/zend_operators.c`.
- `crates/interp/src/exceptions.rs`: `Zend/zend_exceptions.c`, `Zend/zend_smart_str.c`.
- `crates/interp/src/call/partial.rs`: `Zend/zend_partial.c`.
- `crates/interp/src/errors.rs`: `main/main.c`.
- `crates/compiler/src/lower/calls.rs`: `Zend/zend_compile.c`.
- `crates/compiler/src/emit.rs`: `Zend/zend_compile.c`.
- `crates/compiler/src/lower/exceptions.rs`: `Zend/zend_compile.c`.
- `crates/cli/src/main.rs`: `sapi/cli/php_cli.c`.
- `crates/interp/src/ext/standard/file/contents.rs`: `ext/standard/file.c`.
- `crates/interp/src/ext/standard/file/dir.rs`: `ext/standard/dir.c`.
- `crates/interp/src/ext/standard/file/directory.php`: `ext/standard/dir.c`.
- `crates/interp/src/ext/standard/file/filter.php`: `ext/standard/user_filters.c`.
- `crates/interp/src/ext/standard/file/fs.rs`: `ext/standard/file.c`, `ext/standard/filestat.c`, `ext/standard/link.c`, `main/streams/plain_wrapper.c`.
- `crates/interp/src/ext/standard/file/glob.rs`: `ext/standard/dir.c`, `ext/standard/file.c`, `main/streams/glob_wrapper.c`.
- `crates/interp/src/ext/standard/file/handle.rs`: `ext/standard/file.c`, `ext/standard/streamsfuncs.c`.
- `crates/interp/src/ext/standard/file/open.rs`: `ext/standard/php_fopen_wrapper.c`, `main/streams/memory.c`.
- `crates/interp/src/ext/standard/file/path.rs`: `ext/standard/string.c`, `Zend/zend_compile.c`.
- `crates/interp/src/ext/standard/file/stat.rs`: `ext/standard/filestat.c`.
- `crates/interp/src/ext/standard/strings/sscanf/format.rs`: `ext/standard/scanf.c`.
- `crates/interp/src/ext/standard/strings/sscanf/number.rs`: `ext/standard/scanf.c`.
- `crates/interp/src/ext/standard/strings/pack/codes.rs`: `ext/standard/pack.c`.
- `crates/interp/src/ext/standard/strings/pack/unpack.rs`: `ext/standard/pack.c`.
- `crates/interp/src/ext/standard/strings/format/printf/float_text.rs`: `ext/standard/formatted_print.c`.
- `crates/interp/src/ext/standard/serialize/write.rs`: `ext/standard/var.c`.
- `crates/interp/src/ext/standard/serialize/write_object.rs`: `ext/standard/var.c`.
- `crates/interp/src/ext/standard/serialize/shared.rs`: `ext/standard/var.c`.
- `crates/interp/src/ext/standard/serialize/read.rs`: `ext/standard/var_unserializer.re`, `ext/standard/var.c`.
- `crates/interp/src/ext/standard/serialize/read_object.rs`: `ext/standard/var_unserializer.re`, `ext/standard/var.c`.
- `crates/interp/src/ext/standard/var.rs`: `ext/standard/var.c`, `Zend/zend.c`.
- `crates/interp/src/ext/standard/assert.rs`: `ext/standard/assert.c`.
- `crates/interp/src/ext/standard/net.rs`: `ext/standard/net.c`.
- `crates/interp/src/ext/standard/output.rs`: `main/output.c`.
- `crates/interp/src/ext/standard/system.rs`: `main/php_syslog.c`.
- `crates/interp/src/ext/standard/arrays/count.rs`: `ext/standard/array.c`.
- `crates/interp/src/ext/standard/strings/trim_pad.rs`: `ext/standard/string.c`.
- `crates/interp/src/ext/standard/strings/search.rs`: `ext/standard/string.c`.
- `crates/interp/src/ext/standard/strings/split_join.rs`: `ext/standard/string.c`.
- `crates/interp/src/ext/standard/strings/basic.rs`: `ext/standard/string.c`.
- `crates/interp/src/ext/standard/strings/basic/compare.rs`: `ext/standard/string.c`.
- `crates/interp/src/ext/standard/strings/basic/locale.rs`: `ext/standard/string.c`.
- `crates/interp/src/ext/standard/strings/hashing/algorithms.rs`: `ext/hash/hash.c`.
- `crates/interp/src/ext/standard/strings/hashing/context.rs`: `ext/hash/hash.c`.
- `crates/interp/src/ext/reflection/types.rs`: `Zend/zend_compile.c`, `ext/reflection/php_reflection.c`.
- `crates/interp/src/ext/reflection/members.rs`: `ext/reflection/php_reflection.c`.
- `crates/interp/src/ext/reflection/reflector.php`: `ext/reflection/php_reflection.c`.
- `crates/interp/src/ext/openssl/cipher.rs`: `ext/openssl/openssl.c`, `ext/openssl/openssl_backend_common.c`.
- `crates/interp/src/ext/openssl/sign.rs`: `ext/openssl/openssl.c`.
- `crates/interp/src/ext/openssl/spki.rs`: `ext/openssl/openssl.c`.
- `crates/interp/src/ext/openssl/config.rs`: `ext/openssl/openssl_backend_common.c`.
- `crates/interp/src/ext/openssl/csr.rs`: `ext/openssl/openssl.c`, `ext/openssl/openssl_backend_common.c`.
- `crates/interp/src/ext/openssl/key.rs`: `ext/openssl/openssl.c`, `ext/openssl/openssl_backend_v3.c`, `ext/openssl/openssl_backend_common.c`.
- `crates/interp/src/ext/openssl/x509.rs`: `ext/openssl/openssl.c`, `ext/openssl/openssl_backend_common.c`.
- `crates/interp/src/ext/openssl/pkcs.rs`: `ext/openssl/openssl.c`.
- `crates/openssl/src/x509.rs`: `ext/openssl/openssl_backend_common.c`, `ext/openssl/xp_ssl.c`.
- `crates/openssl/src/session.rs`: `ext/openssl/xp_ssl.c`.
- `crates/openssl/src/spki.rs`: `ext/openssl/openssl.c`.
- `crates/openssl/src/cms.rs`: `ext/openssl/openssl.c`.
- `crates/interp/src/ext/pcre/pattern.rs`: `ext/pcre/php_pcre.c`.
- `crates/interp/src/ext/pcre/matching.rs`: `ext/pcre/php_pcre.c`.
- `crates/interp/src/ext/pcre/groups.rs`: `ext/pcre/php_pcre.c`.
- `crates/interp/src/ext/pcre/replace.rs`: `ext/pcre/php_pcre.c`.
- `crates/interp/src/ext/pcre/split.rs`: `ext/pcre/php_pcre.c`.
- `crates/interp/src/ext/pcre/error.rs`: `ext/pcre/php_pcre.c`.
- `crates/interp/src/ext/sockets/open.rs`: `ext/sockets/sockets.c`.
- `crates/interp/src/ext/sockets/transfer.rs`: `ext/sockets/sockets.c`.
- `crates/interp/src/ext/sockets/select.rs`: `ext/sockets/sockets.c`.
- `crates/interp/src/ext/sockets/stream.rs`: `ext/sockets/sockets.c`.
- `crates/interp/src/ext/sockets/info.rs`: `ext/sockets/sockets.c`.
- `crates/interp/src/ext/sockets/options.rs`: `ext/sockets/sockets.c`, `ext/sockets/conversions.c`.
- `crates/interp/src/ext/sqlite3/database.rs`: `ext/sqlite3/sqlite3.c`.
- `crates/interp/src/ext/sqlite3/statement.rs`: `ext/sqlite3/sqlite3.c`.
- `crates/interp/src/ext/sqlite3/host.rs`: `ext/sqlite3/sqlite3.c`.
- `crates/interp/src/ext/zlib/codec.rs`: `ext/zlib/zlib.c`.
- `crates/interp/src/ext/zlib/context.rs`: `ext/zlib/zlib.c`.
- `crates/interp/src/ext/xml/events.rs`: `ext/xml/xml.c`, `ext/xml/compat.c`.
- `crates/interp/src/ext/xml/handlers.rs`: `ext/xml/xml.c`.
- `crates/interp/src/ext/xml/structure.rs`: `ext/xml/xml.c`.
- `crates/interp/src/ext/xmlreader/open.rs`: `ext/xmlreader/php_xmlreader.c`.
- `crates/interp/src/ext/xmlreader/properties.rs`: `ext/xmlreader/php_xmlreader.c`.
- `crates/interp/src/ext/xmlwriter/mod.rs`: `ext/xmlwriter/php_xmlwriter.c`.
- `crates/interp/src/ext/xmlwriter/operations.rs`: `ext/xmlwriter/php_xmlwriter.c`.
- `crates/interp/src/ext/gd/color.rs`: `ext/gd/gd.c`.
- `crates/interp/src/ext/gd/draw.rs`: `ext/gd/gd.c`.
- `crates/interp/src/ext/gd/filter.rs`: `ext/gd/gd.c`.
- `crates/interp/src/ext/gd/image.rs`: `ext/gd/gd.c`.
- `crates/interp/src/ext/gd/transform.rs`: `ext/gd/gd.c`.
- `crates/interp/src/ext/ldap/entries.rs`: `ext/ldap/ldap.c`.
- `crates/interp/src/ext/ldap/options.rs`: `ext/ldap/ldap.c`.
- `crates/interp/src/ext/ldap/search.rs`: `ext/ldap/ldap.c`.
- `crates/interp/src/ext/dom/callbacks.rs`: `ext/dom/xpath_callbacks.c`.
- `crates/interp/src/ext/dom/chardata.rs`: `ext/dom/characterdata.c`, `ext/dom/text.c`, `ext/dom/attr.c`, `ext/dom/processinginstruction.c`.
- `crates/interp/src/ext/dom/document.rs`: `ext/dom/document.c`.
- `crates/interp/src/ext/dom/mutation.rs`: `ext/dom/node.c`, `ext/dom/parentnode/tree.c`.
- `crates/interp/src/ext/dom/properties.rs`: `ext/dom/node.c`.
- `crates/interp/src/ext/dom/xpath.rs`: `ext/dom/xpath.c`.
- `crates/interp/src/ext/dom/modern/chardata.rs`: `ext/dom/characterdata.c`, `ext/dom/element.c`.
- `crates/interp/src/ext/dom/modern/element.rs`: `ext/dom/element.c`, `ext/dom/token_list.c`.
- `crates/interp/src/ext/dom/modern/properties.rs`: `ext/dom/html_document.c`, `ext/dom/node.c`.
- `crates/interp/src/ext/snmp/session.rs`: `ext/snmp/snmp.c`.
- `crates/interp/src/ext/snmp/value.rs`: `ext/snmp/snmp.c`.
- `crates/interp/src/ext/snmp/options.rs`: `ext/snmp/snmp.c`.
- `crates/interp/src/ext/snmp/object.rs`: `ext/snmp/snmp.c`.
- `crates/libxml/src/c14n.rs`: `ext/dom/namespace_compat.c`, `ext/dom/node.c`.
- `crates/libxml/src/xslt.rs`: `ext/xsl/xsltprocessor.c`.

Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php above.

## Other authors' code within php-src

Parts of the ported files come to php-src from elsewhere and keep their own
notices.

### uuencode (`crates/interp/src/ext/standard/strings/encoding/mail.rs`)

From `ext/standard/uuencode.c`.

```
Portions of this code are based on Berkeley's uuencode/uudecode
implementation.

Copyright (c) 1983, 1993
 The Regents of the University of California.  All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions
are met:
1. Redistributions of source code must retain the above copyright
   notice, this list of conditions and the following disclaimer.
2. Redistributions in binary form must reproduce the above copyright
   notice, this list of conditions and the following disclaimer in the
   documentation and/or other materials provided with the distribution.
3. All advertising materials mentioning features or use of this software
   must display the following acknowledgement:
 This product includes software developed by the University of
 California, Berkeley and its contributors.
4. Neither the name of the University nor the names of its contributors
   may be used to endorse or promote products derived from this software
   without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE REGENTS AND CONTRIBUTORS ``AS IS'' AND
ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE
ARE DISCLAIMED.  IN NO EVENT SHALL THE REGENTS OR CONTRIBUTORS BE LIABLE
FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS
OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION)
HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT
LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY
OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF
SUCH DAMAGE.
```

### Octal fields of tar archives (`crates/interp/src/ext/phar/tar.rs`)

From `ext/phar/tar.c`, adapted from `format_octal()` in libarchive.

```
Copyright (c) 2003-2009 Tim Kientzle
All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions
are met:
1. Redistributions of source code must retain the above copyright
   notice, this list of conditions and the following disclaimer.
2. Redistributions in binary form must reproduce the above copyright
   notice, this list of conditions and the following disclaimer in the
   documentation and/or other materials provided with the distribution.

THIS SOFTWARE IS PROVIDED BY THE AUTHOR(S) ``AS IS'' AND ANY EXPRESS OR
IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES
OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED.
IN NO EVENT SHALL THE AUTHOR(S) BE LIABLE FOR ANY DIRECT, INDIRECT,
INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT
NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF
THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

### DOS times in zip archives (`crates/interp/src/ext/phar/zip.rs`)

From `ext/phar/zip.c`, extracted from libzip.

```
zip_dirent.c -- read directory entry (local or central), clean dirent
Copyright (C) 1999, 2003, 2004, 2005 Dieter Baron and Thomas Klausner

This function is part of libzip, a library to manipulate ZIP archives.
The authors can be contacted at <nih@giga.or.at>

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions
are met:
1. Redistributions of source code must retain the above copyright
   notice, this list of conditions and the following disclaimer.
2. Redistributions in binary form must reproduce the above copyright
   notice, this list of conditions and the following disclaimer in
   the documentation and/or other materials provided with the
   distribution.
3. The names of the authors may not be used to endorse or promote
   products derived from this software without specific prior
   written permission.

THIS SOFTWARE IS PROVIDED BY THE AUTHORS ``AS IS'' AND ANY EXPRESS
OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED
WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE
ARE DISCLAIMED.  IN NO EVENT SHALL THE AUTHORS BE LIABLE FOR ANY
DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE
GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS
INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER
IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR
OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN
IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

### Uploads (`crates/interp/src/web/multipart.rs`)

`main/rfc1867.c` carries this line: This product includes software developed by
the Apache Group for use in the Apache HTTP server project
(http://www.apache.org/).

### Case mapping (`crates/interp/src/ext/mbstring/case.rs`)

`ext/mbstring/php_unicode.c` carries this notice:

```
Based on code from ucdata-2.5, which has the following Copyright:

Copyright 2001 Computing Research Labs, New Mexico State University

Permission is hereby granted, free of charge, to any person obtaining a
copy of this software and associated documentation files (the "Software"),
to deal in the Software without restriction, including without limitation
the rights to use, copy, modify, merge, publish, distribute, sublicense,
and/or sell copies of the Software, and to permit persons to whom the
Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.
```

### Easter (`crates/interp/src/ext/calendar/mod.rs`)

`ext/calendar/easter.c` is based on code by Simon Kershaw.

### Random engines (`crates/interp/src/ext/random/engine.rs`)

PCG is based on code from Melissa O'Neill, xoshiro256** on code from David
Blackman and Sebastiano Vigna.

### Float formatting (`crates/runtime/src/float.rs`)

Follows `zend_gcvt`, in `Zend/zend_strtod.c`, which carries this notice:

```
The author of this software is David M. Gay.

Copyright (c) 1991, 2000, 2001 by Lucent Technologies.

Permission to use, copy, modify, and distribute this software for any
purpose without fee is hereby granted, provided that this entire notice
is included in all copies of any software which is or includes a copy
or modification of this software and in all copies of the supporting
documentation for such software.

THIS SOFTWARE IS BEING PROVIDED "AS IS", WITHOUT ANY EXPRESS OR IMPLIED
WARRANTY.  IN PARTICULAR, NEITHER THE AUTHOR NOR LUCENT MAKES ANY
REPRESENTATION OR WARRANTY OF ANY KIND CONCERNING THE MERCHANTABILITY
OF THIS SOFTWARE OR ITS FITNESS FOR ANY PARTICULAR PURPOSE.
```

## Unicode data

The tables in `crates/interp/src/ext/mbstring/byte_tables.rs` and
`case_tables.rs` and `code_page_tables.rs` are printed from what PHP does, and hold data of the Unicode
Character Database and of Unicode's character mappings.

```
UNICODE LICENSE V3

COPYRIGHT AND PERMISSION NOTICE

Copyright © 1991-2025 Unicode, Inc.

NOTICE TO USER: Carefully read the following legal agreement. BY
DOWNLOADING, INSTALLING, COPYING OR OTHERWISE USING DATA FILES, AND/OR
SOFTWARE, YOU UNEQUIVOCALLY ACCEPT, AND AGREE TO BE BOUND BY, ALL OF THE
TERMS AND CONDITIONS OF THIS AGREEMENT. IF YOU DO NOT AGREE, DO NOT
DOWNLOAD, INSTALL, COPY, DISTRIBUTE OR USE THE DATA FILES OR SOFTWARE.

Permission is hereby granted, free of charge, to any person obtaining a
copy of data files and any associated documentation (the "Data Files") or
software and any associated documentation (the "Software") to deal in the
Data Files or Software without restriction, including without limitation
the rights to use, copy, modify, merge, publish, distribute, and/or sell
copies of the Data Files or Software, and to permit persons to whom the
Data Files or Software are furnished to do so, provided that either (a)
this copyright and permission notice appear with all copies of the Data
Files or Software, or (b) this copyright and permission notice appear in
associated Documentation.

THE DATA FILES AND SOFTWARE ARE PROVIDED "AS IS", WITHOUT WARRANTY OF ANY
KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT OF
THIRD PARTY RIGHTS.

IN NO EVENT SHALL THE COPYRIGHT HOLDER OR HOLDERS INCLUDED IN THIS NOTICE
BE LIABLE FOR ANY CLAIM, OR ANY SPECIAL INDIRECT OR CONSEQUENTIAL DAMAGES,
OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS,
WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION,
ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THE DATA
FILES OR SOFTWARE.

Except as contained in this notice, the name of a copyright holder shall
not be used in advertising or otherwise to promote the sale, use or other
dealings in these Data Files or Software without prior written
authorization of the copyright holder.
```

## Time zone list

File: `crates/interp/src/ext/date/zone.tab`.

Source: `zone.tab` of the IANA time zone database (release 2026f).
Licence: public domain, as the file itself says.

## Libraries

Crates the program depends on, and their licences.

| Crate | Licence |
| --- | --- |
| cc (build only) | MIT or Apache-2.0 |
| mago-allocator, mago-database, mago-span, mago-syntax, mago-syntax-core | MIT or Apache-2.0 |
| flate2, getrandom, indexmap, regex-automata | MIT or Apache-2.0 |
| aes, hmac, pbkdf2 | MIT or Apache-2.0 |
| gost94, md-5, md2, md4, ripemd, sha1, sha2, sha3, whirlpool | MIT or Apache-2.0 |
| generator, foreign-types | MIT or Apache-2.0 |
| html5ever | MIT or Apache-2.0 |
| encoding_rs | (Apache-2.0 or MIT) and BSD-3-Clause |
| jiff, pcre2, pcre2-sys | Unlicense or MIT |
| libm, openssl-sys, libsqlite3-sys | MIT |
| rustix | Apache-2.0 with LLVM exception, Apache-2.0 or MIT |
| command-fds, openssl | Apache-2.0 |
| dns-lookup | MIT or Apache-2.0 |
| openssl-src | MIT or Apache-2.0 |
| xxhash-rust | BSL-1.0 |
| argon2, blowfish, httparse, libc, num-bigint | MIT or Apache-2.0 |
| bcrypt, pwhash | MIT |
| bzip2 | MIT or Apache-2.0 |
| onig_sys | MIT |
| libbz2-rs-sys | bzip2-1.0.6 |

C libraries: OpenSSL 3 (Apache-2.0, built from source by openssl-src), zlib
(zlib licence), the system's libsodium (ISC), the message catalogues of the
system's glibc (LGPL-2.1, dynamically linked), PCRE2 (BSD-3-Clause), the system's libxml2 (MIT), and libxslt with libexslt
(MIT, the system's, dynamically linked), and the system's libpq (PostgreSQL
License, dynamically linked). The Firebird client library (Initial
Developer's Public License) is loaded at run time where it is installed.
Oniguruma (BSD-2-Clause, see above).

## opcache extension (PHP 8.6)

Files: `crates/interp/src/ext/opcache/mod.rs` (the answers, directives and
defaults of a disabled accelerator) and
`crates/interp/src/machine/preload.rs` (`opcache.preload`).
Source: `ext/opcache/zend_accelerator_module.c` and
`ext/opcache/ZendAccelerator.c` in php-src.
Authors: Andi Gutmans, Zeev Suraski, Stanislav Malyshev and others.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php above.

## zend_test (PHP 8.6)

Files: `crates/interp/src/ext/zend_test/`.

Source: `ext/zend_test` in php-src.
Authors: The PHP Group and Contributors.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php above.

## ffi extension (PHP 8.6)

Files: `crates/interp/src/ext/ffi/*`, `crates/ffi`.
Behaviour, messages, type rules and type names follow `ext/ffi/ffi.c`,
`ffi.g` and `ffi.stub.php` in php-src (BSD-3-Clause, The PHP Group and
Contributors); the licence text and copyright are those given under
run-tests.php above. libffi (MIT) is linked dynamically through `crates/ffi`.

## unixODBC

The `odbc` and `PDO_ODBC` extensions use the driver manager of unixODBC,
`libodbc.so.2`, which is licensed under the GNU Lesser General Public License
(LGPL 2.1 or later). It is not part of this program and is not linked into it:
it is loaded at run time where it is installed. Database drivers are loaded by
unixODBC and have licences of their own.

## PDO_ODBC driver (PHP 8.6)

Files: `crates/interp/src/ext/pdo_odbc/`.

Source: `ext/pdo_odbc` in php-src.
Authors: Wez Furlong.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php above.

## odbc extension (PHP 8.6)

Files: `crates/interp/src/ext/odbc/`, `crates/odbc/src/connstr.rs`.

Source: `ext/odbc` and `main/php_odbc_utils.c` in php-src.
Authors: Stig Sæther Bakken, Andreas Karajannis, Frank M. Kromann, Daniel R.
Kalowsky, Calvin Buckley and others.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php above.

## snmp extension (PHP 8.6)

Files: `crates/interp/src/ext/snmp/`; `crates/netsnmp` declares the parts of
net-snmp it uses.

Source: `ext/snmp/snmp.c` and `snmp.stub.php` in php-src.
Authors: Rasmus Lerdorf, Mike Jackson, Steven Lawrance, Harrie Hazewinkel,
Johann Hanne, Boris Lytockin and others.
Licence: Modified BSD License (BSD-3-Clause); copyright lines and licence text
are those given under run-tests.php above.

The extension loads net-snmp (BSD licences, http://www.net-snmp.org) as the
program runs; none of it is part of this program.

libenchant-2 (LGPL-2.1 or later) is not linked: it is opened as the program
runs, if the machine has it.
