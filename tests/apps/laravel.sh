#!/bin/sh
# Creates a Laravel application from its released skeleton, adds the pages of
# the laravel/ folder and compares what blitz-core serves and prints with what
# PHP does: sessions, a form with its CSRF token and validation errors, login
# and logout, a job queued by a request and run by artisan, errors, artisan and
# the application's own tests. The database is SQLite.
#
#   tests/apps/laravel.sh [version]        (default: ^13.0)
#
# Composer is needed (COMPOSER names it, default: composer), and a PHP with
# the extensions Laravel asks for. See common.sh for the other settings.

. "$(dirname "$0")/common.sh"

version=${1:-^13.0}
COMPOSER=${COMPOSER:-composer}
command -v "$COMPOSER" >/dev/null || { echo "composer is needed: set COMPOSER" >&2; exit 2; }
work=$APPS_DIR/laravel
app=$work/app
rm -rf "$work"
mkdir -p "$work/php" "$work/blitz"
"$COMPOSER" create-project --quiet --no-interaction "laravel/laravel:$version" "$app"
cd "$app"
# Sessions, cache and queue in files, so that requests leave the database alone.
sed -i -e 's/^SESSION_DRIVER=.*/SESSION_DRIVER=file/' -e 's/^CACHE_STORE=.*/CACHE_STORE=file/' .env

pages=$repo/tests/apps/laravel
cp "$pages/web.php" routes/web.php
mkdir -p app/Jobs
cp "$pages/RecordNote.php" app/Jobs/
cp "$pages/0001_01_01_000003_create_notes_table.php" database/migrations/
cp "$pages"/*.blade.php resources/views/
reference artisan migrate --seed --force --no-ansi >"$work/migrate.log"
cp database/database.sqlite "$work/seed.sqlite"

# The CSRF token of a fetched page.
token() {
    sed -n 's/.*name="_token" value="\([^"]*\)".*/\1/p' "$1" | head -1
}

run() {
    if [ "$1" = php ]; then
        shift
        reference "$@"
    else
        shift
        "$BLITZ" "$@"
    fi
}

pages_fetched="front missing counter counter-again form csrf-missing invalid form-errors
    valid form-saved invalid-json guest login login-bad login-errors login-good
    dashboard logout dashboard-after queue notes users boom warn"

for engine in php blitz; do
    out=$work/$engine
    cp "$work/seed.sqlite" database/database.sqlite
    rm -f storage/framework/views/*.php storage/logs/*.log
    start $engine "$app/public" "$out/server.log"
    fetch "$out" front "$url/"
    fetch "$out" missing "$url/nothing-here"
    fetch "$out" counter "$url/counter"
    fetch "$out" counter-again "$url/counter"
    fetch "$out" form "$url/form"
    t=$(token "$out/form.body")
    fetch "$out" csrf-missing -d name=x "$url/form"
    fetch "$out" invalid -d "_token=$t" -d name=ab -d email=nope -d age=200 -d when=zz "$url/form"
    fetch "$out" form-errors "$url/form"
    fetch "$out" valid -d "_token=$t" -d name=Ann -d email=ann@example.com -d age=30 "$url/form"
    fetch "$out" form-saved "$url/form"
    fetch "$out" invalid-json -H 'Accept: application/json' -d "_token=$t" "$url/form"
    fetch "$out" guest "$url/dashboard"
    fetch "$out" login "$url/login"
    t=$(token "$out/login.body")
    fetch "$out" login-bad -d "_token=$t" -d email=test@example.com -d password=bad "$url/login"
    fetch "$out" login-errors "$url/login"
    fetch "$out" login-good -d "_token=$t" -d email=test@example.com -d password=password -d remember=on "$url/login"
    fetch "$out" dashboard "$url/dashboard"
    t=$(token "$out/dashboard.body")
    fetch "$out" logout -d "_token=$t" "$url/logout"
    fetch "$out" dashboard-after "$url/dashboard"
    fetch "$out" queue "$url/queue"
    : >"$out/queue-work.head"
    run $engine artisan queue:work --stop-when-empty --no-ansi 2>&1 |
        sed -E 's/[0-9]{4}-[0-9]{2}-[0-9]{2} [0-9:]{8}//; s/\.{3,}/../; s/[0-9.]+ ?(ms|s) / /' >"$out/queue-work.body"
    fetch "$out" notes "$url/notes"
    fetch "$out" users "$url/api/users"
    fetch "$out" boom -H 'Accept: application/json' "$url/boom"
    fetch "$out" warn -H 'Accept: application/json' "$url/warn"
    stop_server
done

for engine in php blitz; do
    out=$work/$engine
    : >"$out/route-list.head"
    : >"$out/tests.head"
    run $engine artisan route:list --no-ansi >"$out/route-list.body" 2>&1 || echo "exit $?" >>"$out/route-list.body"
    run $engine artisan test 2>&1 | sed -E 's/"duration_ms":[0-9]+//; s/(Duration:).*/\1/; s/[0-9]+\.[0-9]+s//' >"$out/tests.body"
done

echo "Laravel $version"
# The names are meant to be split into words.
compare "$work/php" "$work/blitz" $pages_fetched queue-work route-list tests
exit $failed
