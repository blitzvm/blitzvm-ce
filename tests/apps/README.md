# Applications

Each script fetches a released application, installs it and compares what
blitz-core serves with what PHP serves for the same pages. They need the
network for the download, `curl`, and a PHP to compare with.

    tests/apps/wordpress.sh [version]
    tests/apps/laravel.sh [version]

The Laravel script adds the pages in `laravel/` to the released skeleton, so
that sessions, CSRF tokens, validation, login and a queued job are compared
too.

The settings are in `common.sh` and at the head of each script. A script ends
with status 0 when every page is the same, 1 when one differs.
