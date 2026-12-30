# BlitzVM Community Edition

A PHP 8.6.1 interpreter written in Rust, made to be read. It has a parser, a
compiler to register bytecode, one virtual machine that runs it, and PHP's
extensions, built into one program called `blitz-core`.

It is free software under the MIT licence.

## Downloads

What is in this repository:

| | what it is | licence |
|---|---|---|
| the source code | the Community Edition, an engine written to be read. Build it as described in this README | MIT, see LICENSE |

To run an application, take BlitzVM: https://blitzvm.com/docs/install/ has the steps. The files that GitHub names "Source code" beside each release contain the Community Edition.

Reports for both go to the [issues](https://github.com/blitzvm/blitzvm-ce/issues), where the form asks which of the two you mean. Send security faults privately to security@blitzvm.com.

## The official builds

The builds on [blitzvm.com](https://blitzvm.com) come from a separate code base
with its own optimizations and hardening. If you want to run your
applications on BlitzVM, take one of those.

Generics, the other new types and the type checker are only in the official
builds. This edition runs PHP as it is.

## Find your way around

| folder | what is in it |
|---|---|
| `crates/syntax` | PHP source text to syntax tree, with Mago's published parser |
| `crates/compiler` | syntax tree to bytecode |
| `crates/interp` | the virtual machine, classes, and PHP's functions and extensions |
| `crates/runtime` | PHP's values and the rules for comparing and converting them |
| `crates/server` | the web server |
| `crates/phpt` | the runner for PHP's own tests |
| most other crates | one library each, behind a Rust interface |

## Build

Needed on the machine:

- Rust 1.100 or later, with Cargo
- a C compiler, `make`, Perl and `pkg-config`
- libxml2 2.14 or later with its development files (linked from the system)
- zlib with its development files
- libsodium with its development files (for the `sodium` extension)
- libgd 2.3 (for the `gd` extension; its shared library is enough)
- libcurl (for the `curl` extension; its shared library is enough)
- libffi (for the `ffi` extension; its shared library `libffi.so.8` is enough)
- libpq 16 or later (for the `pdo_pgsql` and `pgsql` extensions), libxslt and
  libexslt (`xsl`) and libedit (`readline`); their shared libraries are enough
- the Firebird client library `libfbclient`, only to run scripts that use
  `pdo_firebird`: it is loaded at run time, and without it the program builds
  and runs with the extension missing
- FreeTDS's libsybdb, only when a script runs: without it there is no
  `pdo_dblib`, and nothing needs it to build
- ICU with its development files and a C++ compiler (for the `intl` extension)
- libtidy 5 (for the `tidy` extension) is loaded when the program runs; it is
  not needed to build, and without it the extension is not there

Not needed to build: libenchant-2, which the `enchant` extension opens as the
program runs. Without it the extension is not there.

The `ldap` extension loads `libldap.so.2` when the program runs; without that
library the program builds and works, and the extension is missing.

OpenSSL, SQLite and Oniguruma (`mbstring`'s regular expressions, feature
`mbregex`) are built from the sources that come with their crates.
PCRE2 is taken from the system if `pkg-config` finds it and built otherwise.
The `snmp` extension loads net-snmp's library as the program runs; where it is
absent the program builds and runs without the extension.
The first build downloads the crates. On 6 cores of a desktop machine it took
about two minutes and stayed within 7 GB of memory; allow 3 GB of disk, Rust
included.

On Ubuntu 24.04 do not start with the command below: it ends in `unable to find
library -lxml2`. Follow the Ubuntu section after it.

```sh
cargo build --release
```

The program is `target/release/blitz-core`.

### Ubuntu 24.04

The libxml2 of Ubuntu 24.04 is too old (2.9). The commands below build a newer
libxml2 and libxslt into a folder of their own, which leaves the system's
libraries as they are.

```sh
sudo apt-get update
sudo apt-get install build-essential pkg-config curl git xz-utils \
    zlib1g-dev libsodium-dev libicu-dev libgd3 libcurl4t64 libffi8 libedit2 libpq5
# Rust, if there is none yet (see https://rustup.rs)
curl -sSf https://sh.rustup.rs | sh
. "$HOME/.cargo/env"

deps=$HOME/blitz-deps
mkdir -p "$deps/src" && cd "$deps/src"
curl -LO https://download.gnome.org/sources/libxml2/2.14/libxml2-2.14.6.tar.xz
curl -LO https://download.gnome.org/sources/libxslt/1.1/libxslt-1.1.43.tar.xz
tar xf libxml2-2.14.6.tar.xz && tar xf libxslt-1.1.43.tar.xz
(cd libxml2-2.14.6 && ./configure --prefix="$deps" --without-python &&
    make -j"$(nproc)" && make install)
(cd libxslt-1.1.43 && ./configure --prefix="$deps" --without-python \
    --without-crypto --with-libxml-prefix="$deps" &&
    make -j"$(nproc)" && make install)
```

Then, in the folder of this repository, and in the same shell, so that `$deps`
is still set (in a new one, set `deps=$HOME/blitz-deps` again):

```sh
RUSTFLAGS="-L $deps/lib -C link-arg=-Wl,-rpath,$deps/lib" \
    cargo build --release
echo '<?php echo "Hello from PHP ", PHP_VERSION, PHP_EOL;' > hello.php
target/release/blitz-core hello.php
```

Some extensions are cargo features, all on by default: `bcmath`, `bz2`,
`calendar`, `curl`, `dba`, `enchant`, `exif`, `ffi`, `fileinfo`, `ftp`, `gd`, `gettext`, `gmp`, `intl`,
`ldap`, `mbregex`, `odbc`, `pcntl`, `pdo_dblib`, `pdo_firebird`, `pdo_odbc`, `pdo_pgsql`, `pgsql`, `posix`, `readline`, `shmop`, `snmp`, `soap`,
`sockets`, `sodium`, `sqlite3`, `sysvmsg`, `sysvsem`, `sysvshm`, `tidy`, `uri`,
`xmlreader`, `xsl`, `zip`, `zlib`. A small build leaves them out. `odbc` and
`pdo_odbc` need unixODBC (`libodbc.so.2`) only when a script runs, and are
missing without it.

On Ubuntu 24.04 the `cargo build` commands further down need the same
`RUSTFLAGS` as above.

`odbc` and `pdo_odbc` have been run with unixODBC and its SQLite driver, and
`snmp` with net-snmp's own agent. `pdo_dblib`, `ldap`, `enchant` and `tidy`
compile here and haven't been run against a live server or library yet.

`uri` compiles the copies of uriparser and lexbor in
`crates/uri/vendor` and needs only the C compiler. `fileinfo` recognises the formats web applications meet by
rules of its own rather than by libmagic's database. To leave them out:

```sh
cargo build --release -p blitz-cli --no-default-features
```

The feature `zend_test` is off by default. It adds the classes, functions and
settings that PHP's own tests use to reach into the engine, as far as this
program has them:

```sh
cargo build --release -p blitz-cli --features zend_test
```

## Run

```sh
target/release/blitz-core [-n] [-d key[=value]] [-l] [-f] file.php [--] [args...]
```

The options of php-cli are taken as PHP takes them (`-h` lists them), with
`-a` for the interactive shell of the `readline` feature. No php.ini is read
unless `-c` names a file.

```sh
target/release/blitz-core -a
```

`serve` is a web server (HTTP/1.1, no TLS, one connection per request;
`-S host:port [-t docroot] [router.php]` starts it as php-cli does):

```sh
# as php -S, with an optional router script
target/release/blitz-core serve [--host H] [--port P] [--workers N] docroot [router.php]
# as php-fpm behind nginx: a fresh interpreter per request, index.php in front
target/release/blitz-core serve --classic docroot
# as a FrankenPHP worker: the script stays loaded and calls
# frankenphp_handle_request()
target/release/blitz-core serve --worker worker.php
```

The address is 127.0.0.1:8000 unless given.

The tests of the PHP source distribution run with the `blitz-phpt` program. The
source can be had like this:

```sh
curl -LO https://www.php.net/distributions/php-8.6.1.tar.xz
tar xf php-8.6.1.tar.xz
```

Then, in the folder of this repository (on Ubuntu 24.04 see below):

```sh
cargo build --release --features blitz-cli/cgi
target/release/blitz-phpt -p target/release/blitz-core path/to/php-src/Zend/tests path/to/php-src/tests
```

The feature `cgi` is for these tests only and is off by default, so a
normal build does not have it. It adds `--cgi`, which as the first argument answers one
request as `php-cgi` does; it is not meant for serving a site. Without the
feature, `--cgi` as the first argument writes one line to standard error and
ends with status 1 without running anything, and in either build so does a
program called by a name ending in `-cgi`. Of PHP's CGI
guards it has the rules for arguments under a web server and
`cgi.force_redirect` (`REDIRECT_STATUS`), but not `cgi.fix_pathinfo`,
`cgi.discard_path`, `doc_root` or `user_dir`.

On Ubuntu 24.04, after the steps above, the same with the folder of the newer
libraries, which `cargo test` needs too:

```sh
RUSTFLAGS="-L $deps/lib -C link-arg=-Wl,-rpath,$deps/lib" \
    cargo build --release --features blitz-cli/cgi
target/release/blitz-phpt -p target/release/blitz-core path/to/php-src/Zend/tests path/to/php-src/tests
```

The run above takes about five minutes on 6 cores. Its summary counts some
failures and ends with `Unexpected failures: 0`:
`tests/expected-failures.txt` lists the tests that fail; most of the others
that do not count as passed are skipped, for lack of a server, a library or
another system.

## What is missing, compared with PHP

- Extensions written in C cannot be loaded (no `.so` files, none from PECL).
  The extensions that come with PHP's source are built in, except
  `com_dotnet`, which is for Windows; some need their library on the machine
  (see above).
- The command line program and `serve` are all there is: no php-fpm, no CGI
  for serving, no web server module, no phpdbg.
- Tuning for speed, and a JIT. This edition is written to be read; the official
  builds are the fast ones.
- `serve` speaks plain HTTP only.
- There is no opcache on disk and no dump of opcodes.
- Differences from PHP that are known:
  - `mb_convert_encoding` to ISO-2022-KR writes `?` for a character the set
    lacks, where PHP writes the character's number as two bytes for many.
  - `mb_substr` on long text in BASE64, ISO-2022-JP or HZ can give other bytes.
  - `ini_set` of `mbstring.substitute_character` has no effect after
    `mb_substitute_character()`.
  - `mb_str_pad` in UUENCODE throws a `ValueError`.
  - `foreach` over a `BcMath\Number` yields its properties, where PHP yields
    nothing.
- Some East Asian encodings of `mbstring` are not there (among them EUC-TW,
  the JIS X 0213:2004 sets and the variants of mobile carriers); they are
  refused by name.
- Some behaviour that PHP's own tests check. `tests/expected-failures.txt`
  lists the tests that fail; most of the others that do not count as passed are
  skipped, for lack of a server, a library or another system. If you find a
  difference, please report it.

## Reports

Bug reports are welcome as issues on GitHub. A report is most useful with the
shortest script that shows the difference, what PHP 8.6 prints and what
`blitz-core` prints. This project doesn't take pull requests.

For security problems see [SECURITY.md](SECURITY.md).

## Licence

MIT, see `LICENSE`. Code taken from other projects and the libraries used are
listed in `THIRD_PARTY_NOTICES.md`.

BlitzVM is an independent project. It is not made or endorsed by The PHP Group.
