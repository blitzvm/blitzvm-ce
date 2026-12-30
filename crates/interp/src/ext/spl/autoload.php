<?php
/** Includes the file named after the class from the include path. */
function spl_autoload(string $class, ?string $file_extensions = null): void {
    $name = strtolower($class[0] === '\\' ? substr($class, 1) : $class);
    // Like include, the directory of the calling script is searched last.
    $caller = '.';
    foreach (debug_backtrace(DEBUG_BACKTRACE_IGNORE_ARGS) as $frame) {
        if (isset($frame['file'])) {
            $caller = dirname($frame['file']);
            break;
        }
    }
    foreach (explode(',', $file_extensions ?? spl_autoload_extensions()) as $extension) {
        $path = str_replace('\\', '/', $name) . $extension;
        $file = stream_resolve_include_path($path);
        if ($file === false && is_file("$caller/$path")) {
            $file = "$caller/$path";
        }
        if ($file === false) {
            continue;
        }
        include_once $file;
        if (class_exists($name, false) || interface_exists($name, false) || trait_exists($name, false)) {
            return;
        }
    }
}
