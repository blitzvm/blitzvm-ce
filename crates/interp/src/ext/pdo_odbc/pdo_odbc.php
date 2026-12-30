<?php
// The class of the ODBC driver.

namespace Pdo;

class Odbc extends \PDO
{
    public const int ATTR_USE_CURSOR_LIBRARY = 1000;
    public const int ATTR_ASSUME_UTF8 = 1001;
    public const int SQL_USE_IF_NEEDED = 0;
    public const int SQL_USE_DRIVER = 2;
    public const int SQL_USE_ODBC = 1;
}
