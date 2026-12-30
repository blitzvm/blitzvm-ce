# Shared by the scripts of this folder: what they are run with, the two
# servers and the comparison of their answers.
#
#   PHP        the PHP to compare with (default: php)
#   PHP_FLAGS  flags for it, such as -n -d extension=mbstring
#   BLITZ      the program under test (default: target/release/blitz-core,
#              then target/debug/blitz-core)
#   APPS_DIR   where the applications are fetched to (default: target/apps)
#   PORT       the port on 127.0.0.1 the servers listen on (default: 8899)

set -eu

repo=$(cd "$(dirname "$0")/../.." && pwd)
# Xdebug, where it is installed, draws warnings its own way.
export XDEBUG_MODE=off
PHP=${PHP:-php}
PHP_FLAGS=${PHP_FLAGS:-}
if [ -z "${BLITZ:-}" ]; then
    BLITZ=$repo/target/release/blitz-core
    [ -x "$BLITZ" ] || BLITZ=$repo/target/debug/blitz-core
fi
[ -x "$BLITZ" ] || { echo "no blitz-core at $BLITZ: build it or set BLITZ" >&2; exit 2; }
command -v "$PHP" >/dev/null || { echo "no $PHP to compare with: set PHP" >&2; exit 2; }
command -v curl >/dev/null || { echo "curl is needed" >&2; exit 2; }
APPS_DIR=${APPS_DIR:-$repo/target/apps}
mkdir -p "$APPS_DIR"
APPS_DIR=$(cd "$APPS_DIR" && pwd)
PORT=${PORT:-8899}
url=http://127.0.0.1:$PORT
server=
failed=0

stop_server() {
    if [ -n "$server" ]; then
        kill "$server" 2>/dev/null || true
        wait "$server" 2>/dev/null || true
        server=
    fi
}
trap stop_server EXIT
trap 'exit 130' INT TERM

# download <url> <file>: keeps what is already there, and nothing half fetched.
download() {
    [ -f "$2" ] && return
    curl -fsSL -o "$2.part" "$1" || { echo "could not fetch $1: is there a network?" >&2; exit 2; }
    mv "$2.part" "$2"
}

reference() {
    # The flags are meant to be split into words.
    "$PHP" $PHP_FLAGS "$@"
}

# start <php|blitz> <docroot> <log> [router]
start() {
    if curl -s -o /dev/null "$url/"; then
        echo "something already answers on $url: set PORT" >&2
        exit 2
    fi
    if [ "$1" = php ]; then
        # A php.ini may buffer output; serve starts from PHP's own default.
        "$PHP" $PHP_FLAGS -d output_buffering=0 -S "127.0.0.1:$PORT" -t "$2" ${4:+"$4"} >"$3" 2>&1 &
    else
        "$BLITZ" serve --host 127.0.0.1 --port "$PORT" "$2" ${4:+"$4"} >"$3" 2>&1 &
    fi
    server=$!
    tries=0
    until curl -s -o /dev/null "$url/robots.txt"; do
        tries=$((tries + 1))
        [ $tries -lt 100 ] || { echo "the $1 server did not start: see $3" >&2; exit 2; }
        sleep 0.1
    done
}

# fetch <out> <name> <curl arguments...>: an answer's headers and body
fetch() {
    dir=$1 name=$2
    shift 2
    curl -s -m 120 -D "$dir/$name.head" -o "$dir/$name.body" -b "$dir/jar" -c "$dir/jar" "$@"
    [ -f "$dir/$name.body" ] || : >"$dir/$name.body"
}

# What differs from one run to the next: dates, nonces and tokens.
normalise() {
    sed -E \
        -e 's/^([Dd]ate|Expires|Last-Modified):.*/\1:/' \
        -e 's/(_wpnonce=|nonce"?[=:]"?|Nonce"?:")[0-9a-f]{10}/\1N/g' \
        -e 's/"[0-9a-f]{10}"/"N"/g' \
        -e 's/%7C[0-9]+%7C[A-Za-z0-9]+%7C[0-9a-f]+/%7CTOKEN/g' \
        -e 's/(wp-settings-time-1=)[0-9]+; expires=[^;]*;/\1T;/' \
        -e 's/(XSRF-TOKEN|[a-z_]+_session|laravel-session|remember_web_[a-f0-9]+)=[^;]*; expires=[^;]*;( Max-Age=[0-9]+;)?/\1=TOKEN;/' \
        -e 's/(value|content)="[A-Za-z0-9]{40}"/\1="TOKEN"/g' \
        "$1"
}

# compare <php out> <blitz out> <name...>
compare() {
    a=$1 b=$2
    shift 2
    for name in "$@"; do
        for part in head body; do
            normalise "$a/$name.$part" >"$a/$name.$part.normal"
            normalise "$b/$name.$part" >"$b/$name.$part.normal"
        done
        if cmp -s "$a/$name.head.normal" "$b/$name.head.normal" &&
            cmp -s "$a/$name.body.normal" "$b/$name.body.normal"; then
            echo "same     $name ($(wc -c <"$a/$name.body") bytes)"
        else
            echo "DIFFERS  $name: diff $a/$name.body.normal $b/$name.body.normal"
            failed=1
        fi
    done
}
