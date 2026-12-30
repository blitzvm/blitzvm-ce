#!/bin/sh
# Installs a released WordPress and compares what blitz-core serves with what
# PHP serves: the front page, a post, a search, a missing page, the login, two
# pages of wp-admin.
#
#   tests/apps/wordpress.sh [version]        (default: 7.2)
#
# The database is SQLite, through WordPress's sqlite-database-integration
# plugin, unless MYSQL_HOST is set:
#
#   MYSQL_HOST=127.0.0.1 MYSQL_PORT=3306 MYSQL_USER=u MYSQL_PASSWORD=p \
#   MYSQL_DATABASE=scratch tests/apps/wordpress.sh
#
# The MySQL database named is emptied; MYSQL_DATABASE_copy is made next to it.
# PHP needs mysqli or pdo_sqlite, and unzip is needed for SQLite. See
# common.sh for the other settings.

. "$(dirname "$0")/common.sh"

version=${1:-7.2}
work=$APPS_DIR/wordpress-$version
site=$work/wordpress
archive=$APPS_DIR/wordpress-$version.tar.gz
download "https://wordpress.org/wordpress-$version.tar.gz" "$archive"
rm -rf "$work"
mkdir -p "$work"
tar -xzf "$archive" -C "$work"

salts=
for key in AUTH_KEY SECURE_AUTH_KEY LOGGED_IN_KEY NONCE_KEY AUTH_SALT SECURE_AUTH_SALT LOGGED_IN_SALT NONCE_SALT; do
    salts="$salts
define('$key', str_repeat('$key', 3));"
done

if [ -n "${MYSQL_HOST:-}" ]; then
    database=mysql
    export MYSQL_HOST MYSQL_PORT="${MYSQL_PORT:-3306}" MYSQL_USER="${MYSQL_USER:-root}"
    export MYSQL_PASSWORD="${MYSQL_PASSWORD:-}" MYSQL_DATABASE="${MYSQL_DATABASE:?set MYSQL_DATABASE}"
    settings="define('DB_NAME', getenv('MYSQL_DATABASE'));
define('DB_USER', getenv('MYSQL_USER'));
define('DB_PASSWORD', getenv('MYSQL_PASSWORD'));
define('DB_HOST', getenv('MYSQL_HOST') . ':' . getenv('MYSQL_PORT'));"
else
    database=sqlite
    plugin=$APPS_DIR/sqlite-database-integration.zip
    download "https://downloads.wordpress.org/plugin/sqlite-database-integration.zip" "$plugin"
    unzip -q "$plugin" -d "$site/wp-content/plugins"
    cp "$site/wp-content/plugins/sqlite-database-integration/db.copy" "$site/wp-content/db.php"
    settings="define('DB_NAME', 'wordpress');
define('DB_USER', '');
define('DB_PASSWORD', '');
define('DB_HOST', '');"
fi

cat >"$site/wp-config.php" <<END
<?php
$settings
define('DB_CHARSET', 'utf8mb4');
define('DB_COLLATE', '');$salts
\$table_prefix = 'wp_';
define('WP_HTTP_BLOCK_EXTERNAL', true);
define('DISABLE_WP_CRON', true);
define('AUTOMATIC_UPDATER_DISABLED', true);
define('WP_DEBUG', true);
define('WP_DEBUG_DISPLAY', true);
define('WP_HOME', '$url');
define('WP_SITEURL', '$url');
if (!defined('ABSPATH')) define('ABSPATH', __DIR__ . '/');
require_once ABSPATH . 'wp-settings.php';
END

# Both servers start from the same installed database.
database_state() {
    if [ $database = mysql ]; then
        reference "$repo/tests/apps/mysql-copy.php" "$1"
    elif [ "$1" = save ]; then
        cp -r "$site/wp-content/database" "$work/database.saved"
    else
        rm -rf "$site/wp-content/database"
        cp -r "$work/database.saved" "$site/wp-content/database"
    fi
}

[ $database = sqlite ] || reference "$repo/tests/apps/mysql-copy.php" empty
reference "$repo/tests/apps/wordpress-install.php" "$site" "$url" >"$work/install.log" 2>&1 &&
    grep -q '^installed user' "$work/install.log" ||
    { echo "the installation failed: see $work/install.log" >&2; exit 2; }
database_state save

pages="front post search missing login logged-in dashboard posts front-logged-in"
for engine in php blitz; do
    database_state restore
    out=$work/$engine
    mkdir -p "$out"
    start $engine "$site" "$out/server.log"
    curl -s -m 120 -D "$out/front.head" -o "$out/front.body" "$url/"
    curl -s -m 120 -D "$out/post.head" -o "$out/post.body" "$url/?p=1"
    curl -s -m 120 -D "$out/search.head" -o "$out/search.body" "$url/?s=world"
    curl -s -m 120 -D "$out/missing.head" -o "$out/missing.body" "$url/?p=999"
    fetch "$out" login "$url/wp-login.php"
    fetch "$out" logged-in --data-urlencode log=admin --data-urlencode pwd=secretpass \
        --data 'wp-submit=Log+In&testcookie=1' --data-urlencode "redirect_to=$url/wp-admin/" "$url/wp-login.php"
    fetch "$out" dashboard "$url/wp-admin/"
    fetch "$out" posts "$url/wp-admin/edit.php"
    fetch "$out" front-logged-in "$url/"
    stop_server
done

echo "WordPress $version on $database"
compare "$work/php" "$work/blitz" $pages
exit $failed
