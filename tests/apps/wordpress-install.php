<?php
// Usage: wordpress-install.php <site folder> <url>
[, $site, $url] = $argv;
define('WP_INSTALLING', true);
$_SERVER['HTTP_HOST'] = parse_url($url, PHP_URL_HOST) . ':' . parse_url($url, PHP_URL_PORT);
$_SERVER['REQUEST_URI'] = '/wp-admin/install.php';
$_SERVER['SERVER_PROTOCOL'] = 'HTTP/1.1';
$_SERVER['REQUEST_METHOD'] = 'GET';
require $site . '/wp-load.php';
require ABSPATH . 'wp-admin/includes/upgrade.php';
// No mail is sent about the installation.
function wp_new_blog_notification(...$ignored) {}
$result = wp_install('Blog', 'admin', 'admin@example.com', true, '', 'secretpass');
echo "installed user ", $result['user_id'], "\n";
