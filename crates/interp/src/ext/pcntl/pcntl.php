<?php

// The classes of ext/pcntl, after ext/pcntl/pcntl.stub.php (PHP-3.01 / BSD-3-Clause).

namespace Pcntl;

enum QosClass
{
    case UserInteractive;
    case UserInitiated;
    case Default;
    case Utility;
    case Background;
}
